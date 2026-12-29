use crate::icons;
use cavira_files_core::{
    compat::{AppHandle, State},
    config, files, indexer, ops, packages, places, quickshare,
    state::{AppState, home_dir},
    stats, updater, virtual_fs,
};
use gdk::keys::constants as key;
use gtk::prelude::*;
use serde_json::{Value, json};
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    path::Path,
    rc::Rc,
    sync::Arc,
};

#[derive(Clone)]
struct TabState {
    id: u64,
    mode: String,
    path: String,
    history: Vec<String>,
    history_idx: usize,
    search: String,
    show_search: bool,
    show_details: bool,
}

#[derive(Clone)]
struct ClipboardState {
    mode: String,
    paths: Vec<String>,
}

struct UiModel {
    tabs: Vec<TabState>,
    active_tab_id: u64,
    next_tab_id: u64,
    items: Vec<Value>,
    selected_paths: Vec<String>,
    clipboard: Option<ClipboardState>,
    places_data: Value,
    cfg: Value,
    tree_expanded: HashSet<String>,
    tree_cache: HashMap<String, Vec<(String, String)>>,
    sections_open: HashMap<String, bool>,
    error_text: Option<String>,
    per_dir_cfg: HashMap<String, Value>,
    sort_key: String,
    sort_dir: i64,
    view_mode: String,
    show_hidden: bool,
    editing_path: bool,
    git_summary: String,
}

impl UiModel {
    fn new(home: String, cfg: Value) -> Self {
        let files_cfg = cfg.get("files").cloned().unwrap_or(Value::Null);
        let view_mode = files_cfg.get("viewMode").and_then(|v| v.as_str()).unwrap_or("grid").to_string();
        let sort_key = files_cfg.get("sortKey").and_then(|v| v.as_str()).unwrap_or("name").to_string();
        let sort_dir = files_cfg.get("sortDir").and_then(|v| v.as_i64()).unwrap_or(1);
        let show_hidden = files_cfg.get("showHidden").and_then(|v| v.as_bool()).unwrap_or(true);
        let mut sections_open = HashMap::new();
        sections_open.insert("places".to_string(), true);
        sections_open.insert("drives".to_string(), true);
        sections_open.insert("devices".to_string(), true);
        sections_open.insert("misc".to_string(), false);
        let first = TabState {
            id: 1,
            mode: "files".to_string(),
            path: home.clone(),
            history: vec![home],
            history_idx: 0,
            search: String::new(),
            show_search: false,
            show_details: false,
        };
        Self {
            tabs: vec![first],
            active_tab_id: 1,
            next_tab_id: 2,
            items: Vec::new(),
            selected_paths: Vec::new(),
            clipboard: None,
            places_data: Value::Null,
            cfg,
            tree_expanded: HashSet::new(),
            tree_cache: HashMap::new(),
            sections_open,
            error_text: None,
            per_dir_cfg: HashMap::new(),
            sort_key,
            sort_dir,
            view_mode,
            show_hidden,
            editing_path: false,
            git_summary: String::new(),
        }
    }

    fn active_tab(&self) -> &TabState {
        self.tabs
            .iter()
            .find(|t| t.id == self.active_tab_id)
            .unwrap_or(&self.tabs[0])
    }

    fn active_tab_mut(&mut self) -> &mut TabState {
        let id = self.active_tab_id;
        if let Some(pos) = self.tabs.iter().position(|t| t.id == id) {
            &mut self.tabs[pos]
        } else {
            &mut self.tabs[0]
        }
    }

    fn sidebar_style(&self) -> &str {
        self.cfg
            .get("appearance")
            .and_then(|a| a.get("sidebarStyle"))
            .and_then(|v| v.as_str())
            .unwrap_or("classic")
    }

    fn per_dir_enabled(&self) -> bool {
        self.cfg
            .get("files")
            .and_then(|f| f.get("perDirConfig"))
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
    }

    fn size_unit(&self) -> &str {
        self.cfg
            .get("general")
            .and_then(|g| g.get("sizeUnit"))
            .and_then(|v| v.as_str())
            .unwrap_or("iec")
    }

    fn apply_dir_prefs(&mut self, dir: &str) {
        if !self.per_dir_enabled() {
            return;
        }
        let base = self.cfg.get("files").cloned().unwrap_or(Value::Null);
        let entry = self.per_dir_cfg.get(dir).unwrap_or(&base);
        if let Some(v) = entry.get("viewMode").and_then(|x| x.as_str()) {
            self.view_mode = v.to_string();
        }
        if let Some(v) = entry.get("sortKey").and_then(|x| x.as_str()) {
            self.sort_key = v.to_string();
        }
        if let Some(v) = entry.get("sortDir").and_then(|x| x.as_i64()) {
            self.sort_dir = v;
        }
        if let Some(v) = entry.get("showHidden").and_then(|x| x.as_bool()) {
            self.show_hidden = v;
        }
    }

    fn save_current_pref(&mut self, app_state: &AppState, _rt: &Arc<tokio::runtime::Runtime>, key: &str, val: Value) {
        if self.per_dir_enabled() {
            let dir = self.active_tab().path.clone();
            let entry = self.per_dir_cfg.entry(dir).or_insert_with(|| json!({}));
            if let Some(obj) = entry.as_object_mut() {
                obj.insert(key.to_string(), val);
            }
            return;
        }
        if let Some(f) = self.cfg.get_mut("files").and_then(|v| v.as_object_mut()) {
            f.insert(key.to_string(), val.clone());
        }
        let body = json!({ "key": "files", "value": { key: val } });
        let _ = config::config_post(State::new(app_state), body);
    }
}

#[derive(Clone)]
struct Widgets {
    window: gtk::ApplicationWindow,
    tab_bar: gtk::Box,
    sidebar_box: gtk::Box,
    main_area: gtk::Box,
    error_box: gtk::Box,
    error_label: gtk::Label,
    status_left: gtk::Label,
    status_right: gtk::Label,
    app: AppHandle,
    state: AppState,
    rt: Arc<tokio::runtime::Runtime>,
    model: Rc<RefCell<UiModel>>,
}

fn clear_box(container: &gtk::Box) {
    for child in container.children() {
        container.remove(&child);
    }
}

fn format_bytes(bytes: u64, unit: &str) -> String {
    let (base, labels, mult): (f64, &[&str], f64) = match unit {
        "si" => (1000.0, &["B", "KB", "MB", "GB", "TB"], 1.0),
        "bit-iec" => (1024.0, &["b", "Kib", "Mib", "Gib", "Tib"], 8.0),
        "bit-si" => (1000.0, &["b", "Kb", "Mb", "Gb", "Tb"], 8.0),
        _ => (1024.0, &["B", "KiB", "MiB", "GiB", "TiB"], 1.0),
    };
    let mut v = bytes as f64 * mult;
    let mut i = 0;
    while v >= base && i < labels.len() - 1 {
        v /= base;
        i += 1;
    }
    if i == 0 {
        format!("{:.0} {}", v, labels[i])
    } else if v >= 10.0 {
        format!("{:.1} {}", v, labels[i])
    } else {
        format!("{:.2} {}", v, labels[i])
    }
}

fn tab_label(tab: &TabState) -> String {
    match tab.mode.as_str() {
        "drives" => "Devices".to_string(),
        "analytics" => "Analytics".to_string(),
        "quickshare" => "Quick Share".to_string(),
        "settings" => "Settings".to_string(),
        _ => {
            if tab.path == "/" {
                "/".to_string()
            } else {
                Path::new(&tab.path)
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or(&tab.path)
                    .to_string()
            }
        }
    }
}

fn is_executable_item(item: &Value) -> bool {
    if item.get("isDirectory").and_then(|v| v.as_bool()).unwrap_or(false) {
        return false;
    }
    let name = item.get("name").and_then(|v| v.as_str()).unwrap_or("").to_ascii_lowercase();
    for ext in [".appimage", ".exe", ".sh", ".bash", ".run", ".bin", ".elf"] {
        if name.ends_with(ext) {
            return true;
        }
    }
    let perm = item.get("permissions").and_then(|v| v.as_str()).unwrap_or("");
    perm.len() >= 4 && perm.as_bytes()[3] == b'x'
}

fn is_archive_item(item: &Value) -> bool {
    if item.get("isDirectory").and_then(|v| v.as_bool()).unwrap_or(false) {
        return false;
    }
    let name = item.get("name").and_then(|v| v.as_str()).unwrap_or("").to_ascii_lowercase();
    [".zip", ".tar", ".tar.gz", ".tgz", ".tar.xz", ".txz", ".tar.bz2", ".tbz2", ".7z", ".rar", ".iso", ".apk", ".jar", ".vhd", ".vhdx", ".qcow2", ".vmdk", ".vdi"]
        .iter()
        .any(|ext| name.ends_with(ext))
}

fn item_path(item: &Value, dir: &str) -> String {
    if let Some(p) = item.get("path").and_then(|v| v.as_str()) {
        if !p.is_empty() {
            return p.to_string();
        }
    }
    let name = item.get("name").and_then(|v| v.as_str()).unwrap_or("");
    if dir == "/" {
        format!("/{name}")
    } else {
        format!("{}/{name}", dir.trim_end_matches('/'))
    }
}

fn filtered_sorted_items(m: &UiModel) -> Vec<Value> {
    let q = m.active_tab().search.trim().to_ascii_lowercase();
    let mut out: Vec<Value> = m
        .items
        .iter()
        .filter(|it| {
            let name = it.get("name").and_then(|v| v.as_str()).unwrap_or("");
            let hidden = it.get("isHidden").and_then(|v| v.as_bool()).unwrap_or(false) || name.starts_with('.');
            if !m.show_hidden && hidden {
                return false;
            }
            if !q.is_empty() && !name.to_ascii_lowercase().contains(&q) {
                return false;
            }
            true
        })
        .cloned()
        .collect();
    let key = m.sort_key.as_str();
    let dir = m.sort_dir;
    out.sort_by(|a, b| {
        let ad = a.get("isDirectory").and_then(|v| v.as_bool()).unwrap_or(false);
        let bd = b.get("isDirectory").and_then(|v| v.as_bool()).unwrap_or(false);
        if ad != bd {
            return if ad { std::cmp::Ordering::Less } else { std::cmp::Ordering::Greater };
        }
        let ord = match key {
            "size" => a.get("size").and_then(|v| v.as_u64()).unwrap_or(0).cmp(&b.get("size").and_then(|v| v.as_u64()).unwrap_or(0)),
            "modified" => a.get("mtime").and_then(|v| v.as_str()).unwrap_or("").cmp(b.get("mtime").and_then(|v| v.as_str()).unwrap_or("")),
            "type" => a.get("mime").and_then(|v| v.as_str()).unwrap_or("").cmp(b.get("mime").and_then(|v| v.as_str()).unwrap_or("")),
            _ => a.get("name").and_then(|v| v.as_str()).unwrap_or("").to_ascii_lowercase().cmp(&b.get("name").and_then(|v| v.as_str()).unwrap_or("").to_ascii_lowercase()),
        };
        if dir < 0 { ord.reverse() } else { ord }
    });
    out
}

