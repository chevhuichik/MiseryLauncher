// Worlds (save slots), save backups and world export/import.
// A world is <name>.sav + <name>_Auto.sav in SaveGames; the game lists worlds from SaveGameMetaData.sav
// (GVAS UE5.4, top-level array SaveGameMetaData of S_SaveMetaData {SlotName, Time, LevelName}).
// We never rewrite that file's structure: elements are cut and appended as raw bytes, only the array's
// size and count fields change, and every write is checked by parsing back.
use crate::builds::{backup_saves, broot};
use crate::core::Paths;
use crate::tr;
use crate::util::*;
use serde_json::{json, Value};
use std::fs;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};

pub const META: &str = "SaveGameMetaData.sav";
const SKIP: [&str; 2] = ["savegamemetadata", "settingssave"];
const BLOB: &str = "world_meta.bin";

pub fn saves_dir(p: &Paths) -> PathBuf {
    p.crashes.parent().map(|x| x.join("SaveGames")).unwrap_or_default()
}

// ---------- GVAS ----------
struct Rd<'a> { d: &'a [u8], o: usize }

impl<'a> Rd<'a> {
    fn take(&mut self, n: usize) -> R<&'a [u8]> {
        let e = self.o.checked_add(n).filter(|&e| e <= self.d.len()).ok_or("GVAS: unexpected end")?;
        let s = &self.d[self.o..e];
        self.o = e;
        Ok(s)
    }
    fn i32(&mut self) -> R<i32> { Ok(i32::from_le_bytes(self.take(4)?.try_into().unwrap())) }
    fn fstr(&mut self) -> R<String> {
        let n = self.i32()?;
        if n == 0 { return Ok(String::new()); }
        if n > 0 {
            let b = self.take(n as usize)?;
            return Ok(String::from_utf8_lossy(&b[..b.len() - 1]).into_owned());
        }
        let n = (n as i64).unsigned_abs() as usize; // UTF-16, length counts u16 units incl. the trailing 0
        let b = self.take(n.checked_mul(2).ok_or("GVAS: bad string")?)?;
        let u: Vec<u16> = b.chunks(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        Ok(String::from_utf16_lossy(&u[..u.len() - 1]))
    }
    /// FPropertyTypeName: a name and its parameters, recursively; returns the outer name
    fn tname(&mut self, depth: u32) -> R<String> {
        if depth > 8 { return Err("GVAS: type too deep".into()); }
        let name = self.fstr()?;
        let n = self.i32()?;
        if !(0..=16).contains(&n) { return Err("GVAS: bad type".into()); }
        for _ in 0..n { self.tname(depth + 1)?; }
        Ok(name)
    }
}

/// one property tag; None at the "None" terminator. Returns (name, type, offset of the size field, value range)
fn prop(r: &mut Rd) -> R<Option<(String, String, usize, std::ops::Range<usize>)>> {
    let name = r.fstr()?;
    if name == "None" { return Ok(None); }
    let ty = r.tname(0)?;
    let at = r.o;
    let size = r.i32()?;
    let flags = r.take(1)?[0];
    if flags & !0x08 != 0 { return Err(format!("GVAS: unsupported property flags {:#x}", flags)); }
    if size < 0 { return Err("GVAS: bad size".into()); }
    let st = r.o;
    r.take(size as usize)?;
    Ok(Some((name, ty, at, st..r.o)))
}

/// an S_SaveMetaData element: its slot name and property layout (name:type list)
fn item(d: &[u8]) -> R<(String, Vec<String>)> {
    let mut r = Rd { d, o: 0 };
    let (mut slot, mut shape) = (None, vec![]);
    while let Some((name, ty, _, v)) = prop(&mut r)? {
        if name.starts_with("SaveGameSlotNames") && ty == "StrProperty" { slot = Some(Rd { d: &d[v], o: 0 }.fstr()?); }
        shape.push(format!("{}:{}", name, ty));
    }
    if r.o != d.len() { return Err("GVAS: element has extra bytes".into()); }
    Ok((slot.ok_or("GVAS: element without SlotName")?, shape))
}

pub struct Meta { pre: Vec<u8>, size_at: usize, pub items: Vec<(String, Vec<u8>)>, post: Vec<u8> }

