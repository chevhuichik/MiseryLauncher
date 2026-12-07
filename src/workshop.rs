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

fn rel_str(r: &Path) -> String {
    r.to_string_lossy().replace('\\', "/")
}

fn newer(src: &Path, dst: &Path) -> bool {
    let (Ok(a), Ok(b)) = (fs::metadata(src), fs::metadata(dst)) else { return true };
    a.len() != b.len() || matches!((a.modified(), b.modified()), (Ok(x), Ok(y)) if x > y)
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
        let mut files = vec![];
        for src in walk_files(&item.join("MISERY")) {
            let Ok(rel) = src.strip_prefix(item) else { continue };
            let dst = p.game.join(rel);
            let user_cfg = dst.is_file() && matches!(dst.extension().and_then(|e| e.to_str()), Some("ini"));
            // the user's own settings win over the item's defaults
            if !user_cfg && newer(&src, &dst) {
                if let Some(d) = dst.parent() { fs::create_dir_all(d).map_err(e2s)?; }
                copy2(&src, &dst).map_err(e2s)?;
                copied += 1;
            }
            files.push(Value::String(rel_str(rel)));
        }
        if let Ok(rd) = fs::read_dir(item.join("MISERY/Binaries/Win64/ue4ss/Mods")) {
            for e in rd.flatten().filter(|e| e.path().join("Scripts").is_dir()) {
                new_mods.push(e.file_name().to_string_lossy().to_string());
            }
        }
        now.insert(id, Value::Array(files));
    }
    let keep: HashSet<&str> = now.values().flat_map(|v| v.as_array().into_iter().flatten()).filter_map(|v| v.as_str()).collect();
    let mut gone_mods = HashSet::new();
    for f in prev.values().flat_map(|v| v.as_array().cloned().unwrap_or_default()) {
        let Some(rel) = f.as_str() else { continue };
        if keep.contains(rel) || rel.contains("..") || !rel.starts_with("MISERY/") { continue }
        let dst = p.game.join(rel);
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