fn show_error(w: &Widgets, msg: String) {
    w.model.borrow_mut().error_text = Some(msg.clone());
    w.error_label.set_text(&msg);
    w.error_box.show();
}

fn clear_error(w: &Widgets) {
    w.model.borrow_mut().error_text = None;
    w.error_box.hide();
}

fn set_status(w: &Widgets) {
    let m = w.model.borrow();
    let tab = m.active_tab();
    if tab.mode != "files" {
        w.status_left.set_text(&tab_label(tab));
        w.status_right.set_text("Native GTK");
        return;
    }
    let visible = filtered_sorted_items(&m);
    let sel = m.selected_paths.len();
    let left = if sel > 0 {
        format!("{} items · {} selected", visible.len(), sel)
    } else {
        format!("{} items", visible.len())
    };
    w.status_left.set_text(&left);
    if !m.git_summary.is_empty() {
        w.status_right.set_text(&m.git_summary);
    } else {
        w.status_right.set_text(&tab.path);
    }
}

fn load_places(w: &Widgets) {
    if let Ok(val) = w.rt.block_on(places::places_get()) {
        w.model.borrow_mut().places_data = val;
    }
}

fn navigate(w: &Widgets, target_dir: String, record_history: bool) {
    clear_error(w);
    let clean = if target_dir.trim().is_empty() {
        "/".to_string()
    } else {
        target_dir.trim().to_string()
    };
    {
        let mut m = w.model.borrow_mut();
        m.editing_path = false;
        m.selected_paths.clear();
        m.apply_dir_prefs(&clean);
        let tab = m.active_tab_mut();
        tab.mode = "files".to_string();
        tab.path = clean.clone();
        if record_history {
            if tab.history.get(tab.history_idx).map(|s| s != &clean).unwrap_or(true) {
                tab.history.truncate(tab.history_idx + 1);
                tab.history.push(clean.clone());
                tab.history_idx = tab.history.len() - 1;
            }
        }
    }
    reload_directory(w);
}

fn has_git_ancestor(dir: &str) -> bool {
    if dir.is_empty() || dir.contains("!/") || dir.starts_with("/adb/") || dir.starts_with("/mtp/") || dir.starts_with("/docker/") {
        return false;
    }
    let mut cur = Some(Path::new(dir));
    while let Some(p) = cur {
        if p.join(".git").exists() {
            return true;
        }
        cur = p.parent();
    }
    false
}

fn icon_button_rot(icon_name: &str, size: i32, color: &str, deg: i32, css_class: &str, tooltip: &str) -> gtk::Button {
    let btn = gtk::Button::new();
    btn.set_relief(gtk::ReliefStyle::None);
    btn.set_image(Some(&icons::ui_image_rot(icon_name, size, color, deg)));
    btn.set_always_show_image(true);
    btn.style_context().add_class(css_class);
    if !tooltip.is_empty() {
        btn.set_tooltip_text(Some(tooltip));
    }
    btn
}

fn icon_button(icon_name: &str, size: i32, color: &str, css_class: &str, tooltip: &str) -> gtk::Button {
    icon_button_rot(icon_name, size, color, 0, css_class, tooltip)
}

fn capitalize_label(raw: &str) -> String {
    let mut chars = raw.chars();
    match chars.next() {
        Some(c) => format!("{}{}", c.to_uppercase(), chars.as_str()),
        None => String::new(),
    }
}

fn extract_file_array(val: Value) -> Vec<Value> {
    match val {
        Value::Array(arr) => arr,
        Value::Object(mut obj) => obj
            .remove("files")
            .and_then(|v| v.as_array().cloned())
            .unwrap_or_default(),
        _ => Vec::new(),
    }
}

fn ordered_places(places_data: &Value, cfg: &Value) -> Vec<(String, String, String, String, bool)> {
    let mut items: Vec<(String, String, String, String, bool)> = Vec::new();
    if let Some(obj) = places_data.get("places").and_then(|v| v.as_object()) {
        for (key, val) in obj {
            let p = val.get("path").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let ic = val.get("icon").and_then(|v| v.as_str()).unwrap_or("folder").to_string();
            if !p.is_empty() {
                items.push((key.clone(), capitalize_label(key), p, ic, false));
            }
        }
    }
    if let Some(custom) = cfg.get("places").and_then(|p| p.get("custom")).and_then(|v| v.as_array()) {
        for c in custom {
            let k = c.get("key").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let nm = c.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let p = c.get("path").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let ic = c.get("icon").and_then(|v| v.as_str()).unwrap_or("folder").to_string();
            if !k.is_empty() && !p.is_empty() {
                items.push((k, nm, p, ic, true));
            }
        }
    }
    let order: HashMap<String, usize> = cfg
        .get("places")
        .and_then(|p| p.get("order"))
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(String::from))
                .enumerate()
                .map(|(i, k)| (k, i))
                .collect()
        })
        .unwrap_or_default();
    items.sort_by_key(|it| *order.get(&it.0).unwrap_or(&usize::MAX));
    items
}

fn reload_directory(w: &Widgets) {
    let dir = w.model.borrow().active_tab().path.clone();
    let res = w.rt.block_on(files::files_list(
        State::new(&w.state),
        dir.clone(),
    ));
    match res {
        Ok(val) => {
            let list = extract_file_array(val);
            let mut m = w.model.borrow_mut();
            m.items = list;
            m.git_summary = String::new();
        }
        Err(err) => {
            w.model.borrow_mut().items.clear();
            show_error(w, err);
        }
    }
    if has_git_ancestor(&dir) {
        if let Ok(git) = w.rt.block_on(files::files_git(dir, None, None)) {
            if let Some(branch) = git.get("branch").and_then(|v| v.as_str()) {
                let dirty = git.get("dirty").and_then(|d| d.get("total")).and_then(|v| v.as_u64()).unwrap_or(0);
                w.model.borrow_mut().git_summary = if dirty > 0 {
                    format!("git: {branch} *{dirty}")
                } else {
                    format!("git: {branch}")
                };
            }
        }
    }
    render_all(w);
}

fn open_mode(w: &Widgets, mode: &str) {
    clear_error(w);
    {
        let mut m = w.model.borrow_mut();
        m.active_tab_mut().mode = mode.to_string();
    }
    render_all(w);
}

fn open_entry(w: &Widgets, item: &Value) {
    let dir = w.model.borrow().active_tab().path.clone();
    let full = item_path(item, &dir);
    let is_dir = item.get("isDirectory").and_then(|v| v.as_bool()).unwrap_or(false);
    if is_dir {
        navigate(w, full, true);
    } else if is_archive_item(item) && !dir.contains("!/") {
        navigate(w, format!("{full}!"), true);
    } else if let Err(e) = ops::open_item(State::new(&w.state), full, None) {
        show_error(w, e);
    }
}

fn run_fs_action(w: &Widgets, body: Value, reload: bool) {
    let app = w.app.clone();
    let st = w.state.clone();
    let res = w.rt.block_on(ops::fs_action(app, State::new(&st), body));
    match res {
        Ok(_) => {
            if reload {
                reload_directory(w);
            }
        }
        Err(err) => show_error(w, err),
    }
}

fn prompt_text(parent: &gtk::ApplicationWindow, title: &str, initial: &str) -> Option<String> {
    let dialog = gtk::Dialog::with_buttons(
        Some(title),
        Some(parent),
        gtk::DialogFlags::MODAL,
        &[("Cancel", gtk::ResponseType::Cancel), ("OK", gtk::ResponseType::Accept)],
    );
    let area = dialog.content_area();
    area.set_spacing(8);
    area.set_margin_top(12);
    area.set_margin_bottom(12);
    area.set_margin_start(14);
    area.set_margin_end(14);
    let entry = gtk::Entry::new();
    entry.set_text(initial);
    entry.set_activates_default(true);
    area.pack_start(&entry, false, false, 0);
    dialog.set_default_response(gtk::ResponseType::Accept);
    dialog.show_all();
    let resp = dialog.run();
    let text = entry.text().to_string();
    unsafe { dialog.destroy() };
    if resp == gtk::ResponseType::Accept && !text.trim().is_empty() {
        Some(text.trim().to_string())
    } else {
        None
    }
}