impl Meta {
    pub fn parse(d: &[u8]) -> R<Meta> {
        let mut r = Rd { d, o: 0 };
        if r.take(4)? != b"GVAS" { return Err("GVAS: not a save file".into()); }
        r.take(4 + 4 + 4 + 2 + 2 + 2 + 4)?;
        r.fstr()?;
        if r.i32()? != 3 { return Err("GVAS: unknown custom version format".into()); }
        let n = r.i32()?;
        if !(0..=4096).contains(&n) { return Err("GVAS: bad version list".into()); }
        r.take(n as usize * 20)?;
        r.fstr()?;
        r.take(1)?;
        let mut found = None;
        while let Some((name, ty, at, v)) = prop(&mut r)? {
            if name == "SaveGameMetaData" && ty == "ArrayProperty" { found = Some((at, v)); }
        }
        // the top level ends with "None" and four zero bytes; anything else is a format we don't know
        if d.len() - r.o != 4 || d[r.o..] != [0, 0, 0, 0] { return Err("GVAS: unexpected bytes after the properties".into()); }
        let (at, v) = found.ok_or("GVAS: no SaveGameMetaData array")?;
        let mut a = Rd { d: &d[..v.end], o: v.start };
        let cnt = a.i32()?;
        if cnt < 0 { return Err("GVAS: bad count".into()); }
        let mut items = vec![];
        for _ in 0..cnt {
            let s = a.o;
            while prop(&mut a)?.is_some() {}
            let raw = d[s..a.o].to_vec();
            items.push((item(&raw)?.0, raw));
        }
        if a.o != v.end { return Err("GVAS: array size mismatch".into()); }
        let m = Meta { pre: d[..v.start].to_vec(), size_at: at, items, post: d[v.end..].to_vec() };
        if m.build() != d { return Err("GVAS: rebuild differs from the file".into()); }
        Ok(m)
    }
    pub fn build(&self) -> Vec<u8> {
        let body: usize = self.items.iter().map(|i| i.1.len()).sum();
        let mut out = self.pre.clone();
        out[self.size_at..self.size_at + 4].copy_from_slice(&((body + 4) as i32).to_le_bytes());
        out.extend((self.items.len() as i32).to_le_bytes());
        for i in &self.items { out.extend(&i.1); }
        out.extend(&self.post);
        out
    }
    fn shape(&self) -> Option<Vec<String>> { self.items.first().and_then(|i| item(&i.1).ok()).map(|x| x.1) }
}

fn slots(w: &str) -> [String; 2] { [w.to_string(), format!("{}_Auto", w)] }
fn same(a: &str, b: &str) -> bool { a.to_lowercase() == b.to_lowercase() }

pub fn check_world(w: &str) -> R<()> {
    let bad = w.is_empty() || w.len() > 100 || w.trim() != w || w.ends_with('.') || w.chars().any(|c| c.is_control() || "\\/:*?\"<>|".contains(c))
        || SKIP.iter().any(|s| same(s, w) || same(&format!("{}_auto", s), w));
    if bad { Err(tr!("Недопустимое имя мира: {}", "Invalid world name: {}", w)) } else { Ok(()) }
}

// ---------- lists ----------
fn mtime(f: &Path) -> f64 {
    fs::metadata(f).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0.0, |d| d.as_secs_f64())
}

pub fn worlds(p: &Paths) -> Vec<Value> {
    let sv = saves_dir(p);
    let meta: Vec<String> = fs::read(sv.join(META)).ok().and_then(|d| Meta::parse(&d).ok()).map(|m| m.items.into_iter().map(|i| i.0).collect()).unwrap_or_default();
    let mut names: Vec<String> = list_names(&sv).into_iter().filter_map(|f| f.strip_suffix(".sav").map(String::from))
        .map(|n| n.strip_suffix("_Auto").map(String::from).unwrap_or(n)).filter(|n| check_world(n).is_ok()).collect();
    names.sort_by_key(|n| n.to_lowercase());
    names.dedup();
    let mut out: Vec<Value> = names.into_iter().map(|w| {
        let files: Vec<PathBuf> = slots(&w).iter().map(|s| sv.join(format!("{}.sav", s))).filter(|f| f.is_file()).collect();
        let size: u64 = files.iter().filter_map(|f| fs::metadata(f).ok()).map(|m| m.len()).sum();
        let time = files.iter().map(|f| mtime(f)).fold(0.0, f64::max);
        json!({"name": w, "size": size, "time": time, "auto": sv.join(format!("{}_Auto.sav", w)).is_file(), "listed": meta.iter().any(|m| slots(&w).iter().any(|s| s == m))})
    }).collect();
    out.sort_by(|a, b| b["time"].as_f64().partial_cmp(&a["time"].as_f64()).unwrap_or(std::cmp::Ordering::Equal));
    out
}

