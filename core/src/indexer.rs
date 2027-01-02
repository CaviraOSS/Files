use crate::state::{AppState, home_dir, now_ms};
use serde_json::{Map, Value, json};
use std::collections::{HashMap, VecDeque};
use std::fs::{self, File};
use std::io::{BufRead, BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, UNIX_EPOCH};
use crate::compat::{AppHandle, Emitter, State};

#[derive(Default)]
struct IndexRuntime {
    status: String,
    root: String,
    started_at: u64,
    finished_at: u64,
    last_error: String,
    files: Arc<AtomicU64>,
    dirs: Arc<AtomicU64>,
    reused_dirs: Arc<AtomicU64>,
    bytes: Arc<AtomicU64>,
    errors: Arc<AtomicU64>,
    target_threads: Arc<AtomicUsize>,
    delay_ms: Arc<AtomicU64>,
    paused: Arc<AtomicBool>,
    cancelled: Arc<AtomicBool>,
}

struct DirSummary {
    mtime_ms: u64,
    files_count: u64,
    bytes: u64,
    subdirs: Vec<String>,
}

fn runtime() -> &'static Mutex<IndexRuntime> {
    static RT: OnceLock<Mutex<IndexRuntime>> = OnceLock::new();
    RT.get_or_init(|| {
        Mutex::new(IndexRuntime {
            status: "idle".to_string(),
            ..Default::default()
        })
    })
}

