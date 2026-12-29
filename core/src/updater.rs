use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn allowed_update_url(url: &str) -> bool {
    url.starts_with("https://github.com/CaviraOSS/Files/")
        || url.starts_with("https://api.github.com/repos/CaviraOSS/Files/")
        || url.starts_with("https://objects.githubusercontent.com/")
        || url.starts_with("https://release-assets.githubusercontent.com/")
}
pub async fn updater_fetch(url: String) -> Result<serde_json::Value, String> {
    if !allowed_update_url(&url) {
        return Err("Untrusted URL".to_string());
    }
    tokio::task::spawn_blocking(move || {
        let out = if cfg!(target_os = "windows") {
            let script = format!(
                "$ProgressPreference='SilentlyContinue'; try {{ $r = Invoke-WebRequest -Uri '{}' -Headers @{{ 'User-Agent'='Cavira-Files'; 'Accept'='application/vnd.github+json,application/atom+xml,*/*' }} -UseBasicParsing -TimeoutSec 12; @{{ status=[int]$r.StatusCode; body=[string]$r.Content }} | ConvertTo-Json -Compress }} catch {{ $c = if ($_.Exception.Response) {{ [int]$_.Exception.Response.StatusCode }} else {{ 0 }}; @{{ status=$c; body='' }} | ConvertTo-Json -Compress }}",
                url.replace('\'', "''")
            );
            Command::new("powershell")
                .args(["-NoProfile", "-Command", &script])
                .output()
                .map_err(|e| e.to_string())?
        } else {
            Command::new("curl")
                .args([
                    "-sSL",
                    "--max-time", "12",
                    "-H", "User-Agent: Cavira-Files",
                    "-H", "Accept: application/vnd.github+json,application/atom+xml,*/*",
                    "-w", "\n%{http_code}",
                    &url,
                ])
                .output()
                .map_err(|e| e.to_string())?
        };
        let raw = String::from_utf8_lossy(&out.stdout);
        if cfg!(target_os = "windows") {
            serde_json::from_str::<serde_json::Value>(raw.trim()).map_err(|e| e.to_string())
        } else {
            let (body, code_s) = raw.rsplit_once('\n').unwrap_or((&raw, "0"));
            let status = code_s.trim().parse::<u16>().unwrap_or(0);
            Ok(serde_json::json!({ "status": status, "body": body }))
        }
    })
    .await
    .map_err(|e| e.to_string())?
}
pub fn app_version() -> String {
    env!("CARGO_PKG_VERSION").to_string()
}
pub fn app_commit() -> String {
    option_env!("BUILD_COMMIT").unwrap_or("").to_string()
}
pub fn app_install_status() -> serde_json::Value {
    #[cfg(target_os = "linux")]
    {
        let installed = std::path::Path::new("/usr/bin/files").is_file();
        return serde_json::json!({
            "installed": installed,
            "path": "/usr/bin/files",
            "os": "linux"
        });
    }
    #[cfg(target_os = "windows")]
    {
        let exe = std::env::current_exe().ok();
        let path = exe.as_ref().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
        return serde_json::json!({
            "installed": true,
            "path": path,
            "os": "windows"
        });
    }
    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    {
        serde_json::json!({
            "installed": true,
            "path": "/usr/bin/files",
            "os": std::env::consts::OS
        })
    }
}
pub fn open_url(url: String) -> Result<(), String> {
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return Err("Only http/https URLs are allowed".to_string());
    }
    let ok = if cfg!(target_os = "windows") {
        Command::new("cmd").args(["/C", "start", "", &url]).spawn().is_ok()
    } else if cfg!(target_os = "macos") {
        Command::new("open").arg(&url).spawn().is_ok()
    } else {
        Command::new("xdg-open").arg(&url).spawn().is_ok()
    };
    if ok {
        Ok(())
    } else {
        Err("Failed to open URL in browser".to_string())
    }
}
pub fn restart_app(app: crate::compat::AppHandle) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let launch = if cfg!(target_os = "linux") && std::path::Path::new("/usr/bin/files").exists() && exe.to_string_lossy().contains("/usr/") {
        PathBuf::from("/usr/bin/files")
    } else {
        exe
    };
    Command::new(&launch)
        .spawn()
        .map_err(|e| format!("Failed to relaunch app: {e}"))?;
    app.exit(0);
    Ok(())
}

