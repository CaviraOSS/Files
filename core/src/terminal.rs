use crate::{
    adb::is_adb_path,
    compat::{AppHandle, Emitter},
    network::{
        host_summary_for_terminal, is_net_path, is_smb_net_path, is_ssh_net_path, parse_net_path,
        smb_shell_spec, ssh_shell_spec,
    },
    state::home_dir,
};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    path::Path,
    sync::{Mutex, OnceLock},
};

#[cfg(unix)]
mod unix_pty {
    use super::*;
    use std::{
        io::{Read, Write},
        os::unix::{
            io::{FromRawFd, RawFd},
            process::CommandExt,
        },
        process::{Child, Command, Stdio},
        sync::Arc,
        thread,
    };

    struct TermSession {
        master: Arc<Mutex<std::fs::File>>,
        master_fd: RawFd,
        child: Arc<Mutex<Child>>,
        _askpass: Option<crate::network::AskPassGuard>,
        _smb_auth: Option<crate::network_ext::SmbAuthGuard>,
    }

    fn sessions() -> &'static Mutex<HashMap<String, TermSession>> {
        static MAP: OnceLock<Mutex<HashMap<String, TermSession>>> = OnceLock::new();
        MAP.get_or_init(|| Mutex::new(HashMap::new()))
    }

    fn default_shell() -> String {
        if let Ok(sh) = std::env::var("SHELL") {
            if !sh.trim().is_empty() && Path::new(&sh).exists() {
                return sh;
            }
        }
        for cand in ["/bin/bash", "/usr/bin/bash", "/bin/zsh", "/usr/bin/zsh", "/bin/sh"] {
            if Path::new(cand).exists() {
                return cand.to_string();
            }
        }
        "sh".to_string()
    }

    fn local_dir_or_home(raw: &str) -> String {
        if !raw.is_empty() {
            let p = Path::new(raw);
            if p.is_dir() {
                return raw.to_string();
            }
            if p.is_file() {
                if let Some(par) = p.parent() {
                    if par.is_dir() {
                        return par.to_string_lossy().into_owned();
                    }
                }
            }
        }
        home_dir().to_string_lossy().into_owned()
    }

    pub fn spawn(
        app: AppHandle,
        id: String,
        cwd: String,
        cols: u16,
        rows: u16,
    ) -> Result<Value, String> {
        let _ = kill(id.clone());

        let cols = cols.clamp(20, 400);
        let rows = rows.clamp(5, 200);

        let mut master_fd: RawFd = -1;
        let mut slave_fd: RawFd = -1;
        let mut ws = libc::winsize {
            ws_row: rows,
            ws_col: cols,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        let rc = unsafe {
            libc::openpty(
                &mut master_fd,
                &mut slave_fd,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                &mut ws,
            )
        };
        if rc != 0 {
            return Err("Failed to allocate PTY".to_string());
        }

        let slave_in = unsafe { std::fs::File::from_raw_fd(slave_fd) };
        let slave_out = slave_in.try_clone().map_err(|e| e.to_string())?;
        let slave_err = slave_in.try_clone().map_err(|e| e.to_string())?;
        let master_file = unsafe { std::fs::File::from_raw_fd(master_fd) };
        let mut reader = master_file.try_clone().map_err(|e| e.to_string())?;
        let master_arc = Arc::new(Mutex::new(master_file));

        let mut cmd: Command;
        let title: String;
        let kind: String;
        let mut askpass_guard = None;
        let mut smb_auth_guard = None;

        if is_ssh_net_path(&cwd) {
            let spec = ssh_shell_spec(&cwd)?;
            cmd = Command::new("ssh");
            cmd.args(&spec.args);
            for (k, v) in &spec.envs {
                cmd.env(k, v);
            }
            askpass_guard = spec._askpass;
            title = spec.title;
            kind = "ssh".to_string();
        } else if is_smb_net_path(&cwd) {
            let (args, guard, label) = smb_shell_spec(&cwd)?;
            cmd = Command::new("smbclient");
            cmd.args(&args);
            smb_auth_guard = Some(guard);
            title = label;
            kind = "smb".to_string();
        } else if is_adb_path(&cwd) {
            let trimmed = cwd.strip_prefix("/adb").unwrap_or("").trim_start_matches('/');
            let serial = trimmed.split('/').next().unwrap_or("");
            cmd = Command::new("adb");
            if !serial.is_empty() {
                cmd.args(["-s", serial]);
            }
            cmd.arg("shell");
            title = if serial.is_empty() { "adb".to_string() } else { format!("adb:{serial}") };
            kind = "adb".to_string();
        } else if is_net_path(&cwd) {
            let sh = default_shell();
            let (proto, host_label, display_url) = host_summary_for_terminal(&cwd)
                .unwrap_or_else(|| {
                    let h = parse_net_path(&cwd).map(|(id, _)| id).unwrap_or_else(|| "remote".to_string());
                    ("remote".to_string(), h, cwd.clone())
                });
            let dir = home_dir().to_string_lossy().into_owned();
            cmd = Command::new(&sh);
            cmd.current_dir(&dir);
            cmd.args([
                "-c",
                &format!(
                    "printf '\\033[90m# %s (no interactive shell — using local shell)\\033[0m\\n' '{}'; exec {}",
                    display_url.replace('\'', ""),
                    sh
                ),
            ]);
            title = host_label;
            kind = proto;
        } else {
            let sh = default_shell();
            let dir = local_dir_or_home(&cwd);
            let folder_name = Path::new(&dir)
                .file_name()
                .and_then(|n| n.to_str())
                .filter(|s| !s.is_empty())
                .unwrap_or("/");
            cmd = Command::new(&sh);
            cmd.arg("-i");
            cmd.current_dir(&dir);
            title = folder_name.to_string();
            kind = "local".to_string();
        }

        cmd.env("TERM", "xterm-256color")
            .env("COLORTERM", "truecolor")
            .stdin(Stdio::from(slave_in))
            .stdout(Stdio::from(slave_out))
            .stderr(Stdio::from(slave_err));

        let ctty_fd = slave_fd;
        unsafe {
            cmd.pre_exec(move || {
                if libc::setsid() == -1 {
                    return Err(std::io::Error::last_os_error());
                }
                if libc::ioctl(ctty_fd, libc::TIOCSCTTY as _, 0) == -1 {
                    // Best effort — still continue
                }
                Ok(())
            });
        }

        let child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                return Err(format!("Failed to start terminal: {e}"));
            }
        };
        let child_arc = Arc::new(Mutex::new(child));

        if let Ok(mut map) = sessions().lock() {
            map.insert(
                id.clone(),
                TermSession {
                    master: master_arc,
                    master_fd,
                    child: Arc::clone(&child_arc),
                    _askpass: askpass_guard,
                    _smb_auth: smb_auth_guard,
                },
            );
        }

        let app_ev = app.clone();
        let id_ev = id.clone();
        thread::spawn(move || {
            let mut buf = [0u8; 8192];
            loop {
                match reader.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        let text = String::from_utf8_lossy(&buf[..n]).into_owned();
                        let _ = app_ev.emit("terminal-output", json!({ "id": id_ev, "data": text }));
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(_) => break,
                }
            }
            let code = child_arc
                .lock()
                .ok()
                .and_then(|mut c| c.wait().ok())
                .and_then(|s| s.code());
            if let Ok(mut map) = sessions().lock() {
                map.remove(&id_ev);
            }
            let _ = app_ev.emit("terminal-exit", json!({ "id": id_ev, "code": code }));
        });

        Ok(json!({ "ok": true, "id": id, "title": title, "kind": kind }))
    }

    pub fn write(id: String, data: String) -> Result<(), String> {
        let master = sessions()
            .lock()
            .ok()
            .and_then(|m| m.get(&id).map(|s| Arc::clone(&s.master)))
            .ok_or_else(|| "Terminal session not found".to_string())?;
        let mut f = master.lock().map_err(|_| "Terminal locked".to_string())?;
        f.write_all(data.as_bytes()).map_err(|e| e.to_string())?;
        let _ = f.flush();
        Ok(())
    }

    pub fn resize(id: String, cols: u16, rows: u16) -> Result<(), String> {
        let fd = sessions()
            .lock()
            .ok()
            .and_then(|m| m.get(&id).map(|s| s.master_fd))
            .ok_or_else(|| "Terminal session not found".to_string())?;
        let ws = libc::winsize {
            ws_row: rows.clamp(5, 200),
            ws_col: cols.clamp(20, 400),
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        unsafe {
            libc::ioctl(fd, libc::TIOCSWINSZ as _, &ws);
        }
        Ok(())
    }

    pub fn kill(id: String) -> Result<(), String> {
        let removed = sessions().lock().ok().and_then(|mut m| m.remove(&id));
        if let Some(sess) = removed {
            if let Ok(mut c) = sess.child.lock() {
                let _ = c.kill();
            }
        }
        Ok(())
    }
}

#[cfg(unix)]
pub use unix_pty::{kill, resize, spawn, write};

#[cfg(not(unix))]
pub fn spawn(_app: AppHandle, _id: String, _cwd: String, _cols: u16, _rows: u16) -> Result<Value, String> {
    Err("Embedded PTY terminal is not yet supported on Windows".to_string())
}

#[cfg(not(unix))]
pub fn write(_id: String, _data: String) -> Result<(), String> {
    Err("Unsupported platform".to_string())
}

#[cfg(not(unix))]
pub fn resize(_id: String, _cols: u16, _rows: u16) -> Result<(), String> {
    Ok(())
}

#[cfg(not(unix))]
pub fn kill(_id: String) -> Result<(), String> {
    Ok(())
}