fn open_context_menu(w: &Widgets, item: Option<Value>, ev_btn: Option<&gdk::EventButton>) {
    let menu = gtk::Menu::new();
    let dir = w.model.borrow().active_tab().path.clone();

    if let Some(it) = item {
        let full = item_path(&it, &dir);
        let is_dir = it.get("isDirectory").and_then(|v| v.as_bool()).unwrap_or(false);

        if is_executable_item(&it) {
            let mi = gtk::MenuItem::with_label("Execute");
            let full_c = full.clone();
            let w_c = w.clone();
            mi.connect_activate(move |_| {
                if let Err(e) = ops::run_executable(full_c.clone()) {
                    show_error(&w_c, e);
                }
            });
            menu.append(&mi);
        }

        let open_mi = gtk::MenuItem::with_label(if is_dir { "Open" } else { "Open" });
        let it_c = it.clone();
        let w_c = w.clone();
        open_mi.connect_activate(move |_| open_entry(&w_c, &it_c));
        menu.append(&open_mi);

        let term_mi = gtk::MenuItem::with_label("Open in Terminal");
        let term_path = if is_dir { full.clone() } else { dir.clone() };
        let w_c = w.clone();
        term_mi.connect_activate(move |_| {
            if let Err(e) = ops::open_terminal(State::new(&w_c.state), term_path.clone(), None) {
                show_error(&w_c, e);
            }
        });
        menu.append(&term_mi);

        menu.append(&gtk::SeparatorMenuItem::new());

        let copy_mi = gtk::MenuItem::with_label("Copy");
        let full_c = full.clone();
        let w_c = w.clone();
        copy_mi.connect_activate(move |_| {
            w_c.model.borrow_mut().clipboard = Some(ClipboardState { mode: "copy".to_string(), paths: vec![full_c.clone()] });
        });
        menu.append(&copy_mi);

        let cut_mi = gtk::MenuItem::with_label("Cut");
        let full_c = full.clone();
        let w_c = w.clone();
        cut_mi.connect_activate(move |_| {
            w_c.model.borrow_mut().clipboard = Some(ClipboardState { mode: "cut".to_string(), paths: vec![full_c.clone()] });
        });
        menu.append(&cut_mi);

        let dup_mi = gtk::MenuItem::with_label("Duplicate");
        let full_c = full.clone();
        let w_c = w.clone();
        dup_mi.connect_activate(move |_| {
            run_fs_action(&w_c, json!({ "action": "duplicate", "paths": [full_c] }), true);
        });
        menu.append(&dup_mi);

        let ren_mi = gtk::MenuItem::with_label("Rename");
        let cur_name = it.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let full_c = full.clone();
        let w_c = w.clone();
        ren_mi.connect_activate(move |_| {
            if let Some(new_name) = prompt_text(&w_c.window, "Rename", &cur_name) {
                run_fs_action(&w_c, json!({ "action": "rename", "paths": [full_c], "name": new_name }), true);
            }
        });
        menu.append(&ren_mi);

        if is_archive_item(&it) {
            let ex_mi = gtk::MenuItem::with_label("Extract here");
            let full_c = full.clone();
            let w_c = w.clone();
            ex_mi.connect_activate(move |_| {
                run_fs_action(&w_c, json!({ "action": "extract", "paths": [full_c] }), true);
            });
            menu.append(&ex_mi);
        } else {
            let zip_mi = gtk::MenuItem::with_label("Compress to ZIP");
            let full_c = full.clone();
            let w_c = w.clone();
            zip_mi.connect_activate(move |_| {
                run_fs_action(&w_c, json!({ "action": "compress", "paths": [full_c] }), true);
            });
            menu.append(&zip_mi);
        }

        menu.append(&gtk::SeparatorMenuItem::new());

        let trash_mi = gtk::MenuItem::with_label("Move to Trash");
        let full_c = full.clone();
        let w_c = w.clone();
        trash_mi.connect_activate(move |_| {
            run_fs_action(&w_c, json!({ "action": "trash", "paths": [full_c] }), true);
        });
        menu.append(&trash_mi);

        let del_mi = gtk::MenuItem::with_label("Delete permanently");
        let full_c = full.clone();
        let w_c = w.clone();
        del_mi.connect_activate(move |_| {
            run_fs_action(&w_c, json!({ "action": "delete-permanent", "paths": [full_c] }), true);
        });
        menu.append(&del_mi);

        let det_mi = gtk::MenuItem::with_label("Details");
        let w_c = w.clone();
        det_mi.connect_activate(move |_| {
            w_c.model.borrow_mut().active_tab_mut().show_details = true;
            render_main(&w_c);
        });
        menu.append(&det_mi);
    } else {
        let nf_mi = gtk::MenuItem::with_label("New folder");
        let dir_c = dir.clone();
        let w_c = w.clone();
        nf_mi.connect_activate(move |_| {
            if let Some(name) = prompt_text(&w_c.window, "New folder", "New Folder") {
                run_fs_action(&w_c, json!({ "action": "new-folder", "paths": [dir_c], "name": name }), true);
            }
        });
        menu.append(&nf_mi);

        let file_mi = gtk::MenuItem::with_label("New file");
        let dir_c = dir.clone();
        let w_c = w.clone();
        file_mi.connect_activate(move |_| {
            if let Some(name) = prompt_text(&w_c.window, "New file", "untitled.txt") {
                run_fs_action(&w_c, json!({ "action": "new-file", "paths": [dir_c], "name": name }), true);
            }
        });
        menu.append(&file_mi);

        if let Some(clip) = w.model.borrow().clipboard.clone() {
            let paste_mi = gtk::MenuItem::with_label("Paste here");
            let dir_c = dir.clone();
            let w_c = w.clone();
            paste_mi.connect_activate(move |_| {
                let action = if clip.mode == "cut" { "move" } else { "copy" };
                run_fs_action(&w_c, json!({ "action": action, "paths": clip.paths, "destPath": dir_c }), true);
                if clip.mode == "cut" {
                    w_c.model.borrow_mut().clipboard = None;
                }
            });
            menu.append(&paste_mi);
        }

        let term_mi = gtk::MenuItem::with_label("Open in Terminal");
        let w_c = w.clone();
        term_mi.connect_activate(move |_| {
            if let Err(e) = ops::open_terminal(State::new(&w_c.state), dir.clone(), None) {
                show_error(&w_c, e);
            }
        });
        menu.append(&term_mi);

        let ref_mi = gtk::MenuItem::with_label("Refresh");
        let w_c = w.clone();
        ref_mi.connect_activate(move |_| reload_directory(&w_c));
        menu.append(&ref_mi);
    }

    menu.show_all();
    if let Some(ev) = ev_btn {
        menu.popup_at_pointer(Some(ev));
    } else {
        menu.popup_at_pointer(None);
    }
}

fn show_operations_dialog(w: &Widgets) {
    let dialog = gtk::Dialog::with_buttons(
        Some("File operations"),
        Some(&w.window),
        gtk::DialogFlags::MODAL,
        &[("Clear finished", gtk::ResponseType::Other(1)), ("Close", gtk::ResponseType::Close)],
    );
    dialog.set_default_size(460, 320);
    let area = dialog.content_area();
    area.set_spacing(6);
    area.set_margin_top(10);
    area.set_margin_bottom(10);
    area.set_margin_start(12);
    area.set_margin_end(12);

    let scroll = gtk::ScrolledWindow::new(gtk::Adjustment::NONE, gtk::Adjustment::NONE);
    let list_box = gtk::Box::new(gtk::Orientation::Vertical, 6);
    let ops_val = ops::fs_operations_get(State::new(&w.state)).unwrap_or(Value::Null);
    let items = ops_val.get("operations").and_then(|v| v.as_array()).cloned().unwrap_or_default();
    if items.is_empty() {
        let lbl = gtk::Label::new(Some("No active or recent operations."));
        lbl.style_context().add_class("dim-label");
        list_box.pack_start(&lbl, false, false, 16);
    } else {
        for op in items {
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
            row.style_context().add_class("card-row");
            let title = op.get("title").and_then(|v| v.as_str()).unwrap_or("Operation");
            let status = op.get("status").and_then(|v| v.as_str()).unwrap_or("");
            let lbl = gtk::Label::new(Some(&format!("{title}  ·  {status}")));
            lbl.set_xalign(0.0);
            lbl.set_ellipsize(pango::EllipsizeMode::End);
            row.pack_start(&lbl, true, true, 0);
            list_box.pack_start(&row, false, false, 0);
        }
    }
    scroll.add(&list_box);
    area.pack_start(&scroll, true, true, 0);
    dialog.show_all();
    let resp = dialog.run();
    unsafe { dialog.destroy() };
    if resp == gtk::ResponseType::Other(1) {
        let _ = ops::fs_operations_post(State::new(&w.state), json!({ "clearFinished": true }));
    }
}

fn render_tabs(w: &Widgets) {
    clear_box(&w.tab_bar);
    let (tabs, active_id) = {
        let m = w.model.borrow();
        (m.tabs.clone(), m.active_tab_id)
    };
    let tab_count = tabs.len();
    for tab in tabs {
        let box_t = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        let active = tab.id == active_id;
        box_t.style_context().add_class(if active { "tab-pill-active" } else { "tab-pill" });
        let btn = gtk::Button::new();
        btn.set_relief(gtk::ReliefStyle::None);
        let inner = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        let ic = match tab.mode.as_str() {
            "drives" => icons::ui_image("sdcard", 14, if active { "#f4f4f5" } else { "#a1a1aa" }),
            "analytics" => icons::ui_image("chart", 14, if active { "#f4f4f5" } else { "#a1a1aa" }),
            "quickshare" => icons::ui_image("send", 14, if active { "#f4f4f5" } else { "#a1a1aa" }),
            "settings" => icons::ui_image("cog", 14, if active { "#f4f4f5" } else { "#a1a1aa" }),
            _ => {
                let nm = tab_label(&tab);
                icons::material_image(&nm, true, 16, "folder", "#d4d4d8")
            }
        };
        let lbl = gtk::Label::new(Some(&tab_label(&tab)));
        inner.pack_start(&ic, false, false, 0);
        inner.pack_start(&lbl, false, false, 0);
        btn.add(&inner);
        let id = tab.id;
        let w_c = w.clone();
        btn.connect_clicked(move |_| {
            {
                let mut m = w_c.model.borrow_mut();
                m.active_tab_id = id;
            }
            if w_c.model.borrow().active_tab().mode == "files" {
                reload_directory(&w_c);
            } else {
                render_all(&w_c);
            }
        });
        box_t.pack_start(&btn, false, false, 0);
        if tab_count > 1 && active {
            let close = icon_button("x", 12, "#a1a1aa", "icon-btn", "Close tab");
            let w_c = w.clone();
            close.connect_clicked(move |_| {
                let mut switch_files = false;
                {
                    let mut m = w_c.model.borrow_mut();
                    if m.tabs.len() > 1 {
                        m.tabs.retain(|t| t.id != id);
                        if m.active_tab_id == id {
                            m.active_tab_id = m.tabs[0].id;
                            switch_files = m.active_tab().mode == "files";
                        }
                    }
                }
                if switch_files {
                    reload_directory(&w_c);
                } else {
                    render_all(&w_c);
                }
            });
            box_t.pack_start(&close, false, false, 0);
        }
        w.tab_bar.pack_start(&box_t, false, false, 0);
    }

    let add_btn = icon_button("plus", 14, "#a1a1aa", "icon-btn", "New tab (Ctrl+T)");
    let w_c = w.clone();
    add_btn.connect_clicked(move |_| {
        let home = home_dir().to_string_lossy().into_owned();
        {
            let mut m = w_c.model.borrow_mut();
            let id = m.next_tab_id;
            m.next_tab_id += 1;
            m.tabs.push(TabState {
                id,
                mode: "files".to_string(),
                path: home.clone(),
                history: vec![home],
                history_idx: 0,
                search: String::new(),
                show_search: false,
                show_details: false,
            });
            m.active_tab_id = id;
        }
        reload_directory(&w_c);
    });
    w.tab_bar.pack_start(&add_btn, false, false, 0);

    let spacer = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    w.tab_bar.pack_start(&spacer, true, true, 0);

    let ops_btn = icon_button("download", 14, "#d4d4d8", "icon-btn-round", "File operations");
    let w_c = w.clone();
    ops_btn.connect_clicked(move |_| show_operations_dialog(&w_c));
    w.tab_bar.pack_start(&ops_btn, false, false, 0);

    w.tab_bar.show_all();
}

fn load_tree_dirs(w: &Widgets, dir: &str) {
    if let Ok(val) = w.rt.block_on(files::files_list(State::new(&w.state), dir.to_string())) {
        let arr = extract_file_array(val);
        let mut dirs: Vec<(String, String)> = arr
            .iter()
            .filter(|it| it.get("isDirectory").and_then(|v| v.as_bool()).unwrap_or(false))
            .map(|it| {
                let nm = it.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string();
                let p = item_path(it, dir);
                (nm, p)
            })
            .collect();
        dirs.sort_by(|a, b| a.0.to_ascii_lowercase().cmp(&b.0.to_ascii_lowercase()));
        w.model.borrow_mut().tree_cache.insert(dir.to_string(), dirs);
    } else {
        w.model.borrow_mut().tree_cache.insert(dir.to_string(), Vec::new());
    }
}

