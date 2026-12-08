// Mod install. A pak goes to Paks/~mods (or LogicMods); an archive (zip/7z, unpacked with Windows tar) is searched
// for UE4SS mod folders. Replaced files move to MiseryBuilds/_replaced/<time>/ with a manifest.json for undo().
// An update keeps the user's values for settings that still exist.
use crate::builds::{broot, stamp};
use crate::core::*;
use crate::tr;
use crate::util::*;
use regex::Regex;
use serde_json::{json, Map, Value};
use std::fs;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};

const PAK: [&str; 3] = ["pak", "utoc", "ucas"];
const KEEP: usize = 20;

fn ext(f: &Path) -> String {
    f.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
}

fn stem(f: &Path) -> String {
    f.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
}

/// "Foo_v1.2_P" and "Foo-2.0_P" both give "foo_p": version tags dropped, so a new version finds the old one
pub fn pak_key(stem: &str) -> String {
    let re = Regex::new(r"(?i)[ _\-.]?v\d+(?:[._]\d+)*|[ _\-]\d+(?:[._]\d+)+").unwrap();
    re.replace_all(stem, "").to_lowercase()
}

fn new_root(p: &Paths, base: &str) -> (PathBuf, String) {
    let d = broot(p).join("_replaced");
    let mut st = base.to_string();
    let mut i = 2;
    while d.join(&st).exists() {
        st = format!("{}_{}", base, i);
        i += 1;
    }
    (d.join(&st), st)
}

struct Tx<'a> {
    p: &'a Paths,
    root: PathBuf,
    added: Vec<String>,
    backed: Vec<String>,
}

impl Tx<'_> {
    fn rel(&self, f: &Path) -> String {
        f.strip_prefix(&self.p.game).unwrap_or(f).to_string_lossy().replace('\\', "/")
    }
    fn move_away(&mut self, dst: &Path) -> R<()> {
        let r = self.rel(dst);
        let b = self.root.join(&r);
        fs::create_dir_all(b.parent().unwrap()).map_err(e2s)?;
        fs::rename(dst, &b).map_err(e2s)?;
        self.backed.push(r);
        Ok(())
    }
    fn put(&mut self, src: &Path, dst: &Path) -> R<()> {
        if dst.exists() {
            self.move_away(dst)?;
        }
        if src.is_dir() { copytree(src, dst) } else { fs::create_dir_all(dst.parent().unwrap()).and_then(|_| copy2(src, dst)) }.map_err(e2s)?;
        self.added.push(self.rel(dst));
        Ok(())
    }
    /// a pak: also moves older versions of it (same pak_key, other stem) out of the folder
    fn put_pak(&mut self, src: &Path, dir: &Path) -> R<()> {
        let (s, key) = (stem(src), pak_key(&stem(src)));
        for f in fs::read_dir(dir).map(|r| r.flatten().map(|e| e.path()).collect::<Vec<_>>()).unwrap_or_default() {
            // (not a pak this same install just added: Foo_0_1_P and Foo_0_2_P of one archive have the same key)
            if f.is_file() && PAK.contains(&ext(&f).as_str()) && stem(&f) != s && pak_key(&stem(&f)) == key && !self.added.contains(&self.rel(&f)) {
                self.move_away(&f)?;
            }
        }
        self.put(src, &dir.join(src.file_name().unwrap()))
    }
}

pub fn install(p: &Paths, name: &str, data: &[u8], keep: bool) -> R<(Vec<String>, String)> {
    let name = Path::new(name).file_name().map(|n| n.to_string_lossy().into_owned()).filter(|n| !n.is_empty()).ok_or(tr!("нет имени файла", "no file name"))?;
    let (root, st) = new_root(p, &stamp());
    let mut tx = Tx { p, root, added: vec![], backed: vec![] };
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let tmp = std::env::temp_dir().join(format!("misery_install_{}_{}_{}", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::SeqCst), st));
    fs::create_dir_all(&tmp).map_err(e2s)?;
    let res = run(&mut tx, &name, data, &tmp, keep);
    let _ = fs::remove_dir_all(&tmp);
    if !tx.added.is_empty() || !tx.backed.is_empty() {
        fs::create_dir_all(&tx.root).map_err(e2s)?;
        fs::write(tx.root.join("manifest.json"), json!({"file": name, "added": tx.added, "backed": tx.backed}).to_string()).map_err(e2s)?;
    }
    // a failed install must not stay half applied
    if res.is_err() && root_has_manifest(p, &st) { let _ = undo(p, &st); }
    prune(p);
    res.map(|d| (d, st))
}