pub fn backups(p: &Paths) -> Vec<Value> {
    let root = broot(p).join("_saves");
    let mut l = list_names(&root);
    l.sort();
    l.reverse();
    l.into_iter().filter(|n| root.join(n).is_dir()).map(|n| {
        let fl = walk_files(&root.join(&n));
        let w = fl.iter().filter(|f| { let s = f.file_name().unwrap().to_string_lossy().to_lowercase(); s.ends_with(".sav") && !s.ends_with("_auto.sav") && !SKIP.iter().any(|k| s.starts_with(k)) }).count();
        json!({"name": n, "time": mtime(&root.join(&n)), "files": fl.len(), "worlds": w, "size": fl.iter().filter_map(|f| fs::metadata(f).ok()).map(|m| m.len()).sum::<u64>()})
    }).collect()
}

fn backup_dir(p: &Paths, name: &str) -> R<PathBuf> {
    let root = broot(p).join("_saves");
    if name.is_empty() || name.contains(['/', '\\']) || name.starts_with('.') || !list_names(&root).iter().any(|n| n == name) || !root.join(name).is_dir() {
        return Err(tr!("Копия не найдена", "Backup not found").into());
    }
    Ok(root.join(name))
}

pub fn backup_delete(p: &Paths, name: &str) -> R<()> {
    let d = backup_dir(p, name)?;
    let _ = fs::remove_file(format!("{}.keep", d.display()));
    fs::remove_dir_all(d).map_err(e2s)
}

/// SaveGames becomes exactly the chosen backup; a fresh backup of the current state is made first
pub fn restore(p: &Paths, name: &str) -> R<()> {
    let src = backup_dir(p, name)?;
    let sv = saves_dir(p);
    let parent = sv.parent().ok_or_else(|| tr!("нет папки SaveGames", "no SaveGames folder"))?;
    // staged beside SaveGames first: backup_saves prunes old copies and may delete the one being restored
    let stage = parent.join("SaveGames.restore_tmp");
    let old = parent.join("SaveGames.restore_old");
    // an earlier restore that died between the two renames left the only copy in restore_old: put it back first
    if !sv.exists() && old.exists() { fs::rename(&old, &sv).map_err(e2s)?; }
    if old.exists() { return Err(tr!("Осталась папка {} от прошлого восстановления: проверь её и убери вручную", "A folder {} is left from an earlier restore: check it and remove it by hand", path_str(&old))); }
    if stage.exists() { fs::remove_dir_all(&stage).map_err(e2s)?; }
    copytree(&src, &stage).map_err(e2s)?;
    backup_saves(p)?;
    if sv.exists() { fs::rename(&sv, &old).map_err(e2s)?; }
    if let Err(e) = fs::rename(&stage, &sv) {
        if old.exists() { let _ = fs::rename(&old, &sv); }
        return Err(e2s(e));
    }
    let _ = fs::remove_dir_all(&old);
    Ok(())
}

// ---------- export / import ----------
fn tar() -> PathBuf {
    std::env::var("SystemRoot").map(|r| PathBuf::from(r).join("System32").join("tar.exe")).unwrap_or_else(|_| "tar".into())
}

/// tar.exe -a picks the format from the suffix, so the target always ends in .zip
pub fn zip_path(dest: &str) -> PathBuf {
    let d = PathBuf::from(dest);
    if d.extension().map_or(false, |e| e.eq_ignore_ascii_case("zip")) { d } else { PathBuf::from(format!("{}.zip", dest)) }
}

pub fn make_zip(dest: &Path, base: &Path, items: &[String]) -> R<()> {
    if items.is_empty() { return Err(tr!("Нечего упаковывать", "Nothing to pack").into()); }
    // tar.exe reads its arguments in the ANSI code page: only ASCII names go on its command line,
    // the folder is the working dir and the zip is moved to dest afterwards
    let tmp = base.join("_out.zip");
    let _ = fs::remove_file(&tmp);
    let out = std::process::Command::new(tar()).current_dir(base).args(["-a", "-c", "-f", "_out.zip"]).args(items).creation_flags(0x0800_0000).output().map_err(e2s)?;
    if !out.status.success() || !tmp.is_file() { return Err(tr!("Не удалось создать архив: {}", "Could not create the archive: {}", String::from_utf8_lossy(&out.stderr).trim())); }
    let _ = fs::remove_file(dest);
    if fs::rename(&tmp, dest).is_err() { fs::copy(&tmp, dest).map_err(e2s)?; let _ = fs::remove_file(&tmp); }
    Ok(())
}