fn append_tree_children(w: &Widgets, parent_box: &gtk::Box, dir: &str, depth: i32) {
    if depth > 5 {
        return;
    }
    let children = w.model.borrow().tree_cache.get(dir).cloned().unwrap_or_default();
    let cur_path = w.model.borrow().active_tab().path.clone();
    let cur_mode = w.model.borrow().active_tab().mode.clone();
    for (name, path) in children {
        let is_open = w.model.borrow().tree_expanded.contains(&path);
        let active = cur_mode == "files" && cur_path == path;
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 2);
        row.set_margin_start(depth * 14);
        row.style_context().add_class(if active { "tree-item-active" } else { "tree-item" });

        let chev = gtk::Button::with_label(if is_open { "▾" } else { "▸" });
        chev.set_relief(gtk::ReliefStyle::None);
        let path_c = path.clone();
        let w_c = w.clone();
        chev.connect_clicked(move |_| {
            let need_load = {
                let mut m = w_c.model.borrow_mut();
                if m.tree_expanded.contains(&path_c) {
                    m.tree_expanded.remove(&path_c);
                    false
                } else {
                    m.tree_expanded.insert(path_c.clone());
                    !m.tree_cache.contains_key(&path_c)
                }
            };
            if need_load {
                load_tree_dirs(&w_c, &path_c);
            }
            render_sidebar(&w_c);
        });
        row.pack_start(&chev, false, false, 0);

        let btn = gtk::Button::new();
        btn.set_relief(gtk::ReliefStyle::None);
        let inner = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let ic = icons::material_image(&name, true, 16, "folder", "#a1a1aa");
        let lbl = gtk::Label::new(Some(&name));
        lbl.set_xalign(0.0);
        lbl.set_ellipsize(pango::EllipsizeMode::End);
        inner.pack_start(&ic, false, false, 0);
        inner.pack_start(&lbl, true, true, 0);
        btn.add(&inner);
        let path_c = path.clone();
        let w_c = w.clone();
        btn.connect_clicked(move |_| navigate(&w_c, path_c.clone(), true));
        row.pack_start(&btn, true, true, 0);
        parent_box.pack_start(&row, false, false, 0);

        if is_open {
            append_tree_children(w, parent_box, &path, depth + 1);
        }
    }
}

fn render_sidebar(w: &Widgets) {
    clear_box(&w.sidebar_box);
    let m = w.model.borrow();
    let is_tree = m.sidebar_style() == "tree";
    let home = m
        .places_data
        .get("user")
        .and_then(|u| u.get("home"))
        .and_then(|v| v.as_str())
        .map(String::from)
        .unwrap_or_else(|| home_dir().to_string_lossy().into_owned());
    let cur_mode = m.active_tab().mode.clone();
    let cur_path = m.active_tab().path.clone();
    let places_list = ordered_places(&m.places_data, &m.cfg);
    let drives = m.places_data.get("drives").and_then(|v| v.as_array()).cloned().unwrap_or_default();
    let adb = m.places_data.get("adb").and_then(|v| v.as_array()).cloned().unwrap_or_default();
    let mtp = m.places_data.get("mtp").and_then(|v| v.as_array()).cloned().unwrap_or_default();
    let open_places = *m.sections_open.get("places").unwrap_or(&true);
    let open_drives = *m.sections_open.get("drives").unwrap_or(&true);
    let open_misc = *m.sections_open.get("misc").unwrap_or(&true);
    drop(m);

    let panel = gtk::Box::new(gtk::Orientation::Vertical, 4);
    if is_tree {
        panel.style_context().add_class("tree-shell");
    }
    panel.set_margin_start(8);
    panel.set_margin_bottom(8);

    let home_btn = gtk::Button::new();
    home_btn.set_relief(gtk::ReliefStyle::None);
    let home_active = cur_mode == "files" && cur_path == home;
    home_btn.style_context().add_class(if is_tree {
        if home_active { "tree-item-active" } else { "tree-item" }
    } else if home_active {
        "sidebar-home-active"
    } else {
        "sidebar-home"
    });
    let home_in = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    home_in.pack_start(&icons::material_image("home", true, 20, "home", "#e4e4e7"), false, false, 0);
    let home_lbl = gtk::Label::new(Some("Home"));
    home_lbl.set_xalign(0.0);
    home_in.pack_start(&home_lbl, true, true, 0);
    home_btn.add(&home_in);
    let home_c = home.clone();
    let w_c = w.clone();
    home_btn.connect_clicked(move |_| navigate(&w_c, home_c.clone(), true));
    panel.pack_start(&home_btn, false, false, 0);

    if is_tree {
        let sec = gtk::Button::with_label(if open_places { "▾  Places" } else { "▸  Places" });
        sec.set_relief(gtk::ReliefStyle::None);
        sec.style_context().add_class("sidebar-section-label");
        if let Some(lbl) = sec.child().and_then(|c| c.downcast::<gtk::Label>().ok()) {
            lbl.set_xalign(0.0);
        }
        let w_c = w.clone();
        sec.connect_clicked(move |_| {
            let mut m = w_c.model.borrow_mut();
            let cur = *m.sections_open.get("places").unwrap_or(&true);
            m.sections_open.insert("places".to_string(), !cur);
            drop(m);
            render_sidebar(&w_c);
        });
        panel.pack_start(&sec, false, false, 0);
    } else {
        let lbl = gtk::Label::new(Some("Places"));
        lbl.set_xalign(0.0);
        lbl.style_context().add_class("sidebar-section-label");
        panel.pack_start(&lbl, false, false, 0);
    }

    if !is_tree || open_places {
        let grp = gtk::Box::new(gtk::Orientation::Vertical, 3);
        let len = places_list.len();
        for (idx, (_key, name, p, ic_name, _custom)) in places_list.into_iter().enumerate() {
            let active = cur_mode == "files" && (cur_path == p || (p != "/" && cur_path.starts_with(&format!("{p}/"))));
            let btn = gtk::Button::new();
            btn.set_relief(gtk::ReliefStyle::None);
            let sc = btn.style_context();
            if is_tree {
                sc.add_class(if active { "tree-item-active" } else { "tree-item" });
                btn.set_margin_start(10);
            } else if active {
                sc.add_class("group-item-active");
            } else {
                sc.add_class("group-item");
                if idx == 0 {
                    sc.add_class("group-item-first");
                }
                if idx + 1 == len {
                    sc.add_class("group-item-last");
                }
            }
            let row_in = gtk::Box::new(gtk::Orientation::Horizontal, 12);
            let img = icons::material_image(&ic_name, true, 18, &ic_name, "#d4d4d8");
            let lbl = gtk::Label::new(Some(&name));
            lbl.set_xalign(0.0);
            lbl.set_ellipsize(pango::EllipsizeMode::End);
            row_in.pack_start(&img, false, false, 0);
            row_in.pack_start(&lbl, true, true, 0);
            btn.add(&row_in);
            let w_c = w.clone();
            btn.connect_clicked(move |_| navigate(&w_c, p.clone(), true));
            grp.pack_start(&btn, false, false, 0);
        }
        panel.pack_start(&grp, false, false, 0);
    }

    let dev_hdr = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    dev_hdr.set_margin_top(6);
    if is_tree {
        let sec = gtk::Button::with_label(if open_drives { "▾  Drives" } else { "▸  Drives" });
        sec.set_relief(gtk::ReliefStyle::None);
        sec.style_context().add_class("sidebar-section-label");
        if let Some(lbl) = sec.child().and_then(|c| c.downcast::<gtk::Label>().ok()) {
            lbl.set_xalign(0.0);
        }
        let w_c = w.clone();
        sec.connect_clicked(move |_| {
            let mut m = w_c.model.borrow_mut();
            let cur = *m.sections_open.get("drives").unwrap_or(&true);
            m.sections_open.insert("drives".to_string(), !cur);
            drop(m);
            render_sidebar(&w_c);
        });
        dev_hdr.pack_start(&sec, true, true, 0);
    } else {
        let lbl = gtk::Label::new(Some("Devices"));
        lbl.set_xalign(0.0);
        lbl.style_context().add_class("sidebar-section-label");
        dev_hdr.pack_start(&lbl, true, true, 0);
    }
    let all_btn = gtk::Button::with_label("All devices");
    all_btn.style_context().add_class("pill-btn");
    all_btn.set_valign(gtk::Align::Center);
    let w_c = w.clone();
    all_btn.connect_clicked(move |_| open_mode(&w_c, "drives"));
    dev_hdr.pack_start(&all_btn, false, false, 0);
    panel.pack_start(&dev_hdr, false, false, 0);

    if !is_tree || open_drives {
        let grp = gtk::Box::new(gtk::Orientation::Vertical, 3);
        let vis_drives: Vec<&Value> = drives
            .iter()
            .filter(|d| !d.get("hideFromUI").and_then(|v| v.as_bool()).unwrap_or(false))
            .collect();
        let total_devs = vis_drives.len() + adb.len() + mtp.len();
        let mut idx = 0usize;
        for drv in vis_drives {
            let disp = drv.get("display").and_then(|v| v.as_str()).unwrap_or("Drive").to_string();
            let mp = drv.get("path").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let mounted = drv.get("isMounted").and_then(|v| v.as_bool()).unwrap_or(false) && !mp.is_empty();
            let active = mounted && cur_mode == "files" && cur_path == mp;
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 4);
            let sc = row.style_context();
            if is_tree {
                sc.add_class(if active { "tree-item-active" } else { "tree-item" });
            } else if active {
                sc.add_class("group-item-active");
            } else {
                sc.add_class("group-item");
                if idx == 0 {
                    sc.add_class("group-item-first");
                }
                if idx + 1 == total_devs {
                    sc.add_class("group-item-last");
                }
            }
            if is_tree && mounted {
                let is_open = w.model.borrow().tree_expanded.contains(&mp);
                let chev = gtk::Button::with_label(if is_open { "▾" } else { "▸" });
                chev.set_relief(gtk::ReliefStyle::None);
                let mp_c = mp.clone();
                let w_c = w.clone();
                chev.connect_clicked(move |_| {
                    let need_load = {
                        let mut m = w_c.model.borrow_mut();
                        if m.tree_expanded.contains(&mp_c) {
                            m.tree_expanded.remove(&mp_c);
                            false
                        } else {
                            m.tree_expanded.insert(mp_c.clone());
                            !m.tree_cache.contains_key(&mp_c)
                        }
                    };
                    if need_load {
                        load_tree_dirs(&w_c, &mp_c);
                    }
                    render_sidebar(&w_c);
                });
                row.pack_start(&chev, false, false, 0);
            }
            let btn = gtk::Button::new();
            btn.set_relief(gtk::ReliefStyle::None);
            let bi = gtk::Box::new(gtk::Orientation::Horizontal, 12);
            let ic = icons::material_image(
                if drv.get("detectedOS").and_then(|v| v.as_str()) == Some("Windows") { "windows" } else { "storage" },
                true,
                18,
                "sdcard",
                if mounted { "#d4d4d8" } else { "#71717a" },
            );
            let lbl = gtk::Label::new(Some(&disp));
            lbl.set_xalign(0.0);
            lbl.set_ellipsize(pango::EllipsizeMode::End);
            bi.pack_start(&ic, false, false, 0);
            bi.pack_start(&lbl, true, true, 0);
            btn.add(&bi);
            let mp_c = mp.clone();
            let w_c = w.clone();
            btn.connect_clicked(move |_| {
                if mounted && !mp_c.is_empty() {
                    navigate(&w_c, mp_c.clone(), true);
                } else {
                    open_mode(&w_c, "drives");
                }
            });
            row.pack_start(&btn, true, true, 0);
            grp.pack_start(&row, false, false, 0);

            if is_tree && mounted && w.model.borrow().tree_expanded.contains(&mp) {
                append_tree_children(w, &grp, &mp, 1);
            }
            idx += 1;
        }

        for dev in adb.iter().chain(mtp.iter()) {
            let disp = dev.get("display").and_then(|v| v.as_str()).unwrap_or("Device").to_string();
            let p = dev.get("path").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let btn = gtk::Button::new();
            btn.set_relief(gtk::ReliefStyle::None);
            let sc = btn.style_context();
            if is_tree {
                sc.add_class("tree-item");
            } else {
                sc.add_class("group-item");
                if idx == 0 {
                    sc.add_class("group-item-first");
                }
                if idx + 1 == total_devs {
                    sc.add_class("group-item-last");
                }
            }
            let bi = gtk::Box::new(gtk::Orientation::Horizontal, 12);
            bi.pack_start(&icons::material_image("android", true, 18, "android", "#d4d4d8"), false, false, 0);
            let lbl = gtk::Label::new(Some(&disp));
            lbl.set_xalign(0.0);
            lbl.set_ellipsize(pango::EllipsizeMode::End);
            bi.pack_start(&lbl, true, true, 0);
            btn.add(&bi);
            let w_c = w.clone();
            btn.connect_clicked(move |_| {
                if !p.is_empty() {
                    navigate(&w_c, p.clone(), true);
                } else {
                    open_mode(&w_c, "drives");
                }
            });
            grp.pack_start(&btn, false, false, 0);
            idx += 1;
        }
        panel.pack_start(&grp, false, false, 0);
    }

    if is_tree {
        let sec = gtk::Button::with_label(if open_misc { "▾  More" } else { "▸  More" });
        sec.set_relief(gtk::ReliefStyle::None);
        sec.style_context().add_class("sidebar-section-label");
        if let Some(lbl) = sec.child().and_then(|c| c.downcast::<gtk::Label>().ok()) {
            lbl.set_xalign(0.0);
        }
        let w_c = w.clone();
        sec.connect_clicked(move |_| {
            let mut m = w_c.model.borrow_mut();
            let cur = *m.sections_open.get("misc").unwrap_or(&true);
            m.sections_open.insert("misc".to_string(), !cur);
            drop(m);
            render_sidebar(&w_c);
        });
        panel.pack_start(&sec, false, false, 0);
    } else {
        let lbl = gtk::Label::new(Some("Misc"));
        lbl.set_xalign(0.0);
        lbl.style_context().add_class("sidebar-section-label");
        lbl.set_margin_top(6);
        panel.pack_start(&lbl, false, false, 0);
    }

    if !is_tree || open_misc {
        let misc = [
            ("analytics", "Analytics", "chart"),
            ("quickshare", "Quick Share", "send"),
            ("settings", "Settings", "cog"),
        ];
        let grp = gtk::Box::new(gtk::Orientation::Vertical, 3);
        let len = misc.len();
        for (idx, (id, label, ic_name)) in misc.into_iter().enumerate() {
            let active = cur_mode == id;
            let btn = gtk::Button::new();
            btn.set_relief(gtk::ReliefStyle::None);
            let sc = btn.style_context();
            if is_tree {
                sc.add_class(if active { "tree-item-active" } else { "tree-item" });
                btn.set_margin_start(10);
            } else if active {
                sc.add_class("group-item-active");
            } else {
                sc.add_class("group-item");
                if idx == 0 {
                    sc.add_class("group-item-first");
                }
                if idx + 1 == len {
                    sc.add_class("group-item-last");
                }
            }
            let bi = gtk::Box::new(gtk::Orientation::Horizontal, 12);
            bi.pack_start(&icons::ui_image(ic_name, 18, if active { "#ffffff" } else { "#d4d4d8" }), false, false, 0);
            let lbl = gtk::Label::new(Some(label));
            lbl.set_xalign(0.0);
            bi.pack_start(&lbl, true, true, 0);
            btn.add(&bi);
            let id_s = id.to_string();
            let w_c = w.clone();
            btn.connect_clicked(move |_| open_mode(&w_c, &id_s));
            grp.pack_start(&btn, false, false, 0);
        }
        panel.pack_start(&grp, false, false, 0);
    }

    let scroll = gtk::ScrolledWindow::new(gtk::Adjustment::NONE, gtk::Adjustment::NONE);
    scroll.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
    scroll.add(&panel);
    w.sidebar_box.pack_start(&scroll, true, true, 0);
    w.sidebar_box.show_all();
}

