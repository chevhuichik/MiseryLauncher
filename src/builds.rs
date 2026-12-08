// Builds: separate mod sets (Mods folder + mod paks). Switching swaps the live set with MiseryBuilds/<name>;
// every move is journaled and rolled back on failure. Saves are shared and backed up to _saves before a switch.
use crate::core::*;
use crate::tr;
use crate::util::*;
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

const DEFAULT_BUILD: &str = "Main";

pub fn broot(p: &Paths) -> PathBuf {
    p.game.join("MiseryBuilds")
}

pub fn active_build(p: &Paths) -> String {
    match read_text_plain(&broot(p).join("active.txt")) {
        Some(s) if !s.trim().is_empty() => s.trim().to_string(),
        _ => DEFAULT_BUILD.to_string(),
    }
}

fn read_text_plain(f: &Path) -> Option<String> {
    fs::read(f).ok().map(|b| String::from_utf8_lossy(&b).into_owned())
}

pub fn set_active(p: &Paths, name: &str) -> R<()> {
    fs::create_dir_all(broot(p)).map_err(e2s)?;
    fs::write(broot(p).join("active.txt"), name).map_err(e2s)
}

/// (dir relative to Paks, file name) for every mod pak, on or off
pub fn mod_pak_files(p: &Paths) -> Vec<(String, String)> {
    let mut out = BTreeSet::new();
    for x in paks(p) {
        let root = p.paks.join(&x.dir);
        for ext in [".pak", ".ucas", ".utoc", ".sig"] {
            for f in [format!("{}{}", x.name, ext), format!("{}{}.off", x.name, ext)] {
                if root.join(&f).is_file() {
                    out.insert((x.dir.clone(), f));
                }
            }
        }
    }
    out.into_iter().collect()
}

pub fn builds(p: &Paths) -> (String, Vec<String>) {
    let (active, root) = (active_build(p), broot(p));
    let mut names: Vec<String> = list_names(&root).into_iter().filter(|d| !d.starts_with('_') && root.join(d).join("Mods").is_dir()).collect();
    names.sort();
    let mut list = vec![active.clone()];
    list.extend(names.into_iter().filter(|n| *n != active));
    (active, list)
}

pub fn builds_json(p: &Paths) -> Value {
    let (a, l) = builds(p);
    // Lua mods a put-aside build has and the live set lacks: they can be copied over
    let live: BTreeSet<String> = list_names(&p.mods).into_iter().map(|n| n.to_lowercase()).collect();
    let take: serde_json::Map<String, Value> = l.iter().filter(|n| **n != a).map(|n| {
        let m = broot(p).join(n).join("Mods");
        let v: Vec<String> = list_names(&m).into_iter().filter(|x| m.join(x).is_dir() && !SYSTEM.contains(&x.as_str()) && !live.contains(&x.to_lowercase())).collect();
        (n.clone(), json!(v))
    }).collect();
    json!({"active": a, "list": l, "take": take})
}

/// copy one Lua mod from a put-aside build into the live Mods folder and turn it on
pub fn build_take(p: &Paths, build: &str, name: &str) -> R<()> {
    let (active, list) = builds(p);
    if build == active || !list.iter().any(|n| n == build) {
        return Err(tr!("Сборка не найдена", "Build not found").into());
    }
    let name = check_name(name)?;
    let src = broot(p).join(check_name(build)?).join("Mods").join(name);
    let dst = p.mods.join(name);
    if SYSTEM.contains(&name) || !src.is_dir() {
        return Err(tr!("Мод не найден", "Mod not found").into());
    }
    if dst.exists() {
        return Err(tr!("Такой мод уже есть", "This mod is already here").into());
    }
    if let Err(e) = copytree(&src, &dst) {
        let _ = fs::remove_dir_all(&dst);
        return Err(e2s(e));
    }
    let (mut order, mut state) = read_modstxt(p)?;
    if !order.iter().any(|n| n == name) {
        order.push(name.to_string());
    }
    state.insert(name.to_string(), true);
    write_modstxt(p, &order, &state)
}

