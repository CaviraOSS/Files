use std::{
    fs, io,
    net::{SocketAddr, TcpListener, TcpStream},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};
use tauri::{Manager, RunEvent, path::BaseDirectory};
use tauri_plugin_shell::{
    ShellExt,
    process::{CommandChild, CommandEvent},
};

struct BackendChild(Mutex<Option<CommandChild>>);

#[tauri::command]
fn close_app(app: tauri::AppHandle) {
    app.exit(0);
}

#[tauri::command]
fn set_window_blur(window: tauri::WebviewWindow, enabled: bool, radius: f64) -> Result<bool, String> {
    #[cfg(target_os = "macos")]
    {
        use tauri::window::{Effect, EffectState, EffectsBuilder};
        let res = if enabled {
            window.set_effects(
                EffectsBuilder::new()
                    .effect(Effect::HudWindow)
                    .state(EffectState::Active)
                    .radius(radius.clamp(0.0, 64.0))
                    .build(),
            )
        } else {
            window.set_effects(None)
        };
        return res.map(|_| true).map_err(|e| e.to_string());
    }
    #[cfg(target_os = "windows")]
    {
        use tauri::window::{Effect, EffectsBuilder};
        let res = if enabled {
            window.set_effects(EffectsBuilder::new().effect(Effect::Blur).build())
        } else {
            window.set_effects(None)
        };
        return res.map(|_| true).map_err(|e| e.to_string());
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = (window, enabled, radius);
        Ok(false)
    }
}

fn env_port(root: &Path) -> Option<u16> {
    let raw = fs::read_to_string(root.join(".env")).ok()?;
    for line in raw.lines() {
        let trimmed = line.trim();
        let entry = trimmed.strip_prefix("export ").unwrap_or(trimmed).trim();
        if let Some(val) = entry.strip_prefix("APP_PORT") {
            let val = val.trim_start();
            if let Some(rest) = val.strip_prefix('=') {
                let digits = rest.trim().trim_matches(|c| c == '"' || c == '\'');
                if let Ok(port) = digits.parse::<u16>() {
                    if port > 0 {
                        return Some(port);
                    }
                }
            }
        }
    }
    None
}

fn pick_port(root: &Path) -> Result<u16, io::Error> {
    if cfg!(debug_assertions) {
        if let Some(preferred) = env_port(root) {
            if let Ok(listener) = TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], preferred))) {
                return Ok(listener.local_addr()?.port());
            }
        }
    }
    let listener = TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], 0)))?;
    Ok(listener.local_addr()?.port())
}

fn stop_backend(handle: &tauri::AppHandle) {
    if let Some(state) = handle.try_state::<BackendChild>() {
        if let Ok(mut child) = state.0.lock() {
            if let Some(child) = child.take() {
                let _ = child.kill();
            }
        }
    }
}

