use gdk_pixbuf::{Pixbuf, prelude::*};
use serde_json::Value;
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::OnceLock;

const UI_ICONS_JS: &str = include_str!("../../views/icons/00.js");
const MATERIAL_ICONS_JS: &str = include_str!("../../views/icons/01.js");
const DIR_ALIASES_JSON: &str = include_str!("../../views/icons/01.aliases.dir.json");
const FILE_ALIASES_JSON: &str = include_str!("../../views/icons/01.aliases.json");
const IDK_ALIASES_JSON: &str = include_str!("../../views/icons/01.aliases.idk.json");

fn parse_js_svg_map(src: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let bytes = src.as_bytes();
    let mut i = match src.find('{') {
        Some(pos) => pos + 1,
        None => return map,
    };
    while i < bytes.len() {
        while i < bytes.len() && (bytes[i].is_ascii_whitespace() || bytes[i] == b',') {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] == b'}' {
            break;
        }
        let key = if bytes[i] == b'"' || bytes[i] == b'\'' {
            let q = bytes[i];
            i += 1;
            let start = i;
            while i < bytes.len() && bytes[i] != q {
                i += 1;
            }
            let k = &src[start..i];
            i += 1;
            k.to_string()
        } else {
            let start = i;
            while i < bytes.len() && bytes[i] != b':' && !bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            src[start..i].to_string()
        };
        while i < bytes.len() && bytes[i] != b':' {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] != b'`' {
            while i < bytes.len() && bytes[i] != b',' && bytes[i] != b'}' {
                i += 1;
            }
            continue;
        }
        i += 1;
        let start = i;
        while i < bytes.len() && bytes[i] != b'`' {
            i += 1;
        }
        let svg = &src[start..i];
        i += 1;
        if !key.is_empty() && svg.starts_with("<svg") {
            map.insert(key, svg.to_string());
        }
    }
    map
}

fn build_alias_map(primary_json: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for raw in [primary_json, IDK_ALIASES_JSON] {
        let Ok(Value::Object(obj)) = serde_json::from_str::<Value>(raw) else {
            continue;
        };
        for (icon, val) in obj {
            let Some(arr) = val.as_array() else { continue };
            for item in arr {
                if let Some(name) = item.as_str() {
                    map.entry(name.to_ascii_lowercase())
                        .or_insert_with(|| icon.clone());
                }
            }
        }
    }
    map
}

fn ui_map() -> &'static HashMap<String, String> {
    static MAP: OnceLock<HashMap<String, String>> = OnceLock::new();
    MAP.get_or_init(|| parse_js_svg_map(UI_ICONS_JS))
}

fn material_map() -> &'static HashMap<String, String> {
    static MAP: OnceLock<HashMap<String, String>> = OnceLock::new();
    MAP.get_or_init(|| parse_js_svg_map(MATERIAL_ICONS_JS))
}

fn dir_aliases() -> &'static HashMap<String, String> {
    static MAP: OnceLock<HashMap<String, String>> = OnceLock::new();
    MAP.get_or_init(|| build_alias_map(DIR_ALIASES_JSON))
}

fn file_aliases() -> &'static HashMap<String, String> {
    static MAP: OnceLock<HashMap<String, String>> = OnceLock::new();
    MAP.get_or_init(|| build_alias_map(FILE_ALIASES_JSON))
}

fn lookup_material_svg(name: &str, is_dir: bool) -> Option<&'static str> {
    let raw = name.trim().to_ascii_lowercase();
    if raw.is_empty() {
        return None;
    }
    let dot = raw.rfind('.');
    let ext = if !is_dir {
        dot.filter(|&d| d > 0).map(|d| &raw[d..]).unwrap_or("")
    } else {
        ""
    };
    let base = if !is_dir {
        match dot {
            Some(d) if d > 0 && !(raw.starts_with('.') && raw[1..].find('.').is_none()) => &raw[..d],
            _ => &raw,
        }
    } else {
        &raw
    };

    let mut keys = Vec::with_capacity(8);
    fn push_uniq(keys: &mut Vec<String>, s: String) {
        if !s.is_empty() && !keys.contains(&s) {
            keys.push(s);
        }
    }
    push_uniq(&mut keys, raw.clone());
    push_uniq(&mut keys, base.to_string());
    push_uniq(&mut keys, base.replace([' ', '_'], "-"));
    let snapshot = keys.clone();
    for k in snapshot {
        let bare = k.trim_start_matches('.').to_string();
        if !bare.is_empty() {
            push_uniq(&mut keys, bare.clone());
        }
        for form in [k, bare] {
            if form.is_empty() {
                continue;
            }
            if form.ends_with('s') && form.len() > 1 {
                push_uniq(&mut keys, form[..form.len() - 1].to_string());
            } else {
                push_uniq(&mut keys, format!("{form}s"));
            }
        }
    }

    let aliases = if is_dir { dir_aliases() } else { file_aliases() };
    let matched = keys
        .iter()
        .find_map(|k| aliases.get(k))
        .or_else(|| if !ext.is_empty() { aliases.get(&format!("*{ext}")) } else { None });

    let mats = material_map();
    if is_dir {
        if let Some(m) = matched {
            if let Some(svg) = mats.get(&format!("folder-{m}")) {
                return Some(svg.as_str());
            }
        }
        for k in &keys {
            if let Some(svg) = mats.get(&format!("folder-{k}")) {
                return Some(svg.as_str());
            }
            if let Some(svg) = mats.get(k) {
                return Some(svg.as_str());
            }
        }
        mats.get("folder").map(|s| s.as_str())
    } else {
        if let Some(m) = matched {
            if let Some(svg) = mats.get(&format!("file-{m}")).or_else(|| mats.get(m)) {
                return Some(svg.as_str());
            }
        }
        for k in &keys {
            if let Some(svg) = mats.get(k) {
                return Some(svg.as_str());
            }
        }
        None
    }
}

