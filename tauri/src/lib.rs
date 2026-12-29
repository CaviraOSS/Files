mod adb;
mod app_usage;
mod archive;
mod config;
mod drag;
mod files;
mod indexer;
mod mtp;
mod ops;
mod packages;
mod places;
mod quickshare;
mod quickshare_crypto;
mod quickshare_mdns;
mod quickshare_proto;
mod state;
mod stats;
mod trash;
mod updater;
mod virtual_fs;

use state::AppState;
use tauri::Manager;

#[tauri::command]
fn close_app(app: tauri::AppHandle) {
    app.exit(0);
}

#[cfg(target_os = "linux")]
fn lua_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '\\' | '"' => {
                out.push('\\');
                out.push(ch);
            }
            '\n' | '\r' => {}
            _ => out.push(ch),
        }
    }
    out
}

#[cfg(target_os = "linux")]
fn regex_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        if "\\.^$|?*+()[]{}".contains(ch) {
            out.push('\\');
        }
        out.push(ch);
    }
    out
}

#[cfg(target_os = "linux")]
fn register_hyprland_float(label: &str, title: &str, width: f64, height: f64, pin: bool) {
    if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_none() {
        return;
    }
    let rule_name = lua_escape(&format!("aye-sub-{label}"));
    let title_re = lua_escape(&format!("^{}$", regex_escape(title)));
    let size = format!("{} {}", width.round() as i64, height.round() as i64);
    let lua = format!(
        "hl.window_rule({{ name = \"{rule_name}\", match = {{ title = \"{title_re}\" }}, float = true, center = true, pin = {pin}, size = \"{size}\" }})"
    );
    let eval_res = std::process::Command::new("hyprctl")
        .args(["eval", &lua])
        .output();
    if let Ok(out) = eval_res {
        if out.status.success() && !String::from_utf8_lossy(&out.stdout).contains("error:") {
            return;
        }
    }
    let pid = std::process::id() as u64;
    let mut addr = None;
    for _ in 0..15 {
        if let Ok(out) = std::process::Command::new("hyprctl")
            .args(["clients", "-j"])
            .output()
        {
            if out.status.success() {
                if let Ok(clients) = serde_json::from_slice::<serde_json::Value>(&out.stdout) {
                    addr = clients
                        .as_array()
                        .and_then(|list| {
                            list.iter().find(|c| {
                                c.get("pid").and_then(|v| v.as_u64()) == Some(pid)
                                    && c.get("title").and_then(|v| v.as_str()) == Some(title)
                            })
                        })
                        .and_then(|c| c.get("address").and_then(|v| v.as_str()).map(String::from));
                }
            }
        }
        if addr.is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(80));
    }
    let Some(addr) = addr else { return };
    let target = format!("address:{addr}");
    let _ = std::process::Command::new("hyprctl")
        .args(["dispatch", "setfloating", &target])
        .output();
    let sz = format!("exact {} {},{}", width.round() as i64, height.round() as i64, target);
    let _ = std::process::Command::new("hyprctl")
        .args(["dispatch", "resizewindowpixel", &sz])
        .output();
    let _ = std::process::Command::new("hyprctl")
        .args(["dispatch", "centerwindow"])
        .output();
}

#[tauri::command]
fn open_sub_window(
    app: tauri::AppHandle,
    label: String,
    url: String,
    title: String,
    width: f64,
    height: f64,
) -> Result<(), String> {
    let w = width.max(320.0);
    let h = height.max(200.0);
    let pin = label == "ops-window";
    #[cfg(target_os = "linux")]
    register_hyprland_float(&label, &title, w, h, pin);
    if let Some(existing) = app.get_webview_window(&label) {
        let _ = existing.set_title(&title);
        let _ = existing.show();
        let _ = existing.unminimize();
        let _ = existing.set_focus();
        return Ok(());
    }
    let win = tauri::WebviewWindowBuilder::new(&app, label, tauri::WebviewUrl::App(url.into()))
        .title(&title)
        .inner_size(w, h)
        .min_inner_size(320.0, 200.0)
        .transparent(true)
        .decorations(false)
        .always_on_top(pin)
        .resizable(true)
        .build()
        .map_err(|e| e.to_string())?;
    let _ = win.center();
    Ok(())
}

#[tauri::command]
fn close_sub_window(app: tauri::AppHandle, label: String) {
    if let Some(win) = app.get_webview_window(&label) {
        let _ = win.close();
    }
}

