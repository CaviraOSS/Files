use crate::state::mime_from_ext;
use serde_json::{Value, json};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

fn xbel_path() -> Option<PathBuf> {
    #[cfg(target_os = "linux")]
    {
        if let Some(xdg) = std::env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()) {
            let p = PathBuf::from(xdg).join("recently-used.xbel");
            if p.is_file() {
                return Some(p);
            }
        }
        let home = std::env::var_os("HOME")?;
        let p = PathBuf::from(home).join(".local/share/recently-used.xbel");
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

fn xml_unescape(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    s.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
}

fn extract_attr<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let needle_dq = format!("{name}=\"");
    if let Some(pos) = tag.find(&needle_dq) {
        let rest = &tag[pos + needle_dq.len()..];
        let end = rest.find('"')?;
        return Some(&rest[..end]);
    }
    let needle_sq = format!("{name}='");
    if let Some(pos) = tag.find(&needle_sq) {
        let rest = &tag[pos + needle_sq.len()..];
        let end = rest.find('\'')?;
        return Some(&rest[..end]);
    }
    None
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let h1 = (bytes[i + 1] as char).to_digit(16);
            let h2 = (bytes[i + 2] as char).to_digit(16);
            if let (Some(a), Some(b)) = (h1, h2) {
                out.push(((a << 4) | b) as u8);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub fn recent_files(limit: Option<usize>) -> Value {
    let cap = limit.unwrap_or(60).clamp(1, 200);
    let Some(file_path) = xbel_path() else {
        return json!({ "items": [] });
    };
    let Ok(raw) = fs::read_to_string(&file_path) else {
        return json!({ "items": [] });
    };

    let mut entries: Vec<(String, String, String)> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut cursor = raw.as_str();

    while let Some(start) = cursor.find("<bookmark ") {
        let after_start = &cursor[start..];
        let Some(tag_end) = after_start.find('>') else {
            break;
        };
        let open_tag = &after_start[..tag_end];
        let rest_after_open = &after_start[tag_end + 1..];
        let block_end = rest_after_open.find("</bookmark>").unwrap_or(rest_after_open.len());
        let block = &rest_after_open[..block_end];
        cursor = if block_end < rest_after_open.len() {
            &rest_after_open[block_end + "</bookmark>".len()..]
        } else {
            ""
        };

        let Some(href_raw) = extract_attr(open_tag, "href") else {
            continue;
        };
        let href = xml_unescape(href_raw);
        let Some(path_enc) = href.strip_prefix("file://") else {
            continue;
        };
        let path_str = percent_decode(path_enc);
        if path_str.is_empty()
            || path_str.contains("/.local/share/Trash/")
            || path_str.contains("/.Trash-")
            || !seen.insert(path_str.clone())
        {
            continue;
        }

        let modified = extract_attr(open_tag, "visited")
            .or_else(|| extract_attr(open_tag, "modified"))
            .or_else(|| extract_attr(open_tag, "added"))
            .unwrap_or("")
            .to_string();

        let mime = block
            .find("<mime:mime-type ")
            .and_then(|pos| {
                let sub = &block[pos..];
                let end = sub.find('>')?;
                extract_attr(&sub[..end], "type").map(xml_unescape)
            })
            .unwrap_or_default();

        if mime == "inode/directory" {
            continue;
        }
        entries.push((modified, path_str, mime));
    }

    entries.sort_by(|a, b| b.0.cmp(&a.0));

    let mut items = Vec::with_capacity(cap.min(entries.len()));
    for (modified_iso, path_str, xbel_mime) in entries {
        if items.len() >= cap {
            break;
        }
        let p = Path::new(&path_str);
        let Ok(meta) = fs::metadata(p) else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        let name = p
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_string();
        if name.is_empty() {
            continue;
        }
        let parent_dir = p
            .parent()
            .map(|d| d.to_string_lossy().into_owned())
            .unwrap_or_else(|| "/".to_string());
        let ext = p
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let mime = if !xbel_mime.is_empty() {
            xbel_mime
        } else {
            mime_from_ext(&ext).to_string()
        };
        let modified_ms = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);

        items.push(json!({
            "name": name,
            "path": path_str,
            "parentDir": parent_dir,
            "size": meta.len(),
            "mime": mime,
            "extension": ext,
            "isDirectory": false,
            "modifiedAt": modified_ms,
            "recentAt": modified_iso,
        }));
    }

    json!({ "items": items })
}