fn tmp_dir(tag: &str) -> R<PathBuf> {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let d = std::env::temp_dir().join(format!("misery_{}_{}_{}", tag, std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::SeqCst)));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).map_err(e2s)?;
    Ok(d)
}

fn read_meta(sv: &Path) -> R<Meta> {
    let d = fs::read(sv.join(META)).map_err(|_| tr!("Нет SaveGameMetaData.sav: запусти игру хотя бы раз", "No SaveGameMetaData.sav: start the game once first").to_string())?;
    Meta::parse(&d)
}

pub fn export(p: &Paths, w: &str, dest: &str) -> R<String> {
    check_world(w)?;
    let sv = saves_dir(p);
    if !sv.join(format!("{}.sav", w)).is_file() && !sv.join(format!("{}_Auto.sav", w)).is_file() { return Err(tr!("Мир не найден", "World not found").into()); }
    let m = read_meta(&sv)?;
    let mut blob = vec![];
    for (s, raw) in m.items.iter().filter(|i| slots(w).contains(&i.0)) {
        let _ = s;
        blob.extend((raw.len() as u32).to_le_bytes());
        blob.extend(raw);
    }
    if blob.is_empty() { return Err(tr!("Мира нет в списке игры (SaveGameMetaData)", "The world is not in the game's list (SaveGameMetaData)").into()); }
    let st = tmp_dir("wexp")?;
    let r = (|| -> R<String> {
        let mut items = vec![BLOB.to_string()];
        fs::write(st.join(BLOB), &blob).map_err(e2s)?;
        for s in slots(w) {
            let (f, inner) = (format!("{}.sav", s), if s == w { "world.sav" } else { "world_Auto.sav" });
            if sv.join(&f).is_file() { copy2(&sv.join(&f), &st.join(inner)).map_err(e2s)?; items.push(inner.into()); }
        }
        let z = zip_path(dest);
        make_zip(&z, &st, &items)?;
        Ok(path_str(&z))
    })();
    let _ = fs::remove_dir_all(&st);
    r
}

struct Pkg { world: String, files: Vec<(String, PathBuf)>, items: Vec<(String, Vec<u8>)> }

/// unpack a friend's zip (untrusted) and check it: one world, only <w>.sav / <w>_Auto.sav at the top, valid metadata
fn open_pkg(zip: &Path, x: &Path) -> R<Pkg> {
    // copied in under an ASCII name, see make_zip
    fs::copy(zip, x.join("in.zip")).map_err(e2s)?;
    fs::create_dir_all(x.join("x")).map_err(e2s)?;
    let ok = std::process::Command::new(tar()).current_dir(x).args(["-xf", "in.zip", "-C", "x"]).creation_flags(0x0800_0000).status().map(|s| s.success()).unwrap_or(false);
    if !ok { return Err(tr!("Не удалось распаковать архив", "Could not unpack the archive").into()); }
    let x = x.join("x");
    let bad = || tr!("Это не архив мира из лаунчера", "This is not a world archive from the launcher").to_string();
    let blob = fs::read(x.join(BLOB)).map_err(|_| bad())?;
    let mut items = vec![];
    let mut r = Rd { d: &blob, o: 0 };
    while r.o < blob.len() {
        let n = u32::from_le_bytes(r.take(4)?.try_into().unwrap()) as usize;
        let raw = r.take(n)?.to_vec();
        items.push((item(&raw)?.0, raw));
    }
    let world = items.iter().map(|i| i.0.clone()).find(|s| !s.ends_with("_Auto")).or_else(|| items.first().map(|i| i.0.trim_end_matches("_Auto").to_string())).ok_or_else(bad)?;
    check_world(&world)?;
    // every entry must belong to this one world, each slot once
    if items.len() > 2 || items.iter().any(|i| !slots(&world).contains(&i.0)) || (items.len() == 2 && items[0].0 == items[1].0) {
        return Err(tr!("В архиве записи другого мира", "The archive has entries of another world").into());
    }
    // only regular files at the top level; folders and other names are ignored
    let mut files = vec![];
    for e in fs::read_dir(&x).map_err(e2s)?.flatten() {
        if !e.file_type().map_err(e2s)?.is_file() { continue; }
        let n = e.file_name().to_string_lossy().into_owned();
        let auto = same(&n, "world_Auto.sav") || same(&n, &format!("{}_Auto.sav", world));
        if !(auto || same(&n, "world.sav") || same(&n, &format!("{}.sav", world))) { continue; }
        let to = format!("{}{}.sav", world, if auto { "_Auto" } else { "" });
        if files.iter().any(|f: &(String, PathBuf)| f.0 == to) { return Err(bad()); }
        files.push((to, e.path()));
    }
    // a file must have its own list entry, or the game would not show it
    if files.is_empty() || files.iter().any(|f| !items.iter().any(|i| format!("{}.sav", i.0) == f.0)) { return Err(bad()); }
    Ok(Pkg { world, files, items })
}

