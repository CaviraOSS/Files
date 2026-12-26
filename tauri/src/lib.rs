mod archive;
mod config;
mod files;
mod mtp;
mod ops;
mod places;
mod quickshare;
mod quickshare_crypto;
mod quickshare_mdns;
mod quickshare_proto;
mod state;
mod stats;
mod trash;

use state::AppState;
use tauri::Manager;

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

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .register_uri_scheme_protocol("files", |ctx, req| {
            let state = ctx.app_handle().state::<AppState>();
            files::handle_protocol(&state, req)
        })
        .invoke_handler(tauri::generate_handler![
            close_app,
            set_window_blur,
            config::config_get,
            config::config_post,
            places::places_get,
            places::places_post,
            files::files_list,
            files::files_hash,
            files::files_export,
            files::files_summary,
            files::files_search,
            files::files_git,
            files::files_watch_start,
            files::files_watch_stop,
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
            ops::open_terminal,
            ops::clipboard_copy,
            ops::upload_file,
            stats::stats_get,
            stats::manage_categories,
            stats::manage_items,
            stats::manage_delete,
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
            app.manage(state);

            let win = app
                .config()
                .app
                .windows
                .first()
                .cloned()
                .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "Missing window config"))?;
            tauri::WebviewWindowBuilder::from_config(app.handle(), &win)?.build()?;
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("Failed to run desktop application");
}
