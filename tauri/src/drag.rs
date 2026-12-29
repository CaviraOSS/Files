use std::path::PathBuf;
use tauri::{Emitter, WebviewWindow};

const DRAG_ICON: &[u8] = include_bytes!("../icons/32x32.png");

#[cfg(target_os = "linux")]
fn parse_file_uri(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.starts_with('#') {
        return None;
    }
    let stripped = trimmed.strip_prefix("file://")?;
    let path_part = if let Some(rest) = stripped.strip_prefix("localhost/") {
        format!("/{rest}")
    } else if stripped.starts_with('/') {
        stripped.to_string()
    } else {
        return None;
    };
    let decoded = percent_encoding::percent_decode_str(&path_part)
        .decode_utf8_lossy()
        .into_owned();
    if decoded.is_empty() {
        None
    } else {
        Some(decoded)
    }
}

#[cfg(target_os = "linux")]
pub fn attach_native_file_drop(window: &WebviewWindow) {
    use gtk::prelude::*;
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    let emit_win = window.clone();
    let _ = window.with_webview(move |wv| {
        let webview = wv.inner();
        let pending_paths: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
        let last_pos: Rc<Cell<(i32, i32)>> = Rc::new(Cell::new((0, 0)));
        let dropped: Rc<Cell<bool>> = Rc::new(Cell::new(false));
        let emit_drop = move |win: &WebviewWindow, paths: Vec<String>, pos: (i32, i32)| {
            if paths.is_empty() {
                return;
            }
            let _ = win.emit(
                "native-file-drop",
                serde_json::json!({
                    "paths": paths,
                    "x": pos.0,
                    "y": pos.1,
                }),
            );
        };

        {
            let pending_paths = Rc::clone(&pending_paths);
            let last_pos = Rc::clone(&last_pos);
            let dropped = Rc::clone(&dropped);
            let win = emit_win.clone();
            webview.connect_drag_data_received(move |_, _, x, y, data, _, _| {
                let mut paths: Vec<String> = data
                    .uris()
                    .iter()
                    .filter_map(|u| parse_file_uri(u.as_str()))
                    .collect();
                if paths.is_empty() {
                    if let Some(txt) = data.text() {
                        paths = txt.lines().filter_map(parse_file_uri).collect();
                    }
                }
                if paths.is_empty() {
                    return;
                }
                last_pos.set((x, y));
                if dropped.get() {
                    dropped.set(false);
                    pending_paths.borrow_mut().clear();
                    emit_drop(&win, paths, (x, y));
                } else {
                    *pending_paths.borrow_mut() = paths;
                }
            });
        }

        {
            let last_pos = Rc::clone(&last_pos);
            webview.connect_drag_motion(move |_, _, x, y, _| {
                last_pos.set((x, y));
                false
            });
        }

        {
            let pending_paths = Rc::clone(&pending_paths);
            let last_pos = Rc::clone(&last_pos);
            let dropped = Rc::clone(&dropped);
            let win = emit_win.clone();
            webview.connect_drag_drop(move |_, _, x, y, _| {
                last_pos.set((x, y));
                let paths = std::mem::take(&mut *pending_paths.borrow_mut());
                if !paths.is_empty() {
                    dropped.set(false);
                    emit_drop(&win, paths, (x, y));
                } else {
                    dropped.set(true);
                    let dropped_reset = Rc::clone(&dropped);
                    gtk::glib::timeout_add_local_once(std::time::Duration::from_millis(600), move || {
                        dropped_reset.set(false);
                    });
                }
                false
            });
        }

        {
            let pending_paths = Rc::clone(&pending_paths);
            let dropped = Rc::clone(&dropped);
            webview.connect_drag_leave(move |_, _, _| {
                let pending_clear = Rc::clone(&pending_paths);
                let dropped_clear = Rc::clone(&dropped);
                gtk::glib::idle_add_local_once(move || {
                    if !dropped_clear.get() {
                        pending_clear.borrow_mut().clear();
                    }
                });
            });
        }
    });
}

#[cfg(not(target_os = "linux"))]
pub fn attach_native_file_drop(_window: &WebviewWindow) {}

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
