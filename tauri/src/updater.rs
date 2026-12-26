use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn allowed_update_url(url: &str) -> bool {
    url.starts_with("https://github.com/CaviraOSS/Files/")
        || url.starts_with("https://api.github.com/repos/CaviraOSS/Files/")
        || url.starts_with("https://objects.githubusercontent.com/")
        || url.starts_with("https://release-assets.githubusercontent.com/")
}

#[tauri::command]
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

#[tauri::command]
pub fn app_version() -> String {
    env!("CARGO_PKG_VERSION").to_string()
}

#[tauri::command]
pub async fn install_update(url: String, file_name: String) -> Result<serde_json::Value, String> {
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
        let low = clean_name.to_ascii_lowercase();
        #[cfg(unix)]
        if low.ends_with(".appimage") {
            use std::os::unix::fs::PermissionsExt;
            if let Ok(meta) = fs::metadata(&dest) {
                let mut perms = meta.permissions();
                perms.set_mode(0o755);
                let _ = fs::set_permissions(&dest, perms);
            }
        }
        if low.ends_with(".exe") {
            let _ = Command::new(&dest).spawn();
        } else if cfg!(target_os = "linux") {
            let _ = Command::new("xdg-open").arg(&dest_dir).spawn();
        }
        Ok(serde_json::json!({
            "ok": true,
            "path": dest_s,
            "fileName": clean_name,
        }))
    })
    .await
    .map_err(|e| e.to_string())?
}