#[cfg(target_os = "linux")]
fn set_hyprland_blur(enabled: bool) -> Result<bool, String> {
    if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_none() {
        return Ok(false);
    }
    let pid = std::process::id() as u64;
    let mut addr = None;
    for attempt in 0..4 {
        let out = std::process::Command::new("hyprctl")
            .args(["clients", "-j"])
            .output()
            .map_err(|e| e.to_string())?;
        if !out.status.success() {
            return Ok(false);
        }
        let clients: serde_json::Value =
            serde_json::from_slice(&out.stdout).map_err(|e| e.to_string())?;
        addr = clients
            .as_array()
            .and_then(|list| {
                list.iter()
                    .find(|c| c.get("pid").and_then(|v| v.as_u64()) == Some(pid))
            })
            .and_then(|c| c.get("address").and_then(|v| v.as_str()).map(String::from));
        if addr.is_some() || attempt == 3 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(150));
    }
    let Some(addr) = addr else {
        return Ok(false);
    };
    let target = format!("address:{addr}");
    let val = if enabled { "false" } else { "true" };
    for prop in ["no_blur", "noblur"] {
        let res = std::process::Command::new("hyprctl")
            .args(["setprop", &target, prop, val])
            .output()
            .map_err(|e| e.to_string())?;
        let text = String::from_utf8_lossy(&res.stdout);
        if res.status.success() && !text.contains("prop not found") {
            return Ok(true);
        }
    }
    Ok(false)
}

#[tauri::command]
async fn set_window_blur(window: tauri::WebviewWindow, enabled: bool, radius: f64) -> Result<bool, String> {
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
    #[cfg(target_os = "linux")]
    {
        let _ = (window, radius);
        return tokio::task::spawn_blocking(move || set_hyprland_blur(enabled))
            .await
            .map_err(|e| e.to_string())?;
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
    {
        let _ = (window, enabled, radius);
        Ok(false)
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .register_asynchronous_uri_scheme_protocol("files", |ctx, req, responder| {
            let app = ctx.app_handle().clone();
            tauri::async_runtime::spawn_blocking(move || {
                let state = app.state::<AppState>();
                responder.respond(files::handle_protocol(&state, req));
            });
        })
        .invoke_handler(tauri::generate_handler![
            close_app,
            open_sub_window,
            close_sub_window,
            set_window_blur,
            config::config_get,
            config::config_post,
            places::places_get,
            places::places_post,
            files::files_list,
            files::files_hash,
            files::files_export,
            files::files_info,
            files::dirsize_start,
            files::dirsize_control,
            files::files_summary,
            files::files_search,
            files::files_git,
            files::files_watch_start,
            files::files_watch_stop,
            files::audio_meta,
            files::video_preview_frames,
            ops::fs_operations_get,
            ops::fs_operations_post,
            ops::fs_suggest,
            ops::fs_control,
            ops::fs_action,
            ops::defaults_get,
            ops::defaults_post,
            ops::apps_list,
            ops::open_with_list,
            ops::open_item,
            ops::run_executable,
            ops::list_terminals,
            ops::open_terminal,
            packages::packages_list,
            packages::packages_install,
            updater::app_version,
            updater::app_commit,
            updater::open_url,
            updater::restart_app,
            updater::updater_fetch,
            updater::install_update,
            indexer::indexer_status,
            indexer::indexer_dir_size,
            indexer::indexer_start,
            indexer::indexer_control,
            indexer::indexer_tune,
            drag::start_external_drag,
            ops::clipboard_copy,
            ops::upload_file,
            ops::download_urls,
            stats::stats_get,
            stats::disk_stats,
            stats::manage_categories,
            stats::manage_items,
            stats::manage_delete,
            app_usage::apps_storage_usage,
            app_usage::app_clear_data,
            virtual_fs::virtual_devices,
            quickshare::quickshare_get,
            quickshare::quickshare_post,
            quickshare::quickshare_status,
            quickshare::quickshare_peers,
            quickshare::quickshare_send,
            quickshare::quickshare_active,
            quickshare::quickshare_decision,
        ])
        .setup(|app| {
            let app_data = app.path().app_data_dir()?;
            let cache_dir = app.path().app_cache_dir()?;
            let state = AppState::new(app_data, cache_dir)?;
            quickshare::boot(app.handle().clone(), &state);
            places::boot_watch(app.handle().clone());
            app.manage(state);

            let win = app
                .config()
                .app
                .windows
                .first()
                .cloned()
                .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "Missing window config"))?;
            let built = tauri::WebviewWindowBuilder::from_config(app.handle(), &win)?.build()?;
            drag::attach_native_file_drop(&built);
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("Failed to run desktop application");
}