fn render_svg_pixbuf(svg: &str, size: i32, color: Option<&str>) -> Option<Pixbuf> {
    let mut xml = svg.to_string();
    if let Some(c) = color {
        xml = xml.replace("currentColor", c);
    }
    let loader = gdk_pixbuf::PixbufLoader::with_type("svg").ok()?;
    loader.set_size(size, size);
    loader.write(xml.as_bytes()).ok()?;
    loader.close().ok()?;
    loader.pixbuf()
}

thread_local! {
    static PIXBUF_CACHE: RefCell<HashMap<String, Option<Pixbuf>>> = RefCell::new(HashMap::new());
}

pub fn ui_image(name: &str, size: i32, color: &str) -> gtk::Image {
    ui_image_rot(name, size, color, 0)
}

pub fn ui_image_rot(name: &str, size: i32, color: &str, deg: i32) -> gtk::Image {
    let cache_key = format!("ui:{name}:{size}:{color}:{deg}");
    let pix = PIXBUF_CACHE.with(|c| {
        let mut cache = c.borrow_mut();
        if let Some(hit) = cache.get(&cache_key) {
            return hit.clone();
        }
        let svg = ui_map().get(name).or_else(|| material_map().get(name));
        let rendered = svg.and_then(|s| render_svg_pixbuf(s, size, Some(color))).map(|pb| {
            match deg {
                90 => pb.rotate_simple(gdk_pixbuf::PixbufRotation::Clockwise).unwrap_or(pb),
                180 => pb.rotate_simple(gdk_pixbuf::PixbufRotation::Upsidedown).unwrap_or(pb),
                270 => pb.rotate_simple(gdk_pixbuf::PixbufRotation::Counterclockwise).unwrap_or(pb),
                _ => pb,
            }
        });
        cache.insert(cache_key, rendered.clone());
        rendered
    });
    match pix {
        Some(pb) => gtk::Image::from_pixbuf(Some(&pb)),
        None => gtk::Image::new(),
    }
}

pub fn material_image(name: &str, is_dir: bool, size: i32, fallback_ui: &str, fallback_color: &str) -> gtk::Image {
    let cache_key = format!("mat:{}:{}:{size}", if is_dir { "d" } else { "f" }, name.to_ascii_lowercase());
    let pix = PIXBUF_CACHE.with(|c| {
        let mut cache = c.borrow_mut();
        if let Some(hit) = cache.get(&cache_key) {
            return hit.clone();
        }
        let rendered = lookup_material_svg(name, is_dir)
            .and_then(|s| render_svg_pixbuf(s, size, Some(fallback_color)));
        cache.insert(cache_key, rendered.clone());
        rendered
    });
    if let Some(pb) = pix {
        gtk::Image::from_pixbuf(Some(&pb))
    } else {
        ui_image(fallback_ui, size, fallback_color)
    }
}

pub fn thumb_image(path: &str, w: i32, h: i32) -> Option<gtk::Image> {
    let lower = path.to_ascii_lowercase();
    let is_img = [".png", ".jpg", ".jpeg", ".webp", ".gif", ".bmp", ".svg", ".ico"]
        .iter()
        .any(|ext| lower.ends_with(ext));
    if !is_img {
        return None;
    }
    let pb = Pixbuf::from_file_at_scale(path, w, h, true).ok()?;
    Some(gtk::Image::from_pixbuf(Some(&pb)))
}