fn file_sha256_hex(path: &PathBuf) -> Option<String> {
    use sha2::{Digest, Sha256};
    let bytes = fs::read(path).ok()?;
    let hash = Sha256::digest(&bytes);
    Some(hash.iter().map(|b| format!("{b:02x}")).collect())
}
pub async fn install_update(
    url: String,
    file_name: String,
    expected_size: Option<u64>,
    expected_hash: Option<String>,
) -> Result<serde_json::Value, String> {
    if !allowed_update_url(&url) {
        return Err("Untrusted update download URL".to_string());
    }
    let clean_name: String = file_name
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
        .collect();
    if clean_name.is_empty() {
        return Err("Invalid update filename".to_string());
    }
    let dest_dir: PathBuf = dirs::download_dir()
        .or_else(dirs::cache_dir)
        .unwrap_or_else(std::env::temp_dir);
    let _ = fs::create_dir_all(&dest_dir);
    let dest = dest_dir.join(&clean_name);
    let dest_s = dest.to_string_lossy().to_string();

    tokio::task::spawn_blocking(move || {
        let mut reused = false;
        if let Ok(meta) = fs::metadata(&dest) {
            if meta.is_file() && meta.len() > 0 {
                let hash_match = expected_hash
                    .as_deref()
                    .map(|h| h.trim().to_ascii_lowercase())
                    .filter(|h| h.len() == 64)
                    .map(|want| file_sha256_hex(&dest).as_deref() == Some(want.as_str()))
                    .unwrap_or(false);
                let size_match = expected_size
                    .filter(|&s| s > 0)
                    .map(|want| meta.len() == want)
                    .unwrap_or(false);
                if hash_match || size_match {
                    reused = true;
                }
            }
        }

        if !reused {
            let ok = if cfg!(target_os = "windows") {
                let script = format!(
                    "Invoke-WebRequest -Uri '{}' -OutFile '{}' -UseBasicParsing",
                    url.replace('\'', "''"),
                    dest_s.replace('\'', "''")
                );
                Command::new("powershell")
                    .args(["-NoProfile", "-Command", &script])
                    .status()
                    .map(|s| s.success())
                    .unwrap_or(false)
            } else {
                Command::new("curl")
                    .args(["-fSL", "--retry", "2", "-o", &dest_s, &url])
                    .status()
                    .map(|s| s.success())
                    .unwrap_or(false)
            };
            if !ok || !dest.is_file() {
                return Err("Failed to download update package".to_string());
            }
        }

        let low = clean_name.to_ascii_lowercase();
        let mut installed = false;
        if low.ends_with(".zst") && cfg!(target_os = "linux") {
            let esc = dest_s.replace('\'', "'\\''");
            let sh = format!(
                "if command -v bsdtar >/dev/null 2>&1; then bsdtar -xpf '{esc}' --exclude='.PKGINFO' --exclude='.BUILDINFO' --exclude='.MTREE' --exclude='.INSTALL' -C / usr; else tar --zstd -xpf '{esc}' -C / usr; fi"
            );
            let out = Command::new("pkexec")
                .args(["sh", "-c", &sh])
                .output()
                .map_err(|e| format!("Authorization failed: {e}"))?;
            if !out.status.success() {
                let code = out.status.code().unwrap_or(-1);
                let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
                let msg = if stderr.is_empty() && code == 126 {
                    "Authorization cancelled".to_string()
                } else if !stderr.is_empty() {
                    stderr
                } else {
                    format!("Failed to extract update into /usr (status {code})")
                };
                return Err(msg);
            }
            installed = true;
        } else if low.ends_with(".appimage") {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                if let Ok(meta) = fs::metadata(&dest) {
                    let mut perms = meta.permissions();
                    perms.set_mode(0o755);
                    let _ = fs::set_permissions(&dest, perms);
                }
            }
            if cfg!(target_os = "linux") {
                let _ = Command::new("xdg-open").arg(&dest_dir).spawn();
            }
        } else if low.ends_with(".exe") {
            let _ = Command::new(&dest).spawn();
        }

        Ok(serde_json::json!({
            "ok": true,
            "path": dest_s,
            "fileName": clean_name,
            "reused": reused,
            "installed": installed,
        }))
    })
    .await
    .map_err(|e| e.to_string())?
}
