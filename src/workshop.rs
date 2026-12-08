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
/// a pak the user switched off lives as `x.pak.off`: that file is the install, keep it off
fn live_or_off(f: PathBuf) -> PathBuf {
    let mut s = f.as_os_str().to_os_string();
    s.push(".off");
    let off = PathBuf::from(s);
    if !f.is_file() && off.is_file() { off } else { f }
}

fn pre_path(f: &Path) -> PathBuf {
    let mut s = f.as_os_str().to_os_string();
    s.push(".pre_workshop");
    PathBuf::from(s)
}

fn acf(p: &Paths) -> Option<PathBuf> {
    Some(content_dir(p)?.parent()?.parent()?.join(format!("appworkshop_{}.acf", APP_ID)))
}

/// item ids Steam says are subscribed now. Steam leaves an unsubscribed item's folder on disk for a while
/// (friend: no subscriptions, yet his own mods showed as Workshop and could not be deleted). None = no acf, trust the folders.
/// shortcut: line scan of WorkshopItemDetails, not a real VDF parser; enough for Steam's fixed layout.
fn subscribed(p: &Paths) -> Option<HashSet<String>> {
    let t = fs::read_to_string(acf(p)?).ok()?;
    let mut out = HashSet::new();
    let mut id = String::new();
    for l in t[t.find("\"WorkshopItemDetails\"")?..].lines() {
        let parts: Vec<&str> = l.split('"').filter(|s| !s.trim().is_empty()).collect();
        match parts.as_slice() {
            [x] if x.chars().all(|c| c.is_ascii_digit()) => id = x.to_string(),
            ["subscribedby", v] if *v != "0" => { out.insert(id.clone()); }
            _ => {}
        }
    }
    Some(out)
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
        return Err(tr!("Закрой игру: моды из Мастерской ставятся только при закрытой игре", "Close the game first: Workshop mods install only while it is closed").into());
    }
    let prev: Map<String, Value> = ctx.load_cfg().get("workshop").and_then(|v| v.as_object().cloned()).unwrap_or_default();
    let mut now = Map::new();
    // the record above is per item; this one is per build: what each build's copy was last synced from
    let build = crate::builds::active_build(p);
    let wb: Map<String, Value> = ctx.load_cfg().get("workshop_b").and_then(|v| v.get(&build)).and_then(|v| v.as_object().cloned()).unwrap_or_default();
    let (mut copied, mut removed, mut new_mods) = (0, 0, vec![]);
    let mut updated = std::collections::BTreeSet::new();
    let root = content_dir(p);
    let subs = subscribed(p);
    let items: Vec<PathBuf> = root.as_ref().and_then(|r| fs::read_dir(r).ok())
        .map(|rd| rd.flatten().map(|e| e.path()).filter(|d| d.join("MISERY").is_dir())
            .filter(|d| subs.as_ref().map_or(true, |s| s.contains(&d.file_name().unwrap_or_default().to_string_lossy().to_string()))).collect())
        .unwrap_or_default();
    for item in &items {
        let id = item.file_name().unwrap_or_default().to_string_lossy().to_string();
        let old = prev.get(&id).map(recorded).unwrap_or_default();
        let mut files = Map::new();
        for src in walk_files(&item.join("MISERY")) {
            let Ok(rel) = src.strip_prefix(item) else { continue };
            // an item must not ship our backup name: on unsubscribe it would be "restored" and stay installed
            // Windows names ignore case and trailing dots/spaces: "x.PRE_WORKSHOP. " is the same file
            if src.file_name().map_or(false, |n| n.to_string_lossy().trim_end_matches(['.', ' ']).to_ascii_lowercase().ends_with(".pre_workshop")) { continue }
            let dst = live_or_off(p.game.join(rel));
            let st = stamp(&src);
            // copy what is missing or what the author changed since the last sync; local edits of unchanged files stay
            // a file this item never installed before (first subscribe) replaces what was there: an older copy from a zip
            // (friend: old shared/MiseryKit.lua kept, new MiseryMenu crashed on every click). 0.0.3 records (no stamp) stay as they were
            let changed = match old.get(&rel_str(rel)) { None => true, Some(v) => v.as_str().map_or(false, |o| o != st) }
                || wb.get(&rel_str(rel)).and_then(|v| v.as_str()).map_or(false, |o| o != st); // this build holds an older copy
            let user_cfg = matches!(dst.file_name().and_then(|e| e.to_str()), Some("config.ini"));
            if !dst.is_file() || (changed && !user_cfg) {
                if let Some(d) = dst.parent() { fs::create_dir_all(d).map_err(e2s)?; }
                // the same mod was already installed by hand: keep that copy, an unsubscribe puts it back
                let pre = pre_path(&dst);
                // (a file with the source's size and time is our own copy from a half-failed sync, not the player's)
                if dst.is_file() && !old.contains_key(&rel_str(rel)) && !pre.exists() && stamp(&dst) != st { fs::rename(&dst, &pre).map_err(e2s)?; }
                copy2(&src, &dst).map_err(e2s)?;
                copied += 1;
                if old.contains_key(&rel_str(rel)) { updated.insert(mod_of(&rel_str(rel))); } // the author's update, not a first install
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
    // still subscribed (acf lists it) but the folder is missing for a moment: keep its files and record untouched
    for (id, v) in &prev {
        if !now.contains_key(id) && subs.as_ref().map_or(false, |s| s.contains(id)) { now.insert(id.clone(), v.clone()); }
    }
    let keep: HashSet<String> = now.values().flat_map(|v| recorded(v).into_iter().map(|x| x.0)).collect();
    let mut gone_mods = HashSet::new();
    let mut seen = HashSet::new();
    for (rel, _) in prev.values().flat_map(recorded).chain(wb.clone()) {
        let rel = rel.as_str();
        if !seen.insert(rel.to_string()) || keep.contains(rel) || rel.contains("..") || !rel.starts_with("MISERY/") { continue }
        let dst = live_or_off(p.game.join(rel));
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
    let this: Map<String, Value> = now.values().flat_map(recorded).collect();
    ctx.cfg_edit(|c| {
        let e = c.entry("workshop_b").or_insert_with(|| json!({}));
        if let Value::Object(o) = e { o.insert(build, Value::Object(this)); }
        c.insert("workshop".into(), Value::Object(now));
        Ok(())
    })?;
    if !updated.is_empty() {
        if let Ok(mut u) = UPDATED.lock() { u.0 += 1; u.1 = updated.iter().cloned().collect(); }
    }
    Ok(json!({"items": items.len(), "copied": copied, "removed": removed, "updated": updated}))
}

/// mods the last sync updated from the Workshop: (counter, names); the UI says so when the counter moves
pub static UPDATED: std::sync::Mutex<(u64, Vec<String>)> = std::sync::Mutex::new((0, Vec::new()));

/// "MISERY/Binaries/Win64/ue4ss/Mods/Snow/x.lua" -> "Snow"; a pak file -> its name without extensions
fn mod_of(rel: &str) -> String {
    if let Some(r) = rel.strip_prefix("MISERY/Binaries/Win64/ue4ss/Mods/") {
        return r.split('/').next().unwrap_or(r).to_string();
    }
    let f = rel.rsplit('/').next().unwrap_or(rel);
    f.split('.').next().unwrap_or(f).to_string()
}

/// what the Workshop folder holds now (item ids, file names, sizes, mtimes): changes when Steam adds, updates or removes an item
fn signature(p: &Paths) -> String {
    let Some(root) = content_dir(p) else { return String::new() };
    let mut v: Vec<String> = walk_files(&root).iter().map(|f| format!("{}={}", rel_str(f.strip_prefix(&root).unwrap_or(f)), stamp(f))).collect();
    v.sort();
    if let Some(a) = acf(p) { v.push(stamp(&a)); } // an unsubscribe may change only the acf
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

/// dir/name, or dir/name.2, .3 ... when that is taken (two deletes in the same second share a trash folder)
fn free_name(dir: &Path, name: &str) -> PathBuf {
    let mut t = dir.join(name);
    let mut i = 1;
    while t.exists() {
        i += 1;
        t = dir.join(format!("{}.{}", name, i));
    }
    t
}

/// Delete a mod from the launcher: it goes to MiseryBuilds/_trash/<time>/ (nothing is lost) and leaves mods.txt.
/// A Workshop mod is refused: Steam would bring it back, the user has to unsubscribe.
pub fn delete_mod(ctx: &Ctx, p: &Paths, kind: &str, dir: &str, name: &str) -> R<String> {
    if ctx.game_running() {
        return Err(tr!("Закрой игру, потом удаляй моды", "Close the game first, then delete mods").into());
    }
    if name.is_empty() || name.contains(['/', '\\', ':']) || name.contains("..") || name.starts_with('.') {
        return Err(tr!("Плохое имя мода", "Bad mod name").into());
    }
    if SYSTEM.contains(&name) {
        return Err(tr!("Системный мод не удаляется: от него зависят другие", "A system mod cannot be deleted: other mods depend on it").into());
    }
    let ws: Vec<String> = ctx.load_cfg().get("workshop").and_then(|v| v.as_object().cloned()).unwrap_or_default()
        .values().flat_map(|v| recorded(v).into_iter().map(|x| x.0)).collect();
    let trash = crate::builds::broot(p).join("_trash").join(crate::builds::stamp());
    if kind == "pak" {
        if ![".", "~mods", "LogicMods"].contains(&dir) {
            return Err(tr!("Плохая папка пака", "Bad pak folder").into());
        }
        let root = p.paks.join(dir);
        let files: Vec<PathBuf> = ["pak", "ucas", "utoc", "sig"].iter()
            .flat_map(|e| [root.join(format!("{}.{}", name, e)), root.join(format!("{}.{}.off", name, e))]).filter(|f| f.is_file()).collect();
        if files.is_empty() { return Err(tr!("Пак не найден", "Pak not found").into()) }
        if files.iter().any(|f| f.strip_prefix(&p.game).map_or(false, |r| ws.iter().any(|w| w.trim_end_matches(".off") == rel_str(r).trim_end_matches(".off")))) {
            return Err(tr!("Это пак из Мастерской Steam: отпишись от него в Steam", "This pak comes from the Steam Workshop: unsubscribe in Steam").into());
        }
        let to = trash.join("Paks").join(dir);
        fs::create_dir_all(&to).map_err(e2s)?;
        for f in files { fs::rename(&f, free_name(&to, &f.file_name().unwrap_or_default().to_string_lossy())).map_err(e2s)?; }
    } else {
        let src = p.mods.join(name);
        if !src.is_dir() { return Err(tr!("Мод не найден", "Mod not found").into()) }
        let prefix = format!("MISERY/Binaries/Win64/ue4ss/Mods/{}/", name);
        if ws.iter().any(|w| w.starts_with(&prefix)) {
            return Err(tr!("Это мод из Мастерской Steam: отпишись от него в Steam, лаунчер уберёт его сам", "This mod comes from the Steam Workshop: unsubscribe in Steam and the launcher removes it").into());
        }
        let to = trash.join("Mods");
        fs::create_dir_all(&to).map_err(e2s)?;
        fs::rename(&src, free_name(&to, name)).map_err(e2s)?;
        let (mut order, mut state) = read_modstxt(p)?;
        if state.shift_remove(name).is_some() || order.contains(&name.to_string()) {
            order.retain(|x| x != name);
            write_modstxt(p, &order, &state)?;
        }
    }
    Ok(path_str(&trash))
}

/// where each mod of the list came from: "workshop" (+ item id) when the last sync installed its files, else "manual"
pub fn annotate(ctx: &Ctx, mods: Vec<Value>) -> Vec<Value> {
    let cfg = ctx.load_cfg();
    let items: Vec<(String, Vec<String>)> = cfg.get("workshop").and_then(|v| v.as_object()).map(|o| o.iter()
        .map(|(id, v)| (id.clone(), recorded(v).into_iter().map(|x| x.0).collect())).collect()).unwrap_or_default();
    mods.into_iter().map(|mut m| {
        let name = m["name"].as_str().unwrap_or_default().to_string();
        let owner = if m["kind"] == "pak" {
            let dir = m["dir"].as_str().unwrap_or(".");
            let base = if dir == "." { format!("MISERY/Content/Paks/{}.pak", name) } else { format!("MISERY/Content/Paks/{}/{}.pak", dir, name) };
            items.iter().find(|(_, f)| f.iter().any(|r| r == &base)).map(|x| x.0.clone())
        } else {
            let prefix = format!("MISERY/Binaries/Win64/ue4ss/Mods/{}/", name);
            items.iter().find(|(_, f)| f.iter().any(|r| r.starts_with(&prefix))).map(|x| x.0.clone())
        };
        if let Value::Object(o) = &mut m {
            o.insert("src".into(), json!(if owner.is_some() { "workshop" } else { "manual" }));
            if let Some(id) = owner { o.insert("wsid".into(), json!(id)); }
        }
        m
    }).collect()
}
