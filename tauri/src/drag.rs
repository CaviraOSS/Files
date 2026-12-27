use std::path::PathBuf;
use tauri::{Emitter, WebviewWindow};

const DRAG_ICON: &[u8] = include_bytes!("../icons/32x32.png");

#[tauri::command]
pub fn start_external_drag(window: WebviewWindow, paths: Vec<String>, icon_bytes: Option<Vec<u8>>) -> Result<(), String> {
    let valid: Vec<PathBuf> = paths
        .into_iter()
        .filter(|p| !p.trim().is_empty() && !p.starts_with("/adb/") && !p.starts_with("/mtp/") && !p.contains("!/"))
        .map(PathBuf::from)
        .filter(|p| p.exists())
        .collect();
    if valid.is_empty() {
        return Ok(());
    }

    let raw_icon = icon_bytes
        .filter(|b| !b.is_empty())
        .unwrap_or_else(|| DRAG_ICON.to_vec());

    let win = window.clone();
    let emit_win = window.clone();
    window
        .run_on_main_thread(move || {
            let item = drag::DragItem::Files(valid);
            let icon = drag::Image::Raw(raw_icon);
            let opts = drag::Options::default();
            let on_done = move |_result, _pos| {
                let _ = emit_win.emit("external-drag-ended", ());
            };
            #[cfg(target_os = "linux")]
            {
                let Ok(gtk_win) = win.gtk_window() else {
                    return;
                };
                let _ = drag::start_drag(&gtk_win, item, icon, on_done, opts);
            }
            #[cfg(not(target_os = "linux"))]
            {
                let _ = drag::start_drag(&win, item, icon, on_done, opts);
            }
        })
        .map_err(|e| e.to_string())
}