fn run(tx: &mut Tx, name: &str, data: &[u8], tmp: &Path, keep: bool) -> R<Vec<String>> {
    let p = tx.p;
    let file = tmp.join(name);
    fs::write(&file, data).map_err(e2s)?;
    if PAK.contains(&ext(&file).as_str()) {
        tx.put_pak(&file, &p.paks.join("~mods"))?;
        return Ok(vec![tr!("пак {}", "pak {}", name)]);
    }
    let x = tmp.join("x");
    fs::create_dir_all(&x).map_err(e2s)?;
    let tar = std::env::var("SystemRoot").map(|r| PathBuf::from(r).join("System32").join("tar.exe")).unwrap_or_else(|_| "tar".into());
    // tar takes ANSI arguments: relative ASCII names, so a non-ANSI file or user name does not break it
    fs::rename(&file, tmp.join("in.zip")).map_err(e2s)?;
    let ok = std::process::Command::new(tar).current_dir(tmp).args(["-xf", "in.zip", "-C", "x"]).creation_flags(0x0800_0000).status().map(|s| s.success()).unwrap_or(false);
    if !ok {
        return Err(tr!("не удалось распаковать {} (нужен zip, 7z, pak)", "could not unpack {} (zip, 7z or pak expected)", name));
    }
    let files = walk_files(&x);
    let mut mods: Vec<PathBuf> = files.iter().filter_map(|f| {
        let s = f.strip_prefix(&x).ok()?.to_string_lossy().replace('\\', "/").to_lowercase();
        (s.ends_with("scripts/main.lua") || s.ends_with("dlls/main.dll")).then(|| f.parent()?.parent().map(Path::to_path_buf)).flatten()
    }).collect();
    mods.sort();
    mods.dedup();
    let mut done = vec![];
    let (mut order, mut state) = read_modstxt(p)?;
    for d in &mods {
        // a mod packed without its own folder takes the archive's name
        let n = if d == &x { stem(Path::new(name)) } else { d.file_name().unwrap().to_string_lossy().into_owned() };
        let old: Map<String, Value> = if !keep { Map::new() } else { read_config(p, &n).ok().map(|c| c["fields"].as_array().into_iter().flatten()
            .filter_map(|f| Some((f["key"].as_str()?.to_string(), f["value"].clone()))).collect()).unwrap_or_default() };
        // stock UE4SS mods (bundled with UE4SS in a zip) keep the player's folder and state; LiveLua is never added (a zip with one mod is that mod's own update)
        if SYSTEM.contains(&n.as_str()) && (n == "LiveLua" || (mods.len() > 1 && p.mods.join(&n).exists())) {
            done.push(tr!("пропущен системный мод {}", "skipped system mod {}", n));
            continue;
        }
        tx.put(d, &p.mods.join(&n))?;
        // an archive shipping only config.default.ini: make config.ini from it, else the old values landed in the default
        let md = p.mods.join(&n);
        if keep && !old.is_empty() && !md.join("config.ini").exists() && md.join("config.default.ini").is_file() {
            let _ = fs::copy(md.join("config.default.ini"), md.join("config.ini"));
        }
        // only keys the new version still has are written; the new file's own extra keys keep their defaults
        let kept = !old.is_empty() && find_cfg(p, &n).is_some() && write_config(p, &n, &old).is_ok();
        // files of the old folder that the new archive lacks (run-time config, key.txt, data) come back
        let old_dir = tx.root.join(tx.rel(&md));
        for f in walk_files(&old_dir) {
            let dst = md.join(f.strip_prefix(&old_dir).unwrap_or(&f));
            // only settings and data come back: old code (dll, lua, pak) or enabled.txt would run next to the new version
            let code = matches!(ext_of(&f).as_str(), ".dll" | ".lua" | ".pak" | ".utoc" | ".ucas" | ".exe" | ".pdb")
                || f.file_name().map_or(false, |n| n.eq_ignore_ascii_case("enabled.txt"))
                || (!keep && f.file_name().map_or(false, |n| n.eq_ignore_ascii_case("config.ini"))); // "From the archive": old settings stay out
            if !code && !dst.exists() { let _ = fs::create_dir_all(dst.parent().unwrap()).and_then(|_| copy2(&f, &dst)); }
        }
        if !order.contains(&n) { order.push(n.clone()); }
        state.entry(n.clone()).or_insert(true); // an update keeps a mod the player switched off
        done.push(tr!("мод {}{}", "mod {}{}", n, if kept { tr!(" (настройки сохранены)", " (settings kept)") } else { "" }));
    }
    if !mods.is_empty() { write_modstxt(p, &order, &state)?; }
    // Mods/shared libs: file by file, the folder also holds other mods' libs
    for f in files.iter().filter(|f| !mods.iter().any(|d| f.starts_with(d))) {
        let s = f.strip_prefix(&x).map(|r| r.to_string_lossy().replace('\\', "/")).unwrap_or_default();
        let ls = s.to_lowercase();
        // a hand-made zip: `ModA/` next to a top-level `shared/`
        let at = ls.find("mods/shared/").map(|i| i + "mods/shared/".len()).or_else(|| (!mods.is_empty() && ls.starts_with("shared/")).then(|| "shared/".len()));
        if let Some(i) = at {
            let rel = &s[i..];
            if rel.is_empty() { continue; }
            tx.put(f, &p.mods.join("shared").join(rel))?;
            done.push(tr!("библиотека {}", "library {}", rel));
        }
    }
    for f in files.iter().filter(|f| PAK.contains(&ext(f).as_str()) && !mods.iter().any(|d| f.starts_with(d))) {
        let logic = f.to_string_lossy().to_lowercase().contains("logicmods");
        tx.put_pak(f, &p.paks.join(if logic { "LogicMods" } else { "~mods" }))?;
        done.push(tr!("пак {}", "pak {}", f.file_name().unwrap().to_string_lossy()));
    }
    if done.is_empty() { Err(tr!("в {} нет ни UE4SS-мода, ни pak-файла", "{} has neither a UE4SS mod nor a pak file", name)) } else { Ok(done) }
}