fn wait_for_backend(
    port: u16,
    exited: &AtomicBool,
    logs: &Mutex<String>,
) -> Result<(), io::Error> {
    let address = SocketAddr::from(([127, 0, 0, 1], port));
    let deadline = Instant::now() + Duration::from_secs(20);
    while Instant::now() < deadline {
        if TcpStream::connect_timeout(&address, Duration::from_millis(150)).is_ok() {
            return Ok(());
        }
        if exited.load(Ordering::SeqCst) {
            let detail = logs.lock().map(|buf| buf.trim().to_string()).unwrap_or_default();
            let msg = if detail.is_empty() {
                "The file service exited before listening".to_string()
            } else {
                format!("The file service exited before listening: {detail}")
            };
            return Err(io::Error::other(msg));
        }
        thread::sleep(Duration::from_millis(100));
    }
    let detail = logs.lock().map(|buf| buf.trim().to_string()).unwrap_or_default();
    let msg = if detail.is_empty() {
        "The file service did not start".to_string()
    } else {
        format!("The file service did not start: {detail}")
    };
    Err(io::Error::new(io::ErrorKind::TimedOut, msg))
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_shell::init())
        .invoke_handler(tauri::generate_handler![close_app, set_window_blur])
        .setup(|app| {
            let runtime_dir: PathBuf = if cfg!(debug_assertions) {
                Path::new(env!("CARGO_MANIFEST_DIR"))
                    .parent()
                    .ok_or_else(|| io::Error::other("Project root was not found"))?
                    .to_path_buf()
            } else {
                app.path().resolve("backend", BaseDirectory::Resource)?
            };
            let port = pick_port(&runtime_dir)?;
            let backend_entry = runtime_dir.join("src/app.js");
            if !backend_entry.is_file() {
                return Err(io::Error::new(
                    io::ErrorKind::NotFound,
                    format!(
                        "Bundled backend entrypoint is missing: {}",
                        backend_entry.display()
                    ),
                )
                .into());
            }
            let sidecar_path = std::env::current_exe()?.with_file_name(if cfg!(windows) {
                "node.exe"
            } else {
                "node"
            });
            if !sidecar_path.is_file() {
                return Err(io::Error::new(
                    io::ErrorKind::NotFound,
                    format!("Node sidecar is missing: {}", sidecar_path.display()),
                )
                .into());
            }
            let app_data = app.path().app_data_dir()?;
            let cache_dir = app.path().app_cache_dir()?;
            let directories = [
                cache_dir.clone(),
                app_data.join("database"),
                app_data.join("logs").join("access"),
                app_data.join("logs").join("runtime"),
                app_data.join("logs").join("errors"),
            ];
            for directory in &directories {
                fs::create_dir_all(directory)?;
            }

            let (mut events, child) = app
                .shell()
                .sidecar("node")?
                .args(["src/app.js"])
                .current_dir(&runtime_dir)
                .env("NATIVE_APP", "true")
                .env("APP_HOST", "127.0.0.1")
                .env("APP_BIND_HOST", "127.0.0.1")
                .env("APP_PORT", port.to_string())
                .env("DATABASE_DIR", app_data.join("database"))
                .env("CACHE_DIR", cache_dir)
                .env("LOGS_ACCESS_DIR", app_data.join("logs").join("access"))
                .env("LOGS_RUNTIME_DIR", app_data.join("logs").join("runtime"))
                .env("LOGS_ERRORS_DIR", app_data.join("logs").join("errors"))
                .spawn()?;

            let exited = Arc::new(AtomicBool::new(false));
            let logs = Arc::new(Mutex::new(String::new()));
            let exited_bg = Arc::clone(&exited);
            let logs_bg = Arc::clone(&logs);
            tauri::async_runtime::spawn(async move {
                while let Some(event) = events.recv().await {
                    match event {
                        CommandEvent::Stderr(line) => {
                            let text = String::from_utf8_lossy(&line);
                            eprint!("{text}");
                            if let Ok(mut buf) = logs_bg.lock() {
                                if buf.len() < 4096 {
                                    buf.push_str(&text);
                                }
                            }
                        }
                        CommandEvent::Stdout(line) => {
                            print!("{}", String::from_utf8_lossy(&line));
                        }
                        CommandEvent::Error(err) => {
                            eprintln!("Sidecar error: {err}");
                            if let Ok(mut buf) = logs_bg.lock() {
                                if buf.len() < 4096 {
                                    buf.push_str(&err);
                                    buf.push('\n');
                                }
                            }
                            exited_bg.store(true, Ordering::SeqCst);
                        }
                        CommandEvent::Terminated(payload) => {
                            eprintln!("Sidecar exited: {payload:?}");
                            exited_bg.store(true, Ordering::SeqCst);
                            break;
                        }
                        _ => {}
                    }
                }
            });

            if let Err(error) = wait_for_backend(port, &exited, &logs) {
                let _ = child.kill();
                return Err(error.into());
            }
            app.manage(BackendChild(Mutex::new(Some(child))));
            let win = app
                .config()
                .app
                .windows
                .first()
                .cloned()
                .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "Missing window config"))?;
            let window = tauri::WebviewWindowBuilder::from_config(app.handle(), &win)?
                .initialization_script(&format!("window.__FILES_PORT__ = {port};"))
                .build()?;
            if let Some(icon) = app.default_window_icon() {
                window.set_icon(icon.clone())?;
            }
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("Failed to build desktop application")
        .run(|handle, event| {
            if let RunEvent::Exit = event {
                stop_backend(&handle);
            }
        });
}