/// import a world zip. Without replace, a name clash returns {"exists": name} and nothing is written.
pub fn import(p: &Paths, zip: &str, replace: bool) -> R<Value> {
    let x = tmp_dir("wimp")?;
    let r = import_in(p, Path::new(zip), &x, replace);
    let _ = fs::remove_dir_all(&x);
    r
}

fn import_in(p: &Paths, zip: &Path, x: &Path, replace: bool) -> R<Value> {
    let pkg = open_pkg(zip, x)?;
    let sv = saves_dir(p);
    let mut m = read_meta(&sv)?;
    if let Some(shape) = m.shape() {
        if pkg.items.iter().any(|i| item(&i.1).map(|x| x.1 != shape).unwrap_or(true)) {
            return Err(tr!("Мир из другой версии игры: формат записи не совпадает", "The world is from another game version: the record format differs").into());
        }
    }
    let sl = slots(&pkg.world);
    let clash = list_names(&sv).iter().any(|f| sl.iter().any(|s| same(f, &format!("{}.sav", s)))) || m.items.iter().any(|i| sl.iter().any(|s| same(&i.0, s)));
    if clash && !replace { return Ok(json!({"exists": pkg.world})); }
    backup_saves(p)?;
    let meta_before = fs::read(sv.join(META)).map_err(e2s)?;
    // .sav files first (temp + rename), the list last; any failure puts the old files back
    let mut done: Vec<(PathBuf, Option<PathBuf>)> = vec![];
    let res = (|| -> R<()> {
        // a replaced world loses its old autosave too when the archive has none, else the two would mix
        for s in &sl {
            let n = format!("{}.sav", s);
            if pkg.files.iter().any(|f| f.0 == n) { continue; }
            if let Some(f) = list_names(&sv).into_iter().find(|f| same(f, &n)) {
                let k = sv.join(format!("{}.import_old", f));
                fs::rename(sv.join(&f), &k).map_err(e2s)?;
                done.push((sv.join(&f), Some(k)));
            }
        }
        for (n, src) in &pkg.files {
            let dst = sv.join(n);
            let tmp = sv.join(format!("{}.import_tmp", n));
            copy2(src, &tmp).map_err(e2s)?;
            let keep = if dst.exists() {
                let k = sv.join(format!("{}.import_old", n));
                if let Err(e) = fs::rename(&dst, &k) { let _ = fs::remove_file(&tmp); return Err(e2s(e)); }
                Some(k)
            } else { None };
            done.push((dst.clone(), keep));
            if let Err(e) = fs::rename(&tmp, &dst) { let _ = fs::remove_file(&tmp); return Err(e2s(e)); }
        }
        m.items.retain(|i| !sl.iter().any(|s| same(&i.0, s)));
        m.items.extend(pkg.items.iter().cloned());
        let data = m.build();
        let back = Meta::parse(&data)?;
        if !sl.iter().all(|s| !pkg.items.iter().any(|i| &i.0 == s) || back.items.iter().any(|i| &i.0 == s)) { return Err("GVAS: check failed".into()); }
        let tmp = sv.join(format!("{}.import_tmp", META));
        fs::write(&tmp, &data).map_err(e2s)?;
        fs::rename(&tmp, sv.join(META)).map_err(e2s)?;
        Meta::parse(&fs::read(sv.join(META)).map_err(e2s)?)?;
        Ok(())
    })();
    match res {
        Ok(()) => { for (_, k) in done { if let Some(k) = k { let _ = fs::remove_file(k); } } Ok(json!({"world": pkg.world})) }
        Err(e) => {
            for (dst, k) in done.into_iter().rev() { let _ = fs::remove_file(&dst); if let Some(k) = k { let _ = fs::rename(k, &dst); } }
            let _ = fs::write(sv.join(META), &meta_before);
            let _ = fs::remove_file(sv.join(format!("{}.import_tmp", META)));
            Err(e)
        }
    }
}