fn render_files_view(w: &Widgets) {
    let tab = w.model.borrow().active_tab().clone();
    let view_mode = w.model.borrow().view_mode.clone();
    let show_hidden = w.model.borrow().show_hidden;
    let editing_path = w.model.borrow().editing_path;
    let unit = w.model.borrow().size_unit().to_string();
    let visible = filtered_sorted_items(&w.model.borrow());

    let toolbar = gtk::Box::new(gtk::Orientation::Horizontal, 4);

    let tb_left = gtk::Box::new(gtk::Orientation::Horizontal, 2);
    tb_left.style_context().add_class("tb-left");

    let back_btn = icon_button_rot("arrowTop", 16, if tab.history_idx > 0 { "#d4d4d8" } else { "#52525b" }, 270, "icon-btn", "Back");
    back_btn.set_sensitive(tab.history_idx > 0);
    let w_c = w.clone();
    back_btn.connect_clicked(move |_| {
        let target = {
            let mut m = w_c.model.borrow_mut();
            let t = m.active_tab_mut();
            if t.history_idx > 0 {
                t.history_idx -= 1;
                Some(t.history[t.history_idx].clone())
            } else {
                None
            }
        };
        if let Some(p) = target {
            navigate(&w_c, p, false);
        }
    });
    tb_left.pack_start(&back_btn, false, false, 0);

    let fwd_btn = icon_button_rot("arrowTop", 16, if tab.history_idx + 1 < tab.history.len() { "#d4d4d8" } else { "#52525b" }, 90, "icon-btn", "Forward");
    fwd_btn.set_sensitive(tab.history_idx + 1 < tab.history.len());
    let w_c = w.clone();
    fwd_btn.connect_clicked(move |_| {
        let target = {
            let mut m = w_c.model.borrow_mut();
            let t = m.active_tab_mut();
            if t.history_idx + 1 < t.history.len() {
                t.history_idx += 1;
                Some(t.history[t.history_idx].clone())
            } else {
                None
            }
        };
        if let Some(p) = target {
            navigate(&w_c, p, false);
        }
    });
    tb_left.pack_start(&fwd_btn, false, false, 0);

    let up_btn = icon_button("arrowTop", 16, "#d4d4d8", "icon-btn", "Up");
    let w_c = w.clone();
    up_btn.connect_clicked(move |_| {
        let cur = w_c.model.borrow().active_tab().path.clone();
        if let Some(parent) = Path::new(&cur).parent() {
            let ps = parent.to_string_lossy().into_owned();
            navigate(&w_c, if ps.is_empty() { "/".to_string() } else { ps }, true);
        }
    });
    tb_left.pack_start(&up_btn, false, false, 0);
    toolbar.pack_start(&tb_left, false, false, 0);

    let tb_center = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    tb_center.style_context().add_class("tb-center");
    if editing_path {
        let path_entry = gtk::Entry::new();
        path_entry.set_text(&tab.path);
        let w_c = w.clone();
        path_entry.connect_activate(move |e| {
            let txt = e.text().to_string();
            navigate(&w_c, txt, true);
        });
        tb_center.pack_start(&path_entry, true, true, 0);
        path_entry.grab_focus();
    } else {
        let crumb_box = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        let segs: Vec<&str> = tab.path.split('/').filter(|s| !s.is_empty()).collect();
        let root_btn = gtk::Button::with_label("/");
        root_btn.style_context().add_class(if segs.is_empty() { "crumb-btn-last" } else { "crumb-btn" });
        let w_c = w.clone();
        root_btn.connect_clicked(move |_| navigate(&w_c, "/".to_string(), true));
        crumb_box.pack_start(&root_btn, false, false, 0);
        let mut acc = String::new();
        for (i, seg) in segs.iter().enumerate() {
            acc = format!("{acc}/{seg}");
            let b = gtk::Button::with_label(seg);
            b.style_context().add_class(if i + 1 == segs.len() { "crumb-btn-last" } else { "crumb-btn" });
            let dest = acc.clone();
            let w_c = w.clone();
            b.connect_clicked(move |_| navigate(&w_c, dest.clone(), true));
            crumb_box.pack_start(&b, false, false, 0);
        }
        let crumb_scroll = gtk::ScrolledWindow::new(gtk::Adjustment::NONE, gtk::Adjustment::NONE);
        crumb_scroll.set_policy(gtk::PolicyType::Automatic, gtk::PolicyType::Never);
        crumb_scroll.add(&crumb_box);
        let edit_btn = icon_button("edit", 14, "#71717a", "icon-btn", "Edit path (Ctrl+L)");
        let w_c = w.clone();
        edit_btn.connect_clicked(move |_| {
            w_c.model.borrow_mut().editing_path = true;
            render_main(&w_c);
        });
        tb_center.pack_start(&crumb_scroll, true, true, 0);
        tb_center.pack_start(&edit_btn, false, false, 0);
    }
    toolbar.pack_start(&tb_center, true, true, 0);

    let tb_right = gtk::Box::new(gtk::Orientation::Horizontal, 2);
    tb_right.style_context().add_class("tb-right");

    let search_btn = icon_button("search", 16, if tab.show_search { "#ffffff" } else { "#a1a1aa" }, if tab.show_search { "icon-btn-active" } else { "icon-btn" }, "Toggle search (Ctrl+F)");
    let w_c = w.clone();
    search_btn.connect_clicked(move |_| {
        {
            let mut m = w_c.model.borrow_mut();
            let t = m.active_tab_mut();
            t.show_search = !t.show_search;
            if !t.show_search {
                t.search.clear();
            }
        }
        render_main(&w_c);
        set_status(&w_c);
    });
    tb_right.pack_start(&search_btn, false, false, 0);

    let view_btn = icon_button(
        if view_mode == "grid" { "lines3" } else { "grid" },
        16,
        "#a1a1aa",
        "icon-btn",
        if view_mode == "grid" { "Switch to list view" } else { "Switch to grid view" },
    );
    let w_c = w.clone();
    view_btn.connect_clicked(move |_| {
        let next = if w_c.model.borrow().view_mode == "grid" { "list" } else { "grid" };
        {
            let mut m = w_c.model.borrow_mut();
            m.view_mode = next.to_string();
            let st = w_c.state.clone();
            let rt = Arc::clone(&w_c.rt);
            m.save_current_pref(&st, &rt, "viewMode", Value::String(next.to_string()));
        }
        render_main(&w_c);
    });
    tb_right.pack_start(&view_btn, false, false, 0);

    let hid_btn = icon_button(
        "preference",
        16,
        if show_hidden { "#ffffff" } else { "#71717a" },
        if show_hidden { "icon-btn-active" } else { "icon-btn" },
        if show_hidden { "Hide hidden files (Ctrl+H)" } else { "Show hidden files (Ctrl+H)" },
    );
    let w_c = w.clone();
    hid_btn.connect_clicked(move |_| {
        let next = !w_c.model.borrow().show_hidden;
        {
            let mut m = w_c.model.borrow_mut();
            m.show_hidden = next;
            let st = w_c.state.clone();
            let rt = Arc::clone(&w_c.rt);
            m.save_current_pref(&st, &rt, "showHidden", Value::Bool(next));
        }
        render_main(&w_c);
        set_status(&w_c);
    });
    tb_right.pack_start(&hid_btn, false, false, 0);

    let det_btn = icon_button("info", 16, if tab.show_details { "#ffffff" } else { "#a1a1aa" }, if tab.show_details { "icon-btn-active" } else { "icon-btn" }, "Toggle details (Alt+Enter)");
    let w_c = w.clone();
    det_btn.connect_clicked(move |_| {
        {
            let mut m = w_c.model.borrow_mut();
            let t = m.active_tab_mut();
            t.show_details = !t.show_details;
        }
        render_main(&w_c);
    });
    tb_right.pack_start(&det_btn, false, false, 0);

    let ref_btn = icon_button("rotateLeft", 15, "#a1a1aa", "icon-btn", "Refresh (F5)");
    let w_c = w.clone();
    ref_btn.connect_clicked(move |_| reload_directory(&w_c));
    tb_right.pack_start(&ref_btn, false, false, 0);

    toolbar.pack_start(&tb_right, false, false, 0);
    w.main_area.pack_start(&toolbar, false, false, 0);

    if tab.show_search {
        let sbox = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        sbox.style_context().add_class("tb-search");
        let entry = gtk::Entry::new();
        entry.set_placeholder_text(Some("Search files (Ctrl+F)..."));
        entry.set_text(&tab.search);
        let w_c = w.clone();
        entry.connect_changed(move |e| {
            w_c.model.borrow_mut().active_tab_mut().search = e.text().to_string();
            render_main(&w_c);
            set_status(&w_c);
        });
        sbox.pack_start(&entry, true, true, 0);
        w.main_area.pack_start(&sbox, false, false, 0);
    }

    let split = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    let viewport_panel = gtk::Box::new(gtk::Orientation::Vertical, 0);
    viewport_panel.style_context().add_class("panel");
    let scroll = gtk::ScrolledWindow::new(gtk::Adjustment::NONE, gtk::Adjustment::NONE);
    scroll.set_policy(gtk::PolicyType::Automatic, gtk::PolicyType::Automatic);

    if view_mode == "grid" {
        let flow = gtk::FlowBox::new();
        flow.set_valign(gtk::Align::Start);
        flow.set_max_children_per_line(12);
        flow.set_min_children_per_line(2);
        flow.set_selection_mode(gtk::SelectionMode::Multiple);
        flow.set_column_spacing(8);
        flow.set_row_spacing(8);
        flow.set_border_width(12);

        for item in &visible {
            let is_dir = item.get("isDirectory").and_then(|v| v.as_bool()).unwrap_or(false);
            let name = item.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let is_hidden = item.get("isHidden").and_then(|v| v.as_bool()).unwrap_or(false) || name.starts_with('.');
            let full = item_path(item, &tab.path);
            let card = gtk::Box::new(gtk::Orientation::Vertical, 6);
            card.set_size_request(152, -1);

            let well = gtk::Overlay::new();
            let well_bg = gtk::Box::new(gtk::Orientation::Vertical, 0);
            well_bg.style_context().add_class("thumb-well");
            well_bg.set_size_request(152, 88);
            let graphic = if is_dir {
                icons::material_image(&name, true, 46, "folder", "#d4d4d8")
            } else if let Some(thumb) = icons::thumb_image(&full, 152, 88) {
                thumb
            } else {
                icons::material_image(&name, false, 44, "textFile", "#a1a1aa")
            };
            graphic.set_halign(gtk::Align::Center);
            graphic.set_valign(gtk::Align::Center);
            well_bg.pack_start(&graphic, true, true, 0);
            well.add(&well_bg);

            if is_hidden {
                let badge = gtk::Label::new(Some("Hidden"));
                badge.style_context().add_class("hidden-badge");
                badge.set_halign(gtk::Align::End);
                badge.set_valign(gtk::Align::Start);
                badge.set_margin_top(6);
                badge.set_margin_end(6);
                well.add_overlay(&badge);
            }

            let lbl = gtk::Label::new(Some(&name));
            lbl.style_context().add_class("item-name");
            lbl.set_ellipsize(pango::EllipsizeMode::End);
            lbl.set_max_width_chars(20);
            lbl.set_tooltip_text(Some(&name));
            card.pack_start(&well, false, false, 0);
            card.pack_start(&lbl, false, false, 0);

            let ebox = gtk::EventBox::new();
            ebox.add(&card);
            let it_c = item.clone();
            let full_c = full.clone();
            let w_c = w.clone();
            ebox.connect_button_press_event(move |_, ev| {
                if ev.button() == 3 {
                    w_c.model.borrow_mut().selected_paths = vec![full_c.clone()];
                    open_context_menu(&w_c, Some(it_c.clone()), Some(ev));
                    return glib::Propagation::Stop;
                }
                if ev.event_type() == gdk::EventType::DoubleButtonPress && ev.button() == 1 {
                    open_entry(&w_c, &it_c);
                    return glib::Propagation::Stop;
                }
                w_c.model.borrow_mut().selected_paths = vec![full_c.clone()];
                set_status(&w_c);
                glib::Propagation::Proceed
            });
            flow.add(&ebox);
        }
        scroll.add(&flow);
    } else {
        let store = gtk::ListStore::new(&[
            String::static_type(),
            String::static_type(),
            String::static_type(),
            String::static_type(),
            String::static_type(),
            u32::static_type(),
        ]);
        for (idx, item) in visible.iter().enumerate() {
            let is_dir = item.get("isDirectory").and_then(|v| v.as_bool()).unwrap_or(false);
            let name = item.get("name").and_then(|v| v.as_str()).unwrap_or("");
            let mtime = item.get("mtime").and_then(|v| v.as_str()).unwrap_or("");
            let size_s = if is_dir {
                "—".to_string()
            } else {
                format_bytes(item.get("size").and_then(|v| v.as_u64()).unwrap_or(0), &unit)
            };
            let perm = item.get("permissions").and_then(|v| v.as_str()).unwrap_or("");
            let mime = if is_dir {
                "Folder"
            } else {
                item.get("mime").and_then(|v| v.as_str()).unwrap_or("File")
            };
            store.insert_with_values(
                None,
                &[
                    (0, &format!("{}  {name}", if is_dir { "📁" } else { "📄" })),
                    (1, &mtime),
                    (2, &mime),
                    (3, &perm),
                    (4, &size_s),
                    (5, &(idx as u32)),
                ],
            );
        }
        let tree = gtk::TreeView::with_model(&store);
        tree.set_headers_visible(true);
        for (ci, title) in ["Name", "Modified", "Type", "Permissions", "Size"].iter().enumerate() {
            let renderer = gtk::CellRendererText::new();
            let col = gtk::TreeViewColumn::new();
            col.set_title(title);
            col.set_resizable(true);
            gtk::prelude::CellLayoutExt::pack_start(&col, &renderer, true);
            gtk::prelude::CellLayoutExt::add_attribute(&col, &renderer, "text", ci as i32);
            if ci == 0 {
                col.set_expand(true);
            }
            tree.append_column(&col);
        }
        let vis_c = visible.clone();
        let w_c = w.clone();
        tree.connect_row_activated(move |tv, path, _| {
            if let Some(model) = tv.model() {
                if let Some(iter) = model.iter(path) {
                    let idx = model.value(&iter, 5).get::<u32>().unwrap_or(0) as usize;
                    if let Some(item) = vis_c.get(idx) {
                        open_entry(&w_c, item);
                    }
                }
            }
        });
        let vis_c = visible.clone();
        let tab_path = tab.path.clone();
        let w_c = w.clone();
        tree.connect_button_press_event(move |tv, ev| {
            if ev.button() == 3 {
                let (x, y) = ev.position();
                let picked = tv
                    .path_at_pos(x as i32, y as i32)
                    .and_then(|(p, _, _, _)| {
                        let p = p?;
                        let model = tv.model()?;
                        let iter = model.iter(&p)?;
                        let idx = model.value(&iter, 5).get::<u32>().unwrap_or(0) as usize;
                        vis_c.get(idx).cloned()
                    });
                if let Some(it) = &picked {
                    w_c.model.borrow_mut().selected_paths = vec![item_path(it, &tab_path)];
                }
                open_context_menu(&w_c, picked, Some(ev));
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        scroll.add(&tree);
    }

    viewport_panel.pack_start(&scroll, true, true, 0);
    split.pack_start(&viewport_panel, true, true, 0);

    if tab.show_details {
        let det = gtk::Box::new(gtk::Orientation::Vertical, 8);
        det.style_context().add_class("panel");
        det.set_size_request(280, -1);
        det.set_border_width(14);
        let sel_path = w.model.borrow().selected_paths.first().cloned().unwrap_or_else(|| tab.path.clone());
        let title = gtk::Label::new(Some("Details"));
        title.set_xalign(0.0);
        title.style_context().add_class("section-heading");
        det.pack_start(&title, false, false, 0);

        let info = w.rt.block_on(files::files_info(State::new(&w.state), sel_path.clone(), Some(false)));
        if let Ok(val) = info {
            let name = val.get("name").and_then(|v| v.as_str()).unwrap_or(&sel_path);
            let is_dir = val.get("isDirectory").and_then(|v| v.as_bool()).unwrap_or(false);
            let size = val.get("size").and_then(|v| v.as_u64()).unwrap_or(0);
            let mime = val.get("mime").and_then(|v| v.as_str()).unwrap_or(if is_dir { "Folder" } else { "File" });
            let perm = val.get("permissions").and_then(|v| v.as_str()).unwrap_or("—");
            for (k, v) in [
                ("Name", name.to_string()),
                ("Type", mime.to_string()),
                ("Size", if is_dir { "Folder".to_string() } else { format_bytes(size, &unit) }),
                ("Permissions", perm.to_string()),
                ("Path", sel_path.clone()),
            ] {
                let row = gtk::Box::new(gtk::Orientation::Vertical, 1);
                let kl = gtk::Label::new(Some(k));
                kl.set_xalign(0.0);
                kl.style_context().add_class("dim-label");
                let vl = gtk::Label::new(Some(&v));
                vl.set_xalign(0.0);
                vl.set_selectable(true);
                vl.set_line_wrap(true);
                row.pack_start(&kl, false, false, 0);
                row.pack_start(&vl, false, false, 0);
                det.pack_start(&row, false, false, 0);
            }
            if !is_dir {
                let hash_btn = gtk::Button::with_label("Calculate Checksums");
                hash_btn.style_context().add_class("pill-btn");
                let out_lbl = gtk::Label::new(None);
                out_lbl.set_xalign(0.0);
                out_lbl.set_selectable(true);
                out_lbl.set_line_wrap(true);
                out_lbl.style_context().add_class("dim-label");
                let sel_c = sel_path.clone();
                let out_c = out_lbl.clone();
                let w_c = w.clone();
                hash_btn.connect_clicked(move |_| {
                    let sha = w_c
                        .rt
                        .block_on(files::files_hash(sel_c.clone(), Some("sha256".to_string())))
                        .ok()
                        .and_then(|h| h.get("hash").or_else(|| h.get("sha256")).and_then(|v| v.as_str()).map(String::from))
                        .unwrap_or_default();
                    let md5 = w_c
                        .rt
                        .block_on(files::files_hash(sel_c.clone(), Some("md5".to_string())))
                        .ok()
                        .and_then(|h| h.get("hash").or_else(|| h.get("md5")).and_then(|v| v.as_str()).map(String::from))
                        .unwrap_or_default();
                    out_c.set_text(&format!("SHA-256: {sha}\nMD5: {md5}"));
                });
                det.pack_start(&hash_btn, false, false, 4);
                det.pack_start(&out_lbl, false, false, 0);
            }
        }
        split.pack_start(&det, false, false, 0);
    }

    w.main_area.pack_start(&split, true, true, 0);
}

fn render_drives_view(w: &Widgets) {
    let panel = gtk::Box::new(gtk::Orientation::Vertical, 10);
    panel.style_context().add_class("panel");
    panel.set_border_width(18);
    let hdr = gtk::Label::new(Some("Devices & Virtual Storage"));
    hdr.set_xalign(0.0);
    hdr.style_context().add_class("title-label");
    panel.pack_start(&hdr, false, false, 0);

    let scroll = gtk::ScrolledWindow::new(gtk::Adjustment::NONE, gtk::Adjustment::NONE);
    let list = gtk::Box::new(gtk::Orientation::Vertical, 6);
    let drives = w.model.borrow().places_data.get("drives").and_then(|v| v.as_array()).cloned().unwrap_or_default();
    for drv in drives {
        let disp = drv.get("display").and_then(|v| v.as_str()).unwrap_or("Drive").to_string();
        let fs_type = drv.get("fsType").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let size = drv.get("size").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let mp = drv.get("path").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let mounted = drv.get("isMounted").and_then(|v| v.as_bool()).unwrap_or(false);
        let dev_node = drv.get("deviceNode").and_then(|v| v.as_str()).unwrap_or("").to_string();

        let row = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        row.style_context().add_class("card-row");
        let meta = gtk::Box::new(gtk::Orientation::Vertical, 2);
        let t = gtk::Label::new(Some(&format!("{disp}  ·  {size}  {fs_type}")));
        t.set_xalign(0.0);
        let sub = gtk::Label::new(Some(if mounted { &mp } else { "Not mounted" }));
        sub.set_xalign(0.0);
        sub.style_context().add_class("dim-label");
        meta.pack_start(&t, false, false, 0);
        meta.pack_start(&sub, false, false, 0);
        row.pack_start(&meta, true, true, 0);

        if mounted && !mp.is_empty() {
            let open_btn = gtk::Button::with_label("Open");
            open_btn.style_context().add_class("pill-btn");
            let mp_c = mp.clone();
            let w_c = w.clone();
            open_btn.connect_clicked(move |_| navigate(&w_c, mp_c.clone(), true));
            row.pack_start(&open_btn, false, false, 0);
        } else if !dev_node.is_empty() {
            let m_btn = gtk::Button::with_label("Mount");
            m_btn.style_context().add_class("pill-btn");
            let w_c = w.clone();
            m_btn.connect_clicked(move |_| {
                let res = w_c.rt.block_on(places::places_post(
                    State::new(&w_c.state),
                    json!({ "action": "mount-block", "device": dev_node }),
                ));
                match res {
                    Ok(_) => {
                        load_places(&w_c);
                        render_all(&w_c);
                    }
                    Err(e) => show_error(&w_c, e),
                }
            });
            row.pack_start(&m_btn, false, false, 0);
        }
        list.pack_start(&row, false, false, 0);
    }

    if let Ok(vdevs) = w.rt.block_on(virtual_fs::virtual_devices(State::new(&w.state))) {
        if let Some(containers) = vdevs.get("containers").and_then(|v| v.as_array()) {
            if !containers.is_empty() {
                let cl = gtk::Label::new(Some("Containers"));
                cl.set_xalign(0.0);
                cl.style_context().add_class("section-heading");
                list.pack_start(&cl, false, false, 8);
                for c in containers {
                    let name = c.get("name").and_then(|v| v.as_str()).unwrap_or("Container");
                    let path = c.get("path").and_then(|v| v.as_str()).unwrap_or("").to_string();
                    let row = gtk::Box::new(gtk::Orientation::Horizontal, 10);
                    row.style_context().add_class("card-row");
                    let lbl = gtk::Label::new(Some(name));
                    lbl.set_xalign(0.0);
                    row.pack_start(&lbl, true, true, 0);
                    let open_btn = gtk::Button::with_label("Browse");
                    open_btn.style_context().add_class("pill-btn");
                    let w_c = w.clone();
                    open_btn.connect_clicked(move |_| navigate(&w_c, path.clone(), true));
                    row.pack_start(&open_btn, false, false, 0);
                    list.pack_start(&row, false, false, 0);
                }
            }
        }
    }

    scroll.add(&list);
    panel.pack_start(&scroll, true, true, 0);
    w.main_area.pack_start(&panel, true, true, 0);
}

fn render_analytics_view(w: &Widgets) {
    let panel = gtk::Box::new(gtk::Orientation::Vertical, 12);
    panel.style_context().add_class("panel");
    panel.set_border_width(18);
    let hdr = gtk::Label::new(Some("Storage Analytics"));
    hdr.set_xalign(0.0);
    hdr.style_context().add_class("title-label");
    panel.pack_start(&hdr, false, false, 0);

    let unit = w.model.borrow().size_unit().to_string();
    let dstat = stats::disk_stats();
    if !dstat.is_null() {
        let total = dstat.get("total").and_then(|v| v.as_u64()).unwrap_or(0);
        let used = dstat.get("used").and_then(|v| v.as_u64()).unwrap_or(0);
        let avail = dstat.get("available").and_then(|v| v.as_u64()).unwrap_or(0);
        let card = gtk::Box::new(gtk::Orientation::Vertical, 4);
        card.style_context().add_class("card-row");
        let lbl = gtk::Label::new(Some(&format!(
            "Used {} of {}  ·  {} available",
            format_bytes(used, &unit),
            format_bytes(total, &unit),
            format_bytes(avail, &unit)
        )));
        lbl.set_xalign(0.0);
        card.pack_start(&lbl, false, false, 0);
        panel.pack_start(&card, false, false, 0);
    }

    let idx_row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    idx_row.style_context().add_class("card-row");
    let st_val = indexer::indexer_status(State::new(&w.state));
    let st_str = st_val.get("status").and_then(|v| v.as_str()).unwrap_or("idle");
    let files_n = st_val.get("files").and_then(|v| v.as_u64()).unwrap_or(0);
    let lbl = gtk::Label::new(Some(&format!("Indexer status: {st_str}  ·  {files_n} indexed files")));
    lbl.set_xalign(0.0);
    idx_row.pack_start(&lbl, true, true, 0);
    let run_btn = gtk::Button::with_label("Index now");
    run_btn.style_context().add_class("primary-btn");
    let w_c = w.clone();
    run_btn.connect_clicked(move |_| {
        let _ = w_c.rt.block_on(indexer::indexer_start(w_c.app.clone(), State::new(&w_c.state), None, Some(2), Some(5)));
        render_main(&w_c);
    });
    idx_row.pack_start(&run_btn, false, false, 0);
    panel.pack_start(&idx_row, false, false, 0);

    let scroll = gtk::ScrolledWindow::new(gtk::Adjustment::NONE, gtk::Adjustment::NONE);
    let list = gtk::Box::new(gtk::Orientation::Vertical, 6);
    if let Ok(cats) = w.rt.block_on(stats::manage_categories(State::new(&w.state), None)) {
        if let Some(arr) = cats.get("categories").and_then(|v| v.as_array()) {
            for cat in arr {
                let label = cat.get("label").and_then(|v| v.as_str()).unwrap_or("Category");
                let size = cat.get("totalBytes").and_then(|v| v.as_u64()).unwrap_or(0);
                let count = cat.get("count").and_then(|v| v.as_u64()).unwrap_or(0);
                let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
                row.style_context().add_class("card-row");
                let l = gtk::Label::new(Some(&format!("{label}  ({count} items)")));
                l.set_xalign(0.0);
                let s = gtk::Label::new(Some(&format_bytes(size, &unit)));
                s.style_context().add_class("dim-label");
                row.pack_start(&l, true, true, 0);
                row.pack_start(&s, false, false, 0);
                list.pack_start(&row, false, false, 0);
            }
        }
    }
    scroll.add(&list);
    panel.pack_start(&scroll, true, true, 0);
    w.main_area.pack_start(&panel, true, true, 0);
}

fn render_quickshare_view(w: &Widgets) {
    let panel = gtk::Box::new(gtk::Orientation::Vertical, 12);
    panel.style_context().add_class("panel");
    panel.set_border_width(18);
    let hdr = gtk::Label::new(Some("Quick Share (LAN)"));
    hdr.set_xalign(0.0);
    hdr.style_context().add_class("title-label");
    panel.pack_start(&hdr, false, false, 0);

    let status = quickshare::quickshare_status(State::new(&w.state)).unwrap_or(Value::Null);
    let enabled = status.get("enabled").and_then(|v| v.as_bool()).unwrap_or(false);
    let card = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    card.style_context().add_class("card-row");
    let lbl = gtk::Label::new(Some(if enabled { "Quick Share active on local network" } else { "Quick Share disabled" }));
    lbl.set_xalign(0.0);
    card.pack_start(&lbl, true, true, 0);
    panel.pack_start(&card, false, false, 0);

    let peers_val = w.rt.block_on(quickshare::quickshare_peers(Some(200))).unwrap_or(Value::Null);
    let peers = peers_val.get("peers").and_then(|v| v.as_array()).cloned().unwrap_or_default();
    if peers.is_empty() {
        let none = gtk::Label::new(Some("No nearby devices detected yet."));
        none.set_xalign(0.0);
        none.style_context().add_class("dim-label");
        panel.pack_start(&none, false, false, 0);
    } else {
        for p in peers {
            let name = p.get("name").and_then(|v| v.as_str()).unwrap_or("Peer");
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
            row.style_context().add_class("card-row");
            let pl = gtk::Label::new(Some(name));
            pl.set_xalign(0.0);
            row.pack_start(&pl, true, true, 0);
            panel.pack_start(&row, false, false, 0);
        }
    }
    w.main_area.pack_start(&panel, true, true, 0);
}

fn render_settings_view(w: &Widgets) {
    let panel = gtk::Box::new(gtk::Orientation::Vertical, 12);
    panel.style_context().add_class("panel");
    panel.set_border_width(18);
    let hdr = gtk::Label::new(Some("Settings"));
    hdr.set_xalign(0.0);
    hdr.style_context().add_class("title-label");
    panel.pack_start(&hdr, false, false, 0);

    let scroll = gtk::ScrolledWindow::new(gtk::Adjustment::NONE, gtk::Adjustment::NONE);
    let list = gtk::Box::new(gtk::Orientation::Vertical, 8);

    let style_row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    style_row.style_context().add_class("card-row");
    let sl = gtk::Label::new(Some("Sidebar style"));
    sl.set_xalign(0.0);
    style_row.pack_start(&sl, true, true, 0);
    let cur_style = w.model.borrow().sidebar_style().to_string();
    let classic_btn = gtk::Button::with_label("Classic");
    classic_btn.style_context().add_class(if cur_style == "classic" { "primary-btn" } else { "pill-btn" });
    let w_c = w.clone();
    classic_btn.connect_clicked(move |_| {
        if let Some(a) = w_c.model.borrow_mut().cfg.get_mut("appearance").and_then(|v| v.as_object_mut()) {
            a.insert("sidebarStyle".to_string(), Value::String("classic".to_string()));
        }
        let _ = config::config_post(State::new(&w_c.state), json!({ "key": "appearance", "value": { "sidebarStyle": "classic" } }));
        render_all(&w_c);
    });
    let tree_btn = gtk::Button::with_label("Tree");
    tree_btn.style_context().add_class(if cur_style == "tree" { "primary-btn" } else { "pill-btn" });
    let w_c = w.clone();
    tree_btn.connect_clicked(move |_| {
        if let Some(a) = w_c.model.borrow_mut().cfg.get_mut("appearance").and_then(|v| v.as_object_mut()) {
            a.insert("sidebarStyle".to_string(), Value::String("tree".to_string()));
        }
        let _ = config::config_post(State::new(&w_c.state), json!({ "key": "appearance", "value": { "sidebarStyle": "tree" } }));
        render_all(&w_c);
    });
    style_row.pack_start(&classic_btn, false, false, 0);
    style_row.pack_start(&tree_btn, false, false, 0);
    list.pack_start(&style_row, false, false, 0);

    let per_dir_row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    per_dir_row.style_context().add_class("card-row");
    let pdl = gtk::Label::new(Some("Per-directory config"));
    pdl.set_xalign(0.0);
    per_dir_row.pack_start(&pdl, true, true, 0);
    let pd_sw = gtk::Switch::new();
    pd_sw.set_active(w.model.borrow().per_dir_enabled());
    let w_c = w.clone();
    pd_sw.connect_active_notify(move |sw| {
        let on = sw.is_active();
        if let Some(f) = w_c.model.borrow_mut().cfg.get_mut("files").and_then(|v| v.as_object_mut()) {
            f.insert("perDirConfig".to_string(), Value::Bool(on));
        }
        let _ = config::config_post(State::new(&w_c.state), json!({ "key": "files", "value": { "perDirConfig": on } }));
    });
    per_dir_row.pack_start(&pd_sw, false, false, 0);
    list.pack_start(&per_dir_row, false, false, 0);

    let ver_row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    ver_row.style_context().add_class("card-row");
    let vl = gtk::Label::new(Some(&format!("Cavira Files (Native GTK)  ·  v{}", updater::app_version())));
    vl.set_xalign(0.0);
    ver_row.pack_start(&vl, true, true, 0);
    list.pack_start(&ver_row, false, false, 0);

    if let Ok(pkgs) = w.rt.block_on(packages::packages_list()) {
        if let Some(plugins) = pkgs.get("plugins").and_then(|v| v.as_array()) {
            let pl = gtk::Label::new(Some("Plugins"));
            pl.set_xalign(0.0);
            pl.style_context().add_class("section-heading");
            list.pack_start(&pl, false, false, 8);
            for p in plugins {
                let name = p.get("name").and_then(|v| v.as_str()).unwrap_or("Plugin");
                let installed = p.get("installed").and_then(|v| v.as_bool()).unwrap_or(false);
                let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
                row.style_context().add_class("card-row");
                let l = gtk::Label::new(Some(name));
                l.set_xalign(0.0);
                let badge = gtk::Label::new(Some(if installed { "Installed" } else { "Missing" }));
                badge.style_context().add_class(if installed { "badge-green" } else { "badge-amber" });
                row.pack_start(&l, true, true, 0);
                row.pack_start(&badge, false, false, 0);
                list.pack_start(&row, false, false, 0);
            }
        }
    }

    scroll.add(&list);
    panel.pack_start(&scroll, true, true, 0);
    w.main_area.pack_start(&panel, true, true, 0);
}

fn render_main(w: &Widgets) {
    clear_box(&w.main_area);
    let mode = w.model.borrow().active_tab().mode.clone();
    match mode.as_str() {
        "drives" => render_drives_view(w),
        "analytics" => render_analytics_view(w),
        "quickshare" => render_quickshare_view(w),
        "settings" => render_settings_view(w),
        _ => render_files_view(w),
    }
    w.main_area.show_all();
    set_status(w);
}

fn render_all(w: &Widgets) {
    render_tabs(w);
    render_sidebar(w);
    render_main(w);
}

pub fn build_window(
    application: &gtk::Application,
    app: AppHandle,
    state: AppState,
    rt: Arc<tokio::runtime::Runtime>,
) -> gtk::ApplicationWindow {
    let window = gtk::ApplicationWindow::new(application);
    window.set_title("Cavira Files");
    window.set_default_size(1200, 800);
    window.set_app_paintable(true);
    if let Some(screen) = gtk::prelude::GtkWindowExt::screen(&window) {
        if let Some(visual) = screen.rgba_visual() {
            window.set_visual(Some(&visual));
        }
    }
    window.style_context().add_class("app-root");
    window.connect_draw(|_, ctx| {
        ctx.set_source_rgba(0.0, 0.0, 0.0, 0.88);
        ctx.set_operator(cairo::Operator::Source);
        let _ = ctx.paint();
        glib::Propagation::Proceed
    });

    let cfg = config::config_get(State::new(&state))
        .unwrap_or_else(|_| config::defaults());
    let home = home_dir().to_string_lossy().into_owned();
    let model = Rc::new(RefCell::new(UiModel::new(home, cfg)));

    let root = gtk::Box::new(gtk::Orientation::Vertical, 6);
    root.set_margin_bottom(6);

    let tab_bar = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    tab_bar.style_context().add_class("tab-bar");
    root.pack_start(&tab_bar, false, false, 0);

    let error_box = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    error_box.style_context().add_class("error-banner");
    error_box.set_margin_start(8);
    error_box.set_margin_end(8);
    let error_label = gtk::Label::new(None);
    error_label.set_xalign(0.0);
    error_label.set_selectable(true);
    let dismiss = gtk::Button::with_label("×");
    dismiss.set_relief(gtk::ReliefStyle::None);
    error_box.pack_start(&error_label, true, true, 0);
    error_box.pack_start(&dismiss, false, false, 0);
    error_box.set_no_show_all(true);
    root.pack_start(&error_box, false, false, 0);

    let body = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    body.set_margin_end(6);
    let sidebar_box = gtk::Box::new(gtk::Orientation::Vertical, 0);
    sidebar_box.set_size_request(248, -1);
    let right = gtk::Box::new(gtk::Orientation::Vertical, 6);
    let main_area = gtk::Box::new(gtk::Orientation::Vertical, 6);

    let footer = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    footer.style_context().add_class("footer-bar");
    let status_left = gtk::Label::new(Some(""));
    status_left.set_xalign(0.0);
    let status_right = gtk::Label::new(Some(""));
    status_right.set_xalign(1.0);
    status_right.set_ellipsize(pango::EllipsizeMode::Middle);
    footer.pack_start(&status_left, false, false, 0);
    footer.pack_start(&status_right, true, true, 0);

    right.pack_start(&main_area, true, true, 0);
    right.pack_start(&footer, false, false, 0);
    body.pack_start(&sidebar_box, false, false, 0);
    body.pack_start(&right, true, true, 0);
    root.pack_start(&body, true, true, 0);

    window.add(&root);

    let w = Widgets {
        window: window.clone(),
        tab_bar,
        sidebar_box,
        main_area,
        error_box: error_box.clone(),
        error_label,
        status_left,
        status_right,
        app,
        state,
        rt,
        model,
    };

    let w_d = w.clone();
    dismiss.connect_clicked(move |_| clear_error(&w_d));

    let w_k = w.clone();
    window.connect_key_press_event(move |_, ev| {
        let ctrl = ev.state().contains(gdk::ModifierType::CONTROL_MASK);
        let alt = ev.state().contains(gdk::ModifierType::MOD1_MASK);
        let kv = ev.keyval();
        if ctrl && kv == key::f {
            let mut m = w_k.model.borrow_mut();
            m.active_tab_mut().show_search = true;
            drop(m);
            render_main(&w_k);
            return glib::Propagation::Stop;
        }
        if ctrl && kv == key::l {
            w_k.model.borrow_mut().editing_path = true;
            render_main(&w_k);
            return glib::Propagation::Stop;
        }
        if ctrl && kv == key::h {
            let next = !w_k.model.borrow().show_hidden;
            w_k.model.borrow_mut().show_hidden = next;
            render_main(&w_k);
            return glib::Propagation::Stop;
        }
        if kv == key::F5 {
            reload_directory(&w_k);
            return glib::Propagation::Stop;
        }
        if kv == key::F4 {
            let dir = w_k.model.borrow().active_tab().path.clone();
            if let Err(e) = ops::open_terminal(State::new(&w_k.state), dir, None) {
                show_error(&w_k, e);
            }
            return glib::Propagation::Stop;
        }
        if alt && kv == key::Return {
            let mut m = w_k.model.borrow_mut();
            let cur = m.active_tab().show_details;
            m.active_tab_mut().show_details = !cur;
            drop(m);
            render_main(&w_k);
            return glib::Propagation::Stop;
        }
        if ctrl && kv == key::t {
            let home = home_dir().to_string_lossy().into_owned();
            {
                let mut m = w_k.model.borrow_mut();
                let id = m.next_tab_id;
                m.next_tab_id += 1;
                m.tabs.push(TabState {
                    id,
                    mode: "files".to_string(),
                    path: home.clone(),
                    history: vec![home],
                    history_idx: 0,
                    search: String::new(),
                    show_search: false,
                    show_details: false,
                });
                m.active_tab_id = id;
            }
            reload_directory(&w_k);
            return glib::Propagation::Stop;
        }
        if ctrl && kv == key::w {
            let mut switch = false;
            {
                let mut m = w_k.model.borrow_mut();
                if m.tabs.len() > 1 {
                    let id = m.active_tab_id;
                    m.tabs.retain(|t| t.id != id);
                    m.active_tab_id = m.tabs[0].id;
                    switch = m.active_tab().mode == "files";
                }
            }
            if switch {
                reload_directory(&w_k);
            } else {
                render_all(&w_k);
            }
            return glib::Propagation::Stop;
        }
        glib::Propagation::Proceed
    });

    load_places(&w);
    reload_directory(&w);
    window.show_all();
    window
}
