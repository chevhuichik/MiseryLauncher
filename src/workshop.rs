// Steam Workshop subscriptions: Steam puts them in steamapps/workshop/content/<app>/<id>/MISERY/...,
// the game reads only its own folder, so we copy them in and remember which files came from which item.
use crate::core::*;
use crate::tr;
use crate::util::*;
use serde_json::{json, Map, Value};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

pub fn content_dir(p: &Paths) -> Option<PathBuf> {
    // game = <lib>/steamapps/common/MISERY
    Some(p.game.parent()?.parent()?.join("workshop").join("content").join(APP_ID.to_string()))
}

/// where a file installed before the subscription waits while the Workshop copy is in place
fn pre_path(f: &Path) -> PathBuf {
    let mut s = f.as_os_str().to_os_string();
    s.push(".pre_workshop");
    PathBuf::from(s)
}

fn rel_str(r: &Path) -> String {
    r.to_string_lossy().replace('\\', "/")
}

/// size and mtime of the subscribed copy: a change here means the author updated the item
fn stamp(f: &Path) -> String {
    let m = fs::metadata(f).ok();
    let t = m.as_ref().and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
    format!("{}:{}", m.map_or(0, |m| m.len()), t)
}

/// files of one item as recorded last time: {rel: stamp}; 0.0.3 kept a bare list without stamps
fn recorded(v: &Value) -> Map<String, Value> {
    match v {
        Value::Object(o) => o.clone(),
        Value::Array(a) => a.iter().filter_map(|x| x.as_str()).map(|r| (r.to_string(), Value::Null)).collect(),
        _ => Map::new(),
    }
}

/// Copy every subscribed item into the game, delete files of items that were unsubscribed,
/// enable new UE4SS mods in mods.txt. Never runs while the game is running.
pub fn sync(ctx: &Ctx, p: &Paths) -> R<Value> {
    if ctx.game_running() {
        return Err(tr!("Закройте игру: моды из Мастерской ставятся только при закрытой игре", "Close the game first: Workshop mods install only while it is closed").into());
    }
    let prev: Map<String, Value> = ctx.load_cfg().get("workshop").and_then(|v| v.as_object().cloned()).unwrap_or_default();
    let mut now = Map::new();
    let (mut copied, mut removed, mut new_mods) = (0, 0, vec![]);
    let root = content_dir(p);
    let items: Vec<PathBuf> = root.as_ref().and_then(|r| fs::read_dir(r).ok())
        .map(|rd| rd.flatten().map(|e| e.path()).filter(|d| d.join("MISERY").is_dir()).collect())
        .unwrap_or_default();
    for item in &items {
        let id = item.file_name().unwrap_or_default().to_string_lossy().to_string();
        let old = prev.get(&id).map(recorded).unwrap_or_default();
        let mut files = Map::new();
        for src in walk_files(&item.join("MISERY")) {
            let Ok(rel) = src.strip_prefix(item) else { continue };
            // an item must not ship our backup name: on unsubscribe it would be "restored" and stay installed
            if src.to_string_lossy().ends_with(".pre_workshop") { continue }
            let dst = p.game.join(rel);
            let st = stamp(&src);
            // copy what is missing or what the author changed since the last sync; local edits of unchanged files stay
            // a file this item never installed before (first subscribe) replaces what was there: an older copy from a zip
            // (friend: old shared/MiseryKit.lua kept, new MiseryMenu crashed on every click). 0.0.3 records (no stamp) stay as they were
            let changed = match old.get(&rel_str(rel)) { None => true, Some(v) => v.as_str().map_or(false, |o| o != st) };
            let user_cfg = matches!(dst.file_name().and_then(|e| e.to_str()), Some("config.ini"));
            if !dst.is_file() || (changed && !user_cfg) {
                if let Some(d) = dst.parent() { fs::create_dir_all(d).map_err(e2s)?; }
                // the same mod was already installed by hand: keep that copy, an unsubscribe puts it back
                let pre = pre_path(&dst);
                if dst.is_file() && !old.contains_key(&rel_str(rel)) && !pre.exists() { fs::rename(&dst, &pre).map_err(e2s)?; }
                copy2(&src, &dst).map_err(e2s)?;
                copied += 1;
            }
            files.insert(rel_str(rel), Value::String(st));
        }
        if let Ok(rd) = fs::read_dir(item.join("MISERY/Binaries/Win64/ue4ss/Mods")) {
            for e in rd.flatten().filter(|e| e.path().join("Scripts").is_dir()) {
                new_mods.push(e.file_name().to_string_lossy().to_string());
            }
        }
        now.insert(id, Value::Object(files));
    }
    let keep: HashSet<String> = now.values().flat_map(|v| recorded(v).into_iter().map(|x| x.0)).collect();
    let mut gone_mods = HashSet::new();
    for (rel, _) in prev.values().flat_map(recorded) {
        let rel = rel.as_str();
        if keep.contains(rel) || rel.contains("..") || !rel.starts_with("MISERY/") { continue }
        let dst = p.game.join(rel);
        let pre = pre_path(&dst);
        if pre.is_file() {
            if fs::rename(&pre, &dst).is_err() { let _ = fs::remove_file(&dst).and_then(|_| fs::rename(&pre, &dst)); }
            continue;                                               // the user's own copy is back: the mod stays
        }
        if dst.is_file() && fs::remove_file(&dst).is_ok() {
            removed += 1;
        }
        if let Some(m) = rel.strip_prefix("MISERY/Binaries/Win64/ue4ss/Mods/").and_then(|r| r.split('/').next()) {
            gone_mods.insert(m.to_string());
        }
    }
    let (mut order, mut state) = read_modstxt(p)?;
    let before = (order.clone(), state.clone());
    for m in &new_mods {
        if !state.contains_key(m) {
            order.push(m.clone());
            state.insert(m.clone(), true);
        }
    }
    for m in gone_mods.iter().filter(|m| !new_mods.contains(m) && !p.mods.join(m.as_str()).join("Scripts/main.lua").is_file()) {
        order.retain(|x| x != m);
        state.shift_remove(m);
    }
    if (order.clone(), state.clone()) != before {
        write_modstxt(p, &order, &state)?;
    }
    ctx.cfg_edit(|c| { c.insert("workshop".into(), Value::Object(now)); Ok(()) })?;
    Ok(json!({"items": items.len(), "copied": copied, "removed": removed}))
}

/// what the Workshop folder holds now (item ids, file names, sizes, mtimes): changes when Steam adds, updates or removes an item
fn signature(p: &Paths) -> String {
    let Some(root) = content_dir(p) else { return String::new() };
    let mut v: Vec<String> = walk_files(&root).iter().map(|f| format!("{}={}", rel_str(f.strip_prefix(&root).unwrap_or(f)), stamp(f))).collect();
    v.sort();
    v.join("|")
}

static LAST: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// called on every UI refresh: a subscribe / unsubscribe in Steam shows up in the launcher without a restart.
/// While the game runs sync refuses; the signature is not stored, so it runs again once the game is closed.
pub fn sync_if_changed(ctx: &Ctx, p: &Paths) -> Option<Value> {
    let sig = signature(p);
    let mut last = LAST.lock().ok()?;
    if last.as_deref() == Some(sig.as_str()) { return None }
    let r = sync(ctx, p).ok()?;
    *last = Some(sig);
    Some(r)
}