/// pack mods into a zip that install() takes back: Mods/<name>, Mods/shared, Paks/~mods, Paks/LogicMods.
/// mods = [{kind, dir, name}]; returns the zip path
pub fn pack(p: &Paths, mods: &[Value], dest: &str) -> R<String> {
    let st = std::env::temp_dir().join(format!("misery_pack_{}_{}", std::process::id(), stamp()));
    let _ = fs::remove_dir_all(&st);
    let r = (|| -> R<String> {
        let mut lua = false;
        for m in mods {
            let (kind, dir, name) = (m["kind"].as_str().unwrap_or(""), m["dir"].as_str().unwrap_or(""), m["name"].as_str().unwrap_or(""));
            if name.is_empty() || Path::new(name).file_name().map(|f| f.to_string_lossy() != name).unwrap_or(true) || name == "shared" {
                return Err(tr!("Недопустимое имя мода: {}", "Invalid mod name: {}", name));
            }
            if kind == "pak" {
                if ![".", "~mods", "LogicMods"].contains(&dir) { return Err(tr!("Недопустимая папка пака: {}", "Invalid pak folder: {}", dir)); }
                let to = st.join("Paks").join(if dir == "LogicMods" { "LogicMods" } else { "~mods" });
                let mut any = false;
                for e in PAK {
                    for f in [format!("{}.{}", name, e), format!("{}.{}.off", name, e)] {
                        let src = p.paks.join(dir).join(&f);
                        if src.is_file() {
                            fs::create_dir_all(&to).map_err(e2s)?;
                            copy2(&src, &to.join(format!("{}.{}", name, e))).map_err(e2s)?;
                            any = true;
                        }
                    }
                }
                if !any { return Err(tr!("Пак не найден: {}", "Pak not found: {}", name)); }
            } else {
                let src = p.mods.join(name);
                if !src.is_dir() { return Err(tr!("Мод не найден: {}", "Mod not found: {}", name)); }
                copytree(&src, &st.join("Mods").join(name)).map_err(e2s)?;
                let _ = fs::remove_file(st.join("Mods").join(name).join("enabled.txt")); // the friend's launcher decides that
                lua = true;
            }
        }
        if lua && p.mods.join("shared").is_dir() { copytree(&p.mods.join("shared"), &st.join("Mods").join("shared")).map_err(e2s)?; }
        let items: Vec<String> = ["Mods", "Paks"].iter().filter(|d| st.join(d).is_dir()).map(|d| d.to_string()).collect();
        let z = crate::worlds::zip_path(dest);
        crate::worlds::make_zip(&z, &st, &items)?;
        Ok(path_str(&z))
    })();
    let _ = fs::remove_dir_all(&st);
    r
}

/// put back what an install replaced and move away what it added (to a new _replaced entry, nothing is deleted)
pub fn undo(p: &Paths, st: &str) -> R<()> {
    if st.is_empty() || st.contains(['/', '\\', '.']) {
        return Err(tr!("недопустимое имя установки", "invalid install name").into());
    }
    let root = broot(p).join("_replaced").join(st);
    let text = fs::read_to_string(root.join("manifest.json")).map_err(|_| tr!("эту установку уже откатили или её копия удалена", "this install was already undone or its backup is gone").to_string())?;
    let m: Value = serde_json::from_str(&text).map_err(e2s)?;
    let list = |k: &str| m[k].as_array().into_iter().flatten().filter_map(|v| v.as_str().map(String::from)).collect::<Vec<_>>();
    let (r2, _) = new_root(p, &format!("{}_undo", stamp()));
    let mut tx = Tx { p, root: r2, added: vec![], backed: vec![] };
    for r in list("added") {
        let f = p.game.join(&r);
        if f.exists() { tx.move_away(&f)?; }
    }
    for r in list("backed") {
        let (b, f) = (root.join(&r), p.game.join(&r));
        if b.exists() && !f.exists() {
            fs::create_dir_all(f.parent().unwrap()).map_err(e2s)?;
            fs::rename(&b, &f).map_err(e2s)?;
        }
    }
    fs::remove_file(root.join("manifest.json")).map_err(e2s) // undone: can't be undone twice
}

fn root_has_manifest(p: &Paths, st: &str) -> bool { broot(p).join("_replaced").join(st).join("manifest.json").is_file() }

fn prune(p: &Paths) {
    let d = broot(p).join("_replaced");
    let mut v: Vec<PathBuf> = fs::read_dir(&d).map(|r| r.flatten().map(|e| e.path()).filter(|x| x.is_dir()).collect()).unwrap_or_default();
    v.sort();
    let n = v.len().saturating_sub(KEEP);
    for x in &v[..n] {
        let _ = fs::remove_dir_all(x);
    }
}