/// rename with a journal; undo() puts everything back in reverse order and removes directories the moves created
struct Moves<'a> {
    rename: &'a RenameFn,
    done: Vec<(PathBuf, PathBuf)>,
    made: Vec<PathBuf>,
}

impl Moves<'_> {
    fn mv(&mut self, a: &Path, b: &Path) -> R<()> {
        if let Some(par) = b.parent() {
            if let Some(top) = par.ancestors().take_while(|x| !x.exists()).last() {
                self.made.push(top.to_path_buf());
            }
            fs::create_dir_all(par).map_err(e2s)?;
        }
        if b.exists() {
            return Err(path_str(b));
        }
        (self.rename)(a, b).map_err(e2s)?;
        self.done.push((a.to_path_buf(), b.to_path_buf()));
        Ok(())
    }

    fn undo(&mut self) {
        for (a, b) in self.done.iter().rev() {
            let _ = fs::rename(b, a); // the real rename, never the injected one
        }
        for d in self.made.iter().rev() {
            prune(d);
        }
    }
}

fn stored(p: &Paths) -> Vec<String> {
    list_names(&broot(p))
}

/// one plain folder name; Windows ignores case and trailing dots/spaces
fn check_name(name: &str) -> R<&str> {
    if name.is_empty() || name != name.trim_matches(|c| c == ' ' || c == '.') || name.starts_with('_') || name.chars().any(|c| "<>:\"/\\|?*".contains(c) || (c as u32) < 0x20) {
        return Err(tr!("Недопустимое имя сборки", "Invalid build name").into());
    }
    Ok(name)
}

pub fn build_create(p: &Paths, name: &Value, base: &str) -> R<()> {
    let cleaned: String = py_str(name).chars().filter(|c| !"<>:\"/\\|?*".contains(*c)).collect();
    let name = check_name(cleaned.trim_matches(|c| c == ' ' || c == '.'))?;
    let low = name.to_lowercase();
    if stored(p).iter().any(|n| n.to_lowercase() == low) || active_build(p).to_lowercase() == low {
        return Err(tr!("Сборка с таким именем уже есть", "A build with this name already exists").into());
    }
    let bd = broot(p).join(name);
    fs::create_dir_all(broot(p)).map_err(e2s)?;
    fs::create_dir(&bd).map_err(e2s)?; // fails if it exists
    let r = (|| -> R<()> {
        if base == "copy" {
            copytree(&p.mods, &bd.join("Mods")).map_err(e2s)?;
            for (d, f) in mod_pak_files(p) {
                fs::create_dir_all(bd.join("paks").join(&d)).map_err(e2s)?;
                copy2(&p.paks.join(&d).join(&f), &bd.join("paks").join(&d).join(&f)).map_err(e2s)?;
            }
        } else {
            let m = bd.join("Mods");
            fs::create_dir_all(&m).map_err(e2s)?;
            let keep: Vec<String> = list_names(&p.mods).into_iter().filter(|n| SYSTEM.contains(&n.as_str()) && p.mods.join(n).is_dir()).collect();
            for n in &keep {
                copytree(&p.mods.join(n), &m.join(n)).map_err(e2s)?;
            }
            // libraries keep the state they have now (an empty build with ModdingFramework off broke every mod in it);
            // the loader is always on, LiveLua (runs any Lua from a file) always off
            let (_, now) = read_modstxt(p).unwrap_or_default();
            let on = |n: &str| n == "BPModLoaderMod" || (n != "LiveLua" && *now.get(n).unwrap_or(&false));
            let body: String = keep.iter().filter(|n| *n != "shared").map(|n| format!("{} : {}\n", n, if on(n) { 1 } else { 0 })).collect();
            fs::write(m.join("mods.txt"), body).map_err(e2s)?;
        }
        Ok(())
    })();
    if r.is_err() {
        let _ = fs::remove_dir_all(&bd); // a half-made build is never left behind
    }
    r
}

