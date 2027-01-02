mod drag;

use cavira_files_core::{
    app_usage, archive, batch, compare, compat, config, duplicates, files, indexer, media_stream,
    network, ops, packages, places, quickshare, recent,
    state::AppState,
    stats, tags, terminal, themes, updater, virtual_fs,
};
use serde_json::Value;
use std::collections::HashMap;
use tauri::{Emitter, Manager};

fn make_core_handle(app: &tauri::AppHandle) -> compat::AppHandle {
    let handle = compat::AppHandle::new();
    let app_ev = app.clone();
    handle.subscribe(move |event, payload| {
        let _ = app_ev.emit(event, payload.clone());
    });
    let app_ex = app.clone();
    handle.set_exit_handler(move |code| {
        app_ex.exit(code);
    });
    handle
}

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
                if let Ok(clients) = serde_json::from_slice::<Value>(&out.stdout) {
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
        let clients: Value = serde_json::from_slice(&out.stdout).map_err(|e| e.to_string())?;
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

#[tauri::command]
fn config_get(state: tauri::State<'_, AppState>) -> Result<Value, String> {
    config::config_get(compat::State::new(state.inner()))
}
#[tauri::command]
fn config_post(state: tauri::State<'_, AppState>, body: Value) -> Result<Value, String> {
    config::config_post(compat::State::new(state.inner()), body)
}
#[tauri::command]
async fn places_get() -> Result<Value, String> {
    places::places_get().await
}
#[tauri::command]
async fn places_post(state: tauri::State<'_, AppState>, body: Value) -> Result<Value, String> {
    places::places_post(compat::State::new(state.inner()), body).await
}
#[tauri::command]
async fn files_list(state: tauri::State<'_, AppState>, dir: String) -> Result<Value, String> {
    files::files_list(compat::State::new(state.inner()), dir).await
}
#[tauri::command]
async fn files_hash(path: String, algo: Option<String>) -> Result<Value, String> {
    files::files_hash(path, algo).await
}
#[tauri::command]
async fn files_export(
    state: tauri::State<'_, AppState>,
    archive_path: String,
    entries: Option<Vec<String>>,
    dest_path: String,
) -> Result<Value, String> {
    files::files_export(compat::State::new(state.inner()), archive_path, entries, dest_path).await
}
#[tauri::command]
async fn files_info(state: tauri::State<'_, AppState>, path: String, calc_size: Option<bool>) -> Result<Value, String> {
    files::files_info(compat::State::new(state.inner()), path, calc_size).await
}
#[tauri::command]
fn dirsize_start(app: tauri::AppHandle, state: tauri::State<'_, AppState>, id: String, path: String) -> Result<Value, String> {
    files::dirsize_start(make_core_handle(&app), compat::State::new(state.inner()), id, path)
}
#[tauri::command]
fn dirsize_control(state: tauri::State<'_, AppState>, id: String, action: String) -> Result<Value, String> {
    files::dirsize_control(compat::State::new(state.inner()), id, action)
}
#[tauri::command]
async fn files_summary(paths: Vec<String>) -> Result<Value, String> {
    files::files_summary(paths).await
}
#[tauri::command]
async fn files_search(dir: String, query: String, recursive: Option<bool>, names: Option<bool>, content: Option<bool>, hidden: Option<bool>) -> Result<Value, String> {
    files::files_search(dir, query, recursive, names, content, hidden).await
}
#[tauri::command]
async fn files_git(dir: String, cmd: Option<String>, branch: Option<String>) -> Result<Value, String> {
    files::files_git(dir, cmd, branch).await
}
#[tauri::command]
fn files_watch_start(app: tauri::AppHandle, state: tauri::State<'_, AppState>, id: String, dir: String) -> Result<(), String> {
    files::files_watch_start(make_core_handle(&app), compat::State::new(state.inner()), id, dir)
}
#[tauri::command]
fn files_watch_stop(state: tauri::State<'_, AppState>, id: String) {
    files::files_watch_stop(compat::State::new(state.inner()), id)
}
#[tauri::command]
async fn audio_meta(path: String) -> Result<Value, String> {
    files::audio_meta(path).await
}
#[tauri::command]
async fn file_metadata(path: String) -> Result<Value, String> {
    files::file_metadata(path).await
}
#[tauri::command]
async fn video_preview_frames(state: tauri::State<'_, AppState>, path: String, positions: Vec<f64>) -> Result<Vec<String>, String> {
    files::video_preview_frames(compat::State::new(state.inner()), path, positions).await
}
#[tauri::command]
fn fs_operations_get(state: tauri::State<'_, AppState>) -> Result<Value, String> {
    ops::fs_operations_get(compat::State::new(state.inner()))
}
#[tauri::command]
fn fs_operations_post(state: tauri::State<'_, AppState>, body: Value) -> Result<Value, String> {
    ops::fs_operations_post(compat::State::new(state.inner()), body)
}
#[tauri::command]
fn fs_suggest(dir: String, name: String, directory: Option<bool>) -> Result<Value, String> {
    ops::fs_suggest(dir, name, directory)
}
#[tauri::command]
fn fs_control(app: tauri::AppHandle, state: tauri::State<'_, AppState>, id: String, action: String) -> Result<Value, String> {
    ops::fs_control(make_core_handle(&app), compat::State::new(state.inner()), id, action)
}
#[tauri::command]
async fn fs_action(app: tauri::AppHandle, state: tauri::State<'_, AppState>, body: Value) -> Result<Value, String> {
    ops::fs_action(make_core_handle(&app), compat::State::new(state.inner()), body).await
}
#[tauri::command]
fn defaults_get() -> Result<Value, String> {
    ops::defaults_get()
}
#[tauri::command]
fn defaults_post(body: Value) -> Result<Value, String> {
    ops::defaults_post(body)
}
#[tauri::command]
async fn apps_list() -> Result<Value, String> {
    ops::apps_list().await
}
#[tauri::command]
async fn open_with_list(path: String) -> Result<Value, String> {
    ops::open_with_list(path).await
}
#[tauri::command]
fn open_item(state: tauri::State<'_, AppState>, path: String, app: Option<Value>) -> Result<Value, String> {
    ops::open_item(compat::State::new(state.inner()), path, app)
}
#[tauri::command]
fn run_executable(path: String) -> Result<Value, String> {
    ops::run_executable(path)
}
#[tauri::command]
fn list_terminals(state: tauri::State<'_, AppState>) -> Result<Value, String> {
    ops::list_terminals(compat::State::new(state.inner()))
}
#[tauri::command]
fn open_terminal(state: tauri::State<'_, AppState>, path: String, preferred: Option<String>) -> Result<Value, String> {
    ops::open_terminal(compat::State::new(state.inner()), path, preferred)
}
#[tauri::command]
fn clipboard_copy(paths: Vec<String>) -> Result<Value, String> {
    ops::clipboard_copy(paths)
}
#[tauri::command]
fn upload_file(dir: String, name: String, data: Vec<u8>) -> Result<Value, String> {
    ops::upload_file(dir, name, data)
}
#[tauri::command]
async fn download_urls(app: tauri::AppHandle, state: tauri::State<'_, AppState>, urls: Vec<String>, dest_path: String, operation_id: Option<String>) -> Result<Value, String> {
    ops::download_urls(make_core_handle(&app), compat::State::new(state.inner()), urls, dest_path, operation_id).await
}
#[tauri::command]
async fn clean_metadata(path: String) -> Result<Value, String> {
    ops::clean_metadata(path).await
}
#[tauri::command]
async fn packages_list() -> Result<Value, String> {
    packages::packages_list().await
}
#[tauri::command]
async fn packages_install(id: String, manager: Option<String>) -> Result<Value, String> {
    packages::packages_install(id, manager).await
}
#[tauri::command]
fn app_version() -> String {
    updater::app_version()
}
#[tauri::command]
fn app_commit() -> String {
    updater::app_commit()
}
#[tauri::command]
fn app_install_status() -> Value {
    updater::app_install_status()
}
#[tauri::command]
fn open_url(url: String) -> Result<(), String> {
    updater::open_url(url)
}
#[tauri::command]
fn restart_app(app: tauri::AppHandle) -> Result<(), String> {
    updater::restart_app(make_core_handle(&app))
}
#[tauri::command]
async fn updater_fetch(url: String) -> Result<Value, String> {
    updater::updater_fetch(url).await
}
#[tauri::command]
async fn install_update(url: String, file_name: String, expected_size: Option<u64>, expected_hash: Option<String>) -> Result<Value, String> {
    updater::install_update(url, file_name, expected_size, expected_hash).await
}
#[tauri::command]
fn indexer_status(state: tauri::State<'_, AppState>) -> Value {
    indexer::indexer_status(compat::State::new(state.inner()))
}
#[tauri::command]
async fn indexer_dir_size(state: tauri::State<'_, AppState>, path: String) -> Result<Value, String> {
    indexer::indexer_dir_size(compat::State::new(state.inner()), path).await
}
#[tauri::command]
async fn indexer_start(app: tauri::AppHandle, state: tauri::State<'_, AppState>, root: Option<String>, threads: Option<usize>, delay_ms: Option<u64>) -> Result<Value, String> {
    indexer::indexer_start(make_core_handle(&app), compat::State::new(state.inner()), root, threads, delay_ms).await
}
#[tauri::command]
fn indexer_control(action: String) -> Result<Value, String> {
    indexer::indexer_control(action)
}
#[tauri::command]
fn indexer_tune(threads: Option<usize>, delay_ms: Option<u64>) -> Value {
    indexer::indexer_tune(threads, delay_ms)
}
#[tauri::command]
async fn stats_get(state: tauri::State<'_, AppState>, refresh: Option<bool>) -> Result<Value, String> {
    stats::stats_get(compat::State::new(state.inner()), refresh).await
}
#[tauri::command]
fn disk_stats() -> Value {
    stats::disk_stats()
}
#[tauri::command]
async fn manage_categories(state: tauri::State<'_, AppState>, refresh: Option<bool>) -> Result<Value, String> {
    stats::manage_categories(compat::State::new(state.inner()), refresh).await
}
#[tauri::command]
async fn manage_items(state: tauri::State<'_, AppState>, category: String) -> Result<Value, String> {
    stats::manage_items(compat::State::new(state.inner()), category).await
}
#[tauri::command]
fn manage_delete(state: tauri::State<'_, AppState>, paths: Vec<String>, permanent: Option<bool>) -> Result<Value, String> {
    stats::manage_delete(compat::State::new(state.inner()), paths, permanent)
}
#[tauri::command]
async fn apps_storage_usage(state: tauri::State<'_, AppState>, refresh: Option<bool>) -> Result<Value, String> {
    app_usage::apps_storage_usage(compat::State::new(state.inner()), refresh).await
}
#[tauri::command]
async fn app_clear_data(state: tauri::State<'_, AppState>, id: String, kind: String) -> Result<Value, String> {
    app_usage::app_clear_data(compat::State::new(state.inner()), id, kind).await
}
#[tauri::command]
async fn virtual_devices(state: tauri::State<'_, AppState>) -> Result<Value, String> {
    virtual_fs::virtual_devices(compat::State::new(state.inner())).await
}
#[tauri::command]
fn media_stream_info() -> Value {
    media_stream::media_stream_info()
}
#[tauri::command]
async fn recent_files(limit: Option<usize>) -> Value {
    tokio::task::spawn_blocking(move || recent::recent_files(limit))
        .await
        .unwrap_or_else(|_| serde_json::json!({ "items": [] }))
}
#[tauri::command]
async fn batch_rename(items: Vec<batch::RenamePair>) -> Result<Value, String> {
    tokio::task::spawn_blocking(move || batch::batch_rename(items))
        .await
        .map_err(|e| e.to_string())?
}
#[tauri::command]
async fn find_duplicates(
    state: tauri::State<'_, AppState>,
    root: Option<String>,
    min_size: Option<u64>,
    max_groups: Option<usize>,
) -> Result<Value, String> {
    let st = state.inner().clone();
    tokio::task::spawn_blocking(move || duplicates::find_duplicates(&st, root, min_size, max_groups))
        .await
        .map_err(|e| e.to_string())?
}
#[tauri::command]
async fn archive_extract_password(
    file: String,
    dest: String,
    password: Option<String>,
) -> Result<Value, String> {
    tokio::task::spawn_blocking(move || archive::archive_extract_password(file, dest, password))
        .await
        .map_err(|e| e.to_string())?
}
#[tauri::command]
async fn archive_is_encrypted(file: String) -> Result<bool, String> {
    tokio::task::spawn_blocking(move || archive::archive_is_encrypted(file))
        .await
        .map_err(|e| e.to_string())?
}
#[tauri::command]
fn network_hosts_list(state: tauri::State<'_, AppState>) -> Value {
    network::hosts_list(state.inner())
}
#[tauri::command]
fn network_hosts_save(state: tauri::State<'_, AppState>, host: Value) -> Result<Value, String> {
    network::host_save(state.inner(), host)
}
#[tauri::command]
fn network_hosts_delete(state: tauri::State<'_, AppState>, id: String) -> Result<Value, String> {
    network::host_delete(state.inner(), id)
}
#[tauri::command]
async fn network_hosts_test(
    state: tauri::State<'_, AppState>,
    id: String,
    password: Option<String>,
) -> Result<Value, String> {
    let st = state.inner().clone();
    tokio::task::spawn_blocking(move || network::host_test(&st, id, password))
        .await
        .map_err(|e| e.to_string())?
}
#[tauri::command]
async fn terminal_spawn(
    app: tauri::AppHandle,
    id: String,
    cwd: String,
    cols: u16,
    rows: u16,
) -> Result<Value, String> {
    let h = make_core_handle(&app);
    tokio::task::spawn_blocking(move || terminal::spawn(h, id, cwd, cols, rows))
        .await
        .map_err(|e| e.to_string())?
}
#[tauri::command]
fn terminal_write(id: String, data: String) -> Result<(), String> {
    terminal::write(id, data)
}
#[tauri::command]
fn terminal_resize(id: String, cols: u16, rows: u16) -> Result<(), String> {
    terminal::resize(id, cols, rows)
}
#[tauri::command]
fn terminal_kill(id: String) -> Result<(), String> {
    terminal::kill(id)
}
#[tauri::command]
async fn network_hosts_unlock(
    state: tauri::State<'_, AppState>,
    id: String,
    password: String,
) -> Result<Value, String> {
    let st = state.inner().clone();
    tokio::task::spawn_blocking(move || network::host_unlock(&st, id, password))
        .await
        .map_err(|e| e.to_string())?
}
#[tauri::command]
async fn archive_unlock(
    state: tauri::State<'_, AppState>,
    file: String,
    password: String,
) -> Result<bool, String> {
    let st = state.inner().clone();
    tokio::task::spawn_blocking(move || {
        archive::list_archive_with_password(&file, Some(&password))?;
        if let Ok(mut map) = st.archive_passwords.lock() {
            map.insert(file, password);
        }
        Ok(true)
    })
    .await
    .map_err(|e| e.to_string())?
}
#[tauri::command]
fn themes_list(state: tauri::State<'_, AppState>) -> Value {
    themes::themes_list(state.inner())
}
#[tauri::command]
fn themes_set(state: tauri::State<'_, AppState>, name: String) -> Result<Value, String> {
    themes::themes_set(state.inner(), name)
}
#[tauri::command]
async fn themes_import(
    state: tauri::State<'_, AppState>,
    source_path: String,
) -> Result<Value, String> {
    let st = state.inner().clone();
    tokio::task::spawn_blocking(move || themes::themes_import(&st, source_path))
        .await
        .map_err(|e| e.to_string())?
}
#[tauri::command]
fn themes_delete(state: tauri::State<'_, AppState>, name: String) -> Result<Value, String> {
    themes::themes_delete(state.inner(), name)
}
#[tauri::command]
fn tags_get(state: tauri::State<'_, AppState>) -> Value {
    tags::tags_get(state.inner())
}
#[tauri::command]
fn tags_set(
    state: tauri::State<'_, AppState>,
    paths: Vec<String>,
    tags_list: Vec<String>,
) -> Result<Value, String> {
    tags::tags_set(state.inner(), paths, tags_list)
}
#[tauri::command]
fn tags_toggle(
    state: tauri::State<'_, AppState>,
    paths: Vec<String>,
    tag: String,
) -> Result<Value, String> {
    tags::tags_toggle(state.inner(), paths, tag)
}
#[tauri::command]
fn tags_palette_set(state: tauri::State<'_, AppState>, palette: Value) -> Result<Value, String> {
    tags::tags_palette_set(state.inner(), palette)
}
#[tauri::command]
async fn archive_create(
    paths: Vec<String>,
    dest: String,
    format: String,
    level: Option<u8>,
    split_mb: Option<u64>,
    password: Option<String>,
) -> Result<Value, String> {
    tokio::task::spawn_blocking(move || {
        archive::archive_create(paths, dest, format, level, split_mb, password)
    })
    .await
    .map_err(|e| e.to_string())?
}
#[tauri::command]
async fn compare_dirs(left: String, right: String, include_hidden: bool) -> Result<Value, String> {
    tokio::task::spawn_blocking(move || compare::compare_dirs(left, right, include_hidden))
        .await
        .map_err(|e| e.to_string())?
}
#[tauri::command]
async fn quick_look_text(path: String, max_bytes: Option<usize>) -> Result<Value, String> {
    tokio::task::spawn_blocking(move || files::quick_look_text(path, max_bytes))
        .await
        .map_err(|e| e.to_string())?
}
#[tauri::command]
fn quickshare_get(state: tauri::State<'_, AppState>) -> Result<Value, String> {
    quickshare::quickshare_get(compat::State::new(state.inner()))
}
#[tauri::command]
fn quickshare_post(app: tauri::AppHandle, state: tauri::State<'_, AppState>, body: Value) -> Result<Value, String> {
    quickshare::quickshare_post(make_core_handle(&app), compat::State::new(state.inner()), body)
}
#[tauri::command]
fn quickshare_status(state: tauri::State<'_, AppState>) -> Result<Value, String> {
    quickshare::quickshare_status(compat::State::new(state.inner()))
}
#[tauri::command]
async fn quickshare_peers(timeout_ms: Option<u64>) -> Result<Value, String> {
    quickshare::quickshare_peers(timeout_ms).await
}
#[tauri::command]
fn quickshare_send(app: tauri::AppHandle, state: tauri::State<'_, AppState>, body: Value) -> Result<Value, String> {
    quickshare::quickshare_send(make_core_handle(&app), compat::State::new(state.inner()), body)
}
#[tauri::command]
fn quickshare_active(app: tauri::AppHandle, state: tauri::State<'_, AppState>, active: bool) -> Result<Value, String> {
    quickshare::quickshare_active(make_core_handle(&app), compat::State::new(state.inner()), active)
}
#[tauri::command]
fn quickshare_decision(state: tauri::State<'_, AppState>, request_id: String, decision: String) -> Result<Value, String> {
    quickshare::quickshare_decision(compat::State::new(state.inner()), request_id, decision)
}

#[cfg(target_os = "linux")]
fn trim_heap() {
    unsafe extern "C" {
        fn malloc_trim(pad: usize) -> std::os::raw::c_int;
    }
    unsafe {
        let _ = malloc_trim(0);
    }
}

#[cfg(not(target_os = "linux"))]
fn trim_heap() {}

#[cfg(target_os = "linux")]
fn optimize_webview(window: &tauri::WebviewWindow) {
    use webkit2gtk::{
        CacheModel, MemoryPressureSettings, SettingsExt, WebContextExt, WebViewExt,
        WebsiteDataManager,
    };
    let mut mps = MemoryPressureSettings::new();
    mps.set_memory_limit(220);
    mps.set_poll_interval(15.0);
    mps.set_strict_threshold(0.85);
    mps.set_conservative_threshold(0.6);
    mps.set_kill_threshold(0.0);
    WebsiteDataManager::set_memory_pressure_settings(&mut mps);
    let _ = window.with_webview(|wv| {
        let webview = wv.inner();
        if let Some(ctx) = webview.context() {
            ctx.set_cache_model(CacheModel::DocumentViewer);
            ctx.set_spell_checking_enabled(false);
        }
        if let Some(settings) = webview.settings() {
            settings.set_enable_page_cache(false);
            settings.set_enable_offline_web_application_cache(false);
            settings.set_enable_dns_prefetching(false);
            settings.set_enable_media_stream(false);
            settings.set_enable_webrtc(false);
            settings.set_enable_webgl(false);
            settings.set_enable_back_forward_navigation_gestures(false);
            settings.set_enable_spatial_navigation(false);
            settings.set_enable_site_specific_quirks(false);
            settings.set_enable_write_console_messages_to_stdout(cfg!(debug_assertions));
            settings.set_enable_developer_extras(cfg!(debug_assertions));
            settings.set_enable_smooth_scrolling(true);
        }
    });
}

#[cfg(not(target_os = "linux"))]
fn optimize_webview(_window: &tauri::WebviewWindow) {}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let _rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .thread_name("files-rt")
        .enable_all()
        .build()
        .ok()
        .inspect(|rt| tauri::async_runtime::set(rt.handle().clone()));

    tauri::Builder::default()
        .register_asynchronous_uri_scheme_protocol("files", |ctx, req, responder| {
            let app = ctx.app_handle().clone();
            let method = req.method().as_str().to_string();
            let uri = req.uri().to_string();
            let mut headers = HashMap::new();
            for (k, v) in req.headers() {
                if let Ok(vs) = v.to_str() {
                    headers.insert(k.as_str().to_ascii_lowercase(), vs.to_string());
                }
            }
            let body = req.body().clone();
            tauri::async_runtime::spawn(async move {
                let state = app.state::<AppState>().inner().clone();
                let core_req = compat::http::Request::with_parts(method, uri, headers, body);
                let core_resp = files::handle_protocol_async(state, core_req).await;
                let mut builder = tauri::http::Response::builder().status(core_resp.status.0);
                for (k, v) in core_resp.headers {
                    builder = builder.header(k.as_str(), v.as_str());
                }
                let resp = builder
                    .body(core_resp.body)
                    .unwrap_or_else(|_| tauri::http::Response::builder().status(500).body(Vec::new()).unwrap());
                responder.respond(resp);
            });
        })
        .invoke_handler(tauri::generate_handler![
            close_app,
            open_sub_window,
            close_sub_window,
            set_window_blur,
            config_get,
            config_post,
            places_get,
            places_post,
            files_list,
            files_hash,
            files_export,
            files_info,
            dirsize_start,
            dirsize_control,
            files_summary,
            files_search,
            files_git,
            files_watch_start,
            files_watch_stop,
            audio_meta,
            file_metadata,
            video_preview_frames,
            fs_operations_get,
            fs_operations_post,
            fs_suggest,
            fs_control,
            fs_action,
            defaults_get,
            defaults_post,
            apps_list,
            open_with_list,
            open_item,
            run_executable,
            list_terminals,
            open_terminal,
            clipboard_copy,
            upload_file,
            download_urls,
            clean_metadata,
            packages_list,
            packages_install,
            app_version,
            app_commit,
            app_install_status,
            open_url,
            restart_app,
            updater_fetch,
            install_update,
            indexer_status,
            indexer_dir_size,
            indexer_start,
            indexer_control,
            indexer_tune,
            drag::start_external_drag,
            stats_get,
            disk_stats,
            manage_categories,
            manage_items,
            manage_delete,
            apps_storage_usage,
            app_clear_data,
            virtual_devices,
            media_stream_info,
            recent_files,
            batch_rename,
            find_duplicates,
            archive_extract_password,
            archive_is_encrypted,
            archive_unlock,
            network_hosts_list,
            network_hosts_save,
            network_hosts_delete,
            network_hosts_test,
            network_hosts_unlock,
            terminal_spawn,
            terminal_write,
            terminal_resize,
            terminal_kill,
            themes_list,
            themes_set,
            themes_import,
            themes_delete,
            tags_get,
            tags_set,
            tags_toggle,
            tags_palette_set,
            archive_create,
            compare_dirs,
            quick_look_text,
            quickshare_get,
            quickshare_post,
            quickshare_status,
            quickshare_peers,
            quickshare_send,
            quickshare_active,
            quickshare_decision,
        ])
        .setup(|app| {
            let app_data = app.path().app_data_dir()?;
            let cache_dir = app.path().app_cache_dir()?;
            let state = AppState::new(app_data, cache_dir)?;
            let state_bg = state.clone();
            let core_handle = make_core_handle(app.handle());
            app.manage(state);

            let win = app
                .config()
                .app
                .windows
                .first()
                .cloned()
                .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "Missing window config"))?;
            let built = tauri::WebviewWindowBuilder::from_config(app.handle(), &win)?.build()?;
            optimize_webview(&built);
            drag::attach_native_file_drop(&built);

            std::thread::spawn(move || {
                quickshare::boot(core_handle.clone(), &state_bg);
                places::boot_watch(core_handle);
                loop {
                    std::thread::sleep(std::time::Duration::from_secs(30));
                    trim_heap();
                }
            });
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("Failed to run desktop application");
}