fn meta_time_ms(t: std::io::Result<std::time::SystemTime>) -> u64 {
    t.ok()
        .and_then(|st| st.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn pack_meta_with_hash(meta: &fs::Metadata, hash: Option<&str>) -> Value {
    let mut obj = Map::new();
    obj.insert("size".into(), json!(meta.len()));
    obj.insert("mtimeMs".into(), json!(meta_time_ms(meta.modified())));
    obj.insert("ctimeMs".into(), json!(meta_time_ms(meta.modified())));
    obj.insert("birthtimeMs".into(), json!(meta_time_ms(meta.created())));
    if let Some(h) = hash {
        obj.insert("h".into(), json!(h));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        obj.insert("mode".into(), json!(meta.mode()));
        obj.insert("uid".into(), json!(meta.uid()));
        obj.insert("gid".into(), json!(meta.gid()));
        obj.insert("ino".into(), json!(meta.ino()));
    }
    #[cfg(not(unix))]
    {
        obj.insert("mode".into(), json!(0));
        obj.insert("uid".into(), json!(0));
        obj.insert("gid".into(), json!(0));
        obj.insert("ino".into(), json!(0));
    }
    Value::Object(obj)
}

fn fast_partial_hash(path: &Path, size: u64) -> Option<String> {
    use sha2::{Digest, Sha256};
    use std::io::{Read, Seek, SeekFrom};
    const CHUNK: usize = 64 * 1024;
    if size < 1024 {
        return None;
    }
    let mut f = File::open(path).ok()?;
    let mut hasher = Sha256::new();
    hasher.update(size.to_le_bytes());
    let mut buf = [0u8; CHUNK];
    let n1 = f.read(&mut buf).ok()?;
    hasher.update(&buf[..n1]);
    if size > CHUNK as u64 {
        f.seek(SeekFrom::Start(size.saturating_sub(CHUNK as u64))).ok()?;
        let n2 = f.read(&mut buf).ok()?;
        hasher.update(&buf[..n2]);
    }
    Some(format!("{:x}", hasher.finalize()))
}

fn load_dir_summaries(path: &Path) -> HashMap<String, DirSummary> {
    let mut map = HashMap::new();
    let Ok(f) = File::open(path) else {
        return map;
    };
    let reader = BufReader::with_capacity(256 * 1024, f);
    for line in reader.lines().map_while(Result::ok) {
        if line.is_empty() {
            continue;
        }
        let Ok(v) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let Some(p) = v.get("p").and_then(|x| x.as_str()) else {
            continue;
        };
        let mtime_ms = v.get("m").and_then(|x| x.as_u64()).unwrap_or(0);
        let files_count = v.get("f").and_then(|x| x.as_u64()).unwrap_or(0);
        let bytes = v.get("b").and_then(|x| x.as_u64()).unwrap_or(0);
        let subdirs = v
            .get("d")
            .and_then(|x| x.as_array())
            .map(|arr| arr.iter().filter_map(|x| x.as_str().map(String::from)).collect())
            .unwrap_or_default();
        map.insert(p.to_string(), DirSummary { mtime_ms, files_count, bytes, subdirs });
    }
    map
}

fn status_json(st: &AppState) -> Value {
    let meta_dir = st.cache_subdir("meta");
    let index_path = meta_dir.join("home.json");
    let (exists, size_bytes, last_indexed) = match fs::metadata(&index_path) {
        Ok(m) if m.is_file() => (true, m.len(), meta_time_ms(m.modified())),
        _ => (false, 0, 0),
    };
    let rt = runtime().lock().unwrap();
    json!({
        "status": if rt.status.is_empty() { "idle" } else { &rt.status },
        "root": rt.root,
        "files": rt.files.load(Ordering::Relaxed),
        "dirs": rt.dirs.load(Ordering::Relaxed),
        "reusedDirs": rt.reused_dirs.load(Ordering::Relaxed),
        "bytes": rt.bytes.load(Ordering::Relaxed),
        "errors": rt.errors.load(Ordering::Relaxed),
        "threads": rt.target_threads.load(Ordering::Relaxed),
        "delayMs": rt.delay_ms.load(Ordering::Relaxed),
        "startedAt": rt.started_at,
        "finishedAt": rt.finished_at,
        "error": rt.last_error,
        "indexExists": exists,
        "indexSizeBytes": size_bytes,
        "lastIndexedAt": last_indexed,
        "indexPath": index_path.to_string_lossy(),
        "cores": std::thread::available_parallelism().map(|n| n.get()).unwrap_or(2),
    })
}

fn should_skip_dir(path: &Path) -> bool {
    if cfg!(target_os = "linux") {
        let s = path.to_string_lossy();
        matches!(s.as_ref(), "/proc" | "/sys" | "/dev" | "/run")
    } else {
        false
    }
}
pub fn indexer_status(state: State<'_, AppState>) -> Value {
    status_json(&state)
}
pub async fn indexer_dir_size(state: State<'_, AppState>, path: String) -> Result<Value, String> {
    let st = state.inner().clone();
    tokio::task::spawn_blocking(move || {
        let meta_dir = st.cache_subdir("meta");
        let summaries_path = meta_dir.join("home_dirs.ndjson");
        let Ok(meta) = fs::metadata(&summaries_path) else {
            return Ok(json!({ "indexed": false }));
        };
        let indexed_at = meta_time_ms(meta.modified());
        let target = path.replace('\\', "/");
        let target = target.trim_end_matches('/');
        let prefix = if target.is_empty() { "/".to_string() } else { format!("{target}/") };
        let f = File::open(&summaries_path).map_err(|e| e.to_string())?;
        let reader = BufReader::with_capacity(256 * 1024, f);
        let mut bytes = 0_u64;
        let mut files = 0_u64;
        let mut dirs = 0_u64;
        let mut matched = false;
        for line in reader.lines().map_while(Result::ok) {
            if line.is_empty() {
                continue;
            }
            if !target.is_empty() && !line.contains(target) {
                continue;
            }
            let Ok(v) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            let Some(p) = v.get("p").and_then(|x| x.as_str()) else {
                continue;
            };
            let pn = p.replace('\\', "/");
            let pn = pn.trim_end_matches('/');
            let is_exact = pn == target || (target.is_empty() && pn.is_empty());
            let is_child = pn.starts_with(&prefix);
            if is_exact || is_child {
                matched = true;
                files += v.get("f").and_then(|x| x.as_u64()).unwrap_or(0);
                bytes += v.get("b").and_then(|x| x.as_u64()).unwrap_or(0);
                if is_child {
                    dirs += 1;
                }
            }
        }
        if !matched {
            return Ok(json!({ "indexed": false }));
        }
        Ok(json!({
            "indexed": true,
            "bytes": bytes,
            "files": files,
            "dirs": dirs,
            "indexedAt": indexed_at,
        }))
    })
    .await
    .map_err(|e| e.to_string())?
}
pub fn indexer_tune(threads: Option<usize>, delay_ms: Option<u64>) -> Value {
    let max_cores = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(2).max(1);
    let rt = runtime().lock().unwrap();
    if let Some(t) = threads {
        rt.target_threads.store(t.clamp(1, max_cores), Ordering::Relaxed);
    }
    if let Some(d) = delay_ms {
        rt.delay_ms.store(d.min(200), Ordering::Relaxed);
    }
    json!({
        "ok": true,
        "threads": rt.target_threads.load(Ordering::Relaxed),
        "delayMs": rt.delay_ms.load(Ordering::Relaxed),
    })
}
pub fn indexer_control(action: String) -> Result<Value, String> {
    let mut rt = runtime().lock().unwrap();
    match action.as_str() {
        "pause" => {
            if rt.status == "running" || rt.status == "preparing" {
                rt.paused.store(true, Ordering::SeqCst);
                rt.status = "paused".to_string();
            }
        }
        "resume" => {
            if rt.status == "paused" {
                rt.paused.store(false, Ordering::SeqCst);
                rt.status = "running".to_string();
            }
        }
        "cancel" => {
            if rt.status == "running" || rt.status == "paused" || rt.status == "preparing" {
                rt.cancelled.store(true, Ordering::SeqCst);
                rt.paused.store(false, Ordering::SeqCst);
                rt.status = "cancelling".to_string();
            }
        }
        _ => return Err("Invalid indexer action".to_string()),
    }
    Ok(json!({ "ok": true, "status": rt.status }))
}
pub async fn indexer_start(
    app: AppHandle,
    state: State<'_, AppState>,
    root: Option<String>,
    threads: Option<usize>,
    delay_ms: Option<u64>,
) -> Result<Value, String> {
    let st = state.inner().clone();
    let target_root = root
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| home_dir().to_string_lossy().into_owned());
    let max_cores = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(2).max(1);
    let workers = threads.unwrap_or(2).clamp(1, max_cores);
    let throttle = delay_ms.unwrap_or(5).min(200);

    let (files_c, dirs_c, reused_c, bytes_c, errs_c, target_t, delay_a, paused, cancelled) = {
        let mut rt = runtime().lock().unwrap();
        if matches!(rt.status.as_str(), "preparing" | "running" | "paused" | "cancelling") {
            return Err("Indexer is already running".to_string());
        }
        rt.status = "running".to_string();
        rt.root = target_root.clone();
        rt.started_at = now_ms();
        rt.finished_at = 0;
        rt.last_error.clear();
        rt.files.store(0, Ordering::Relaxed);
        rt.dirs.store(0, Ordering::Relaxed);
        rt.reused_dirs.store(0, Ordering::Relaxed);
        rt.bytes.store(0, Ordering::Relaxed);
        rt.errors.store(0, Ordering::Relaxed);
        rt.target_threads.store(workers, Ordering::Relaxed);
        rt.delay_ms.store(throttle, Ordering::Relaxed);
        rt.paused.store(false, Ordering::SeqCst);
        rt.cancelled.store(false, Ordering::SeqCst);
        (
            Arc::clone(&rt.files),
            Arc::clone(&rt.dirs),
            Arc::clone(&rt.reused_dirs),
            Arc::clone(&rt.bytes),
            Arc::clone(&rt.errors),
            Arc::clone(&rt.target_threads),
            Arc::clone(&rt.delay_ms),
            Arc::clone(&rt.paused),
            Arc::clone(&rt.cancelled),
        )
    };

    let st_bg = st.clone();
    std::thread::spawn(move || {
        let meta_dir = st_bg.cache_subdir("meta");
        let _ = fs::create_dir_all(&meta_dir);
        let out_path = meta_dir.join("home.json");
        let out_part = meta_dir.join(format!("home.{}.part", std::process::id()));
        let refined_path = meta_dir.join("home_refined.json");
        let summaries_path = meta_dir.join("home_dirs.ndjson");
        let summaries_part = meta_dir.join(format!("home_dirs.{}.part", std::process::id()));
        let raw_cache_path = meta_dir.join("home_entries.ndjson");
        let raw_cache_part = meta_dir.join(format!("home_entries.{}.part", std::process::id()));

        let have_full_cache = out_path.is_file() && raw_cache_path.is_file();
        let prev_summaries = Arc::new(if have_full_cache {
            load_dir_summaries(&summaries_path)
        } else {
            HashMap::new()
        });

        let queue = Arc::new(Mutex::new(VecDeque::from([PathBuf::from(&target_root)])));
        let active_workers = Arc::new(AtomicU64::new(0));
        let changed_entries: Arc<Mutex<HashMap<String, String>>> = Arc::new(Mutex::new(HashMap::new()));
        let sum_writer: Arc<Mutex<Option<BufWriter<File>>>> = Arc::new(Mutex::new(
            File::create(&summaries_part).ok().map(|f| BufWriter::with_capacity(64 * 1024, f)),
        ));
        let changed_count = Arc::new(AtomicU64::new(0));
        let emit_app = app.clone();
        let last_emit = Arc::new(AtomicU64::new(0));

        let mut handles = Vec::with_capacity(max_cores);
        for worker_id in 0..max_cores {
            let q = Arc::clone(&queue);
            let act = Arc::clone(&active_workers);
            let prev = Arc::clone(&prev_summaries);
            let ch_map = Arc::clone(&changed_entries);
            let sum_buf = Arc::clone(&sum_writer);
            let ch_c = Arc::clone(&changed_count);
            let f_c = Arc::clone(&files_c);
            let d_c = Arc::clone(&dirs_c);
            let r_c = Arc::clone(&reused_c);
            let b_c = Arc::clone(&bytes_c);
            let e_c = Arc::clone(&errs_c);
            let tt = Arc::clone(&target_t);
            let dm = Arc::clone(&delay_a);
            let p_f = Arc::clone(&paused);
            let c_f = Arc::clone(&cancelled);
            let le = Arc::clone(&last_emit);
            let app_t = emit_app.clone();
            handles.push(std::thread::spawn(move || loop {
                if c_f.load(Ordering::SeqCst) {
                    break;
                }
                while p_f.load(Ordering::SeqCst) && !c_f.load(Ordering::SeqCst) {
                    std::thread::sleep(Duration::from_millis(80));
                }
                if c_f.load(Ordering::SeqCst) {
                    break;
                }
                if worker_id >= tt.load(Ordering::Relaxed) {
                    let done = {
                        let guard = q.lock().unwrap();
                        guard.is_empty() && act.load(Ordering::SeqCst) == 0
                    };
                    if done {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(40));
                    continue;
                }
                let next_dir = {
                    let mut guard = q.lock().unwrap();
                    if let Some(d) = guard.pop_front() {
                        act.fetch_add(1, Ordering::SeqCst);
                        Some(d)
                    } else if act.load(Ordering::SeqCst) == 0 {
                        break;
                    } else {
                        None
                    }
                };
                let Some(dir) = next_dir else {
                    std::thread::sleep(Duration::from_millis(15));
                    continue;
                };
                let mut hit_cache = false;
                if !should_skip_dir(&dir) {
                    let key = dir.to_string_lossy().into_owned();
                    let cur_mtime = fs::metadata(&dir)
                        .ok()
                        .map(|m| meta_time_ms(m.modified()))
                        .unwrap_or(0);
                    if let Some(cached) = (cur_mtime > 0).then(|| prev.get(&key)).flatten().filter(|s| s.mtime_ms == cur_mtime) {
                        hit_cache = true;
                        f_c.fetch_add(cached.files_count, Ordering::Relaxed);
                        b_c.fetch_add(cached.bytes, Ordering::Relaxed);
                        d_c.fetch_add(1, Ordering::Relaxed);
                        r_c.fetch_add(1, Ordering::Relaxed);
                        if !cached.subdirs.is_empty() {
                            let mut guard = q.lock().unwrap();
                            for ds in &cached.subdirs {
                                guard.push_back(PathBuf::from(ds));
                            }
                        }
                        let sum_line = json!({
                            "p": key,
                            "m": cached.mtime_ms,
                            "f": cached.files_count,
                            "b": cached.bytes,
                            "d": cached.subdirs,
                        })
                        .to_string();
                        if let Ok(mut guard) = sum_buf.lock() {
                            if let Some(w) = guard.as_mut() {
                                let _ = writeln!(w, "{sum_line}");
                            }
                        }
                    } else if let Ok(rd) = fs::read_dir(&dir) {
                        let mut files_map = Map::new();
                        let mut subdirs: Vec<String> = Vec::new();
                        let mut new_dirs = Vec::new();
                        let mut dir_bytes = 0_u64;
                        let mut dir_files = 0_u64;
                        for entry in rd {
                            if c_f.load(Ordering::SeqCst) {
                                break;
                            }
                            let Ok(entry) = entry else {
                                e_c.fetch_add(1, Ordering::Relaxed);
                                continue;
                            };
                            let path = entry.path();
                            let name = entry.file_name().to_string_lossy().into_owned();
                            let Ok(ft) = entry.file_type() else {
                                e_c.fetch_add(1, Ordering::Relaxed);
                                continue;
                            };
                            if ft.is_dir() && !ft.is_symlink() {
                                let p_str = path.to_string_lossy().into_owned();
                                subdirs.push(p_str);
                                new_dirs.push(path);
                            } else if let Ok(meta) = fs::symlink_metadata(&path) {
                                dir_files += 1;
                                let h = if !ft.is_symlink() && meta.is_file() {
                                    dir_bytes += meta.len();
                                    fast_partial_hash(&path, meta.len())
                                } else {
                                    None
                                };
                                files_map.insert(name, pack_meta_with_hash(&meta, h.as_deref()));
                            } else {
                                e_c.fetch_add(1, Ordering::Relaxed);
                            }
                        }
                        f_c.fetch_add(dir_files, Ordering::Relaxed);
                        b_c.fetch_add(dir_bytes, Ordering::Relaxed);
                        if !new_dirs.is_empty() {
                            let mut guard = q.lock().unwrap();
                            for nd in new_dirs {
                                guard.push_back(nd);
                            }
                        }
                        d_c.fetch_add(1, Ordering::Relaxed);
                        ch_c.fetch_add(1, Ordering::Relaxed);
                        let key_json = serde_json::to_string(&key).unwrap_or_default();
                        let val_json = json!({ "files": Value::Object(files_map), "dirs": subdirs }).to_string();
                        let entry_line = format!("{key_json}\t{val_json}");
                        ch_map.lock().unwrap().insert(key.clone(), entry_line);
                        let sum_line = json!({
                            "p": key,
                            "m": cur_mtime,
                            "f": dir_files,
                            "b": dir_bytes,
                            "d": subdirs,
                        })
                        .to_string();
                        if let Ok(mut guard) = sum_buf.lock() {
                            if let Some(w) = guard.as_mut() {
                                let _ = writeln!(w, "{sum_line}");
                            }
                        }
                    } else {
                        e_c.fetch_add(1, Ordering::Relaxed);
                    }
                }
                act.fetch_sub(1, Ordering::SeqCst);
                let now = now_ms();
                let prev_t = le.load(Ordering::Relaxed);
                if (prev_t == 0 || now.saturating_sub(prev_t) >= 150) && le.compare_exchange(prev_t, now, Ordering::Relaxed, Ordering::Relaxed).is_ok() {
                    let _ = app_t.emit(
                        "indexer:progress",
                        json!({
                            "status": if p_f.load(Ordering::Relaxed) { "paused" } else { "running" },
                            "files": f_c.load(Ordering::Relaxed),
                            "dirs": d_c.load(Ordering::Relaxed),
                            "reusedDirs": r_c.load(Ordering::Relaxed),
                            "bytes": b_c.load(Ordering::Relaxed),
                            "errors": e_c.load(Ordering::Relaxed),
                            "threads": tt.load(Ordering::Relaxed),
                            "delayMs": dm.load(Ordering::Relaxed),
                        }),
                    );
                }
                if !hit_cache {
                    let wait_ms = dm.load(Ordering::Relaxed);
                    if wait_ms > 0 {
                        std::thread::sleep(Duration::from_millis(wait_ms));
                    }
                }
            }));
        }

        for h in handles {
            let _ = h.join();
        }
        drop(prev_summaries);

        let was_cancelled = cancelled.load(Ordering::SeqCst);
        let write_err = if was_cancelled {
            drop(sum_writer.lock().unwrap().take());
            let _ = fs::remove_file(&summaries_part);
            None
        } else {
            let changed = std::mem::take(&mut *changed_entries.lock().unwrap());
            let write_sums = || -> Result<(), String> {
                if let Some(mut sw) = sum_writer.lock().unwrap().take() {
                    sw.flush().map_err(|e| e.to_string())?;
                }
                if summaries_part.is_file() {
                    fs::rename(&summaries_part, &summaries_path).map_err(|e| e.to_string())?;
                }
                Ok(())
            };

            let nothing_changed = have_full_cache && changed.is_empty() && changed_count.load(Ordering::Relaxed) == 0;
            if nothing_changed {
                write_sums().err()
            } else {
                let res = (|| -> Result<(), String> {
                    let ef = File::create(&raw_cache_part).map_err(|e| e.to_string())?;
                    let mut ew = BufWriter::with_capacity(512 * 1024, ef);
                    let jf = File::create(&out_part).map_err(|e| e.to_string())?;
                    let mut jw = BufWriter::with_capacity(512 * 1024, jf);
                    jw.write_all(b"{").map_err(|e| e.to_string())?;
                    let mut first = true;
                    let mut remaining = changed;

                    if have_full_cache {
                        if let Ok(prev_f) = File::open(&raw_cache_path) {
                            let reader = BufReader::with_capacity(512 * 1024, prev_f);
                            for line in reader.lines().map_while(Result::ok) {
                                let Some((kjson, vjson)) = line.split_once('\t') else {
                                    continue;
                                };
                                let key: String = serde_json::from_str(kjson).unwrap_or_default();
                                if let Some(new_line) = remaining.remove(&key) {
                                    if let Some((nk, nv)) = new_line.split_once('\t') {
                                        writeln!(ew, "{new_line}").map_err(|e| e.to_string())?;
                                        if !first {
                                            jw.write_all(b",").map_err(|e| e.to_string())?;
                                        }
                                        first = false;
                                        write!(jw, "{nk}:{nv}").map_err(|e| e.to_string())?;
                                    }
                                } else {
                                    writeln!(ew, "{line}").map_err(|e| e.to_string())?;
                                    if !first {
                                        jw.write_all(b",").map_err(|e| e.to_string())?;
                                    }
                                    first = false;
                                    write!(jw, "{kjson}:{vjson}").map_err(|e| e.to_string())?;
                                }
                            }
                        }
                    }

                    for new_line in remaining.into_values() {
                        if let Some((nk, nv)) = new_line.split_once('\t') {
                            writeln!(ew, "{new_line}").map_err(|e| e.to_string())?;
                            if !first {
                                jw.write_all(b",").map_err(|e| e.to_string())?;
                            }
                            first = false;
                            write!(jw, "{nk}:{nv}").map_err(|e| e.to_string())?;
                        }
                    }
                    jw.write_all(b"}").map_err(|e| e.to_string())?;
                    ew.flush().map_err(|e| e.to_string())?;
                    jw.flush().map_err(|e| e.to_string())?;
                    fs::rename(&raw_cache_part, &raw_cache_path).map_err(|e| e.to_string())?;
                    fs::rename(&out_part, &out_path).map_err(|e| e.to_string())?;
                    let _ = fs::remove_file(&refined_path);
                    write_sums()
                })();
                if res.is_err() {
                    let _ = fs::remove_file(&raw_cache_part);
                    let _ = fs::remove_file(&out_part);
                    let _ = fs::remove_file(&summaries_part);
                }
                res.err()
            }
        };

        let final_status = if was_cancelled {
            "cancelled"
        } else if write_err.is_some() {
            "failed"
        } else {
            "completed"
        };
        {
            let mut rt = runtime().lock().unwrap();
            rt.status = final_status.to_string();
            rt.finished_at = now_ms();
            rt.last_error = write_err.unwrap_or_default();
        }
        let _ = app.emit(
            "indexer:progress",
            json!({
                "status": final_status,
                "files": files_c.load(Ordering::Relaxed),
                "dirs": dirs_c.load(Ordering::Relaxed),
                "reusedDirs": reused_c.load(Ordering::Relaxed),
                "bytes": bytes_c.load(Ordering::Relaxed),
                "errors": errs_c.load(Ordering::Relaxed),
            }),
        );
    });

    Ok(status_json(&st))
}