#[cfg(windows)]
pub fn stamp() -> String {
    use windows_sys::Win32::Foundation::SYSTEMTIME;
    use windows_sys::Win32::System::SystemInformation::GetLocalTime;
    let mut t: SYSTEMTIME = unsafe { std::mem::zeroed() };
    unsafe { GetLocalTime(&mut t) };
    format!("{:04}-{:02}-{:02}_{:02}-{:02}-{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond)
}

pub fn backup_saves(p: &Paths) -> R<()> {
    let sv = p.crashes.parent().map(|x| x.join("SaveGames")).unwrap_or_default();
    if !sv.is_dir() {
        return Ok(());
    }
    let root = broot(p).join("_saves");
    let base = path_str(&root.join(stamp()));
    let (mut d, mut i) = (base.clone(), 1);
    while Path::new(&d).exists() {
        i += 1;
        d = format!("{}_{}", base, i);
    }
    copytree(&sv, Path::new(&d)).map_err(e2s)?;
    // a backup the player made by hand has a `<name>.keep` file beside it: it never counts toward the 20
    let mut all: Vec<String> = list_names(&root).into_iter().filter(|n| !n.ends_with(".keep") && !root.join(format!("{}.keep", n)).exists()).collect();
    all.sort();
    let n = all.len().saturating_sub(20); // keep the 20 newest backups
    for old in &all[..n] {
        let _ = fs::remove_dir_all(root.join(old));
    }
    Ok(())
}

/// mark the newest backup as made by hand: the automatic cleanup skips it
pub fn keep_newest_backup(p: &Paths) {
    let root = broot(p).join("_saves");
    let mut all: Vec<String> = list_names(&root).into_iter().filter(|n| !n.ends_with(".keep")).collect();
    all.sort();
    if let Some(n) = all.last() { let _ = fs::write(root.join(format!("{}.keep", n)), ""); }
}

pub fn build_switch(ctx: &Ctx, p: &Paths, name: &str) -> R<()> {
    let (active, list) = builds(p);
    if !list.iter().any(|n| n == name) {
        return Err(tr!("Сборка не найдена", "Build not found").into());
    }
    if name == active {
        return Ok(());
    }
    let src = broot(p).join(name);
    if !src.join("Mods").is_dir() {
        return Err(tr!("Сборка не найдена", "Build not found").into());
    }
    let dst = broot(p).join(&active);
    if dst.join("Mods").exists() {
        return Err(tr!("В хранилище уже есть папка «{}», переключение остановлено", "The store already has a folder \"{}\", switch stopped", active));
    }
    backup_saves(p)?;
    let mut j = Moves { rename: &ctx.hooks.rename, done: vec![], made: vec![] };
    let r = (|| -> R<()> {
        j.mv(&p.mods, &dst.join("Mods"))?; // live -> store/<active>
        for (d, f) in mod_pak_files(p) {
            j.mv(&p.paks.join(&d).join(&f), &dst.join("paks").join(&d).join(&f))?;
        }
        j.mv(&src.join("Mods"), &p.mods)?; // store/<name> -> live
        let pr = src.join("paks");
        for f in walk_files(&pr) {
            let rp = f.strip_prefix(&pr).map_err(e2s)?.to_path_buf();
            j.mv(&f, &p.paks.join(rp))?;
        }
        set_active(p, name)
    })();
    if let Err(e) = r {
        j.undo();
        return Err(e);
    }
    // the switch is done; tidying up must not report it as failed
    prune(&src);
    let _ = ctx.cfg_edit(|c| {
        c.shift_remove("bisect");
        Ok(())
    });
    Ok(())
}

pub fn build_delete(p: &Paths, name: &str) -> R<()> {
    let (active, list) = builds(p);
    if !list.iter().any(|n| n == name) {
        return Err(tr!("Сборка не найдена", "Build not found").into());
    }
    if name == active {
        return Err(tr!("Нельзя удалить включённую сборку", "The active build cannot be deleted").into());
    }
    let d = broot(p).join(check_name(name)?);
    if !d.is_dir() {
        return Err(tr!("Сборка не найдена", "Build not found").into());
    }
    fs::remove_dir_all(&d).map_err(e2s)
}
