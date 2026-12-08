// Safety scenarios on temp dirs only: a fake game, a fake LOCALAPPDATA, a fake settings file.
use crate::builds::*;
use crate::core::*;
use crate::diag::*;
use crate::util::*;
use serde_json::{json, Map, Value};
use std::collections::hash_map::DefaultHasher;
use std::fs;
use std::hash::{Hash, Hasher};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tempfile::TempDir;

struct Fx {
    _t: TempDir,
    root: std::path::PathBuf,
    p: Paths,
    ctx: Ctx,
}

fn put(p: &Path, text: &str) {
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, text).unwrap();
}

fn fx() -> Fx {
    let t = tempfile::tempdir().unwrap();
    let root = t.path().to_path_buf();
    let (game, local) = (root.join("game"), root.join("local"));
    let p = Paths::new(&game, &local);
    put(&p.modstxt, "BPModLoaderMod : 1\nModA : 1\nModB : 1\nModC : 1\n");
    put(&p.mods.join("BPModLoaderMod/Scripts/main.lua"), "-- loader");
    put(&p.mods.join("shared/lib.lua"), "-- lib");
    for m in ["ModA", "ModB", "ModC"] {
        put(&p.mods.join(m).join("Scripts/main.lua"), &format!("print('{}')", m));
        put(&p.mods.join(m).join("data.bin"), m);
    }
    put(&p.mods.join("ModA/config.ini"), "[x]\nk=1\n");
    put(&p.paks.join("MISERY-Windows.pak"), "game");
    put(&p.paks.join("global.utoc"), "game");
    for f in ["Alpha_P.pak", "Alpha_P.ucas", "Alpha_P.utoc"] {
        put(&p.paks.join(f), f);
    }
    put(&p.paks.join("~mods/Beta_P.pak"), "beta");
    put(&p.paks.join("~mods/Off_P.pak.off"), "off");
    put(&p.paks.join("LogicMods/Gamma_P.pak"), "gamma");
    put(&p.paks.join("LogicMods/Gamma_P.sig"), "sig");
    put(&local.join("MISERY/Saved/SaveGames/slot1.sav"), "save");
    let cfg = root.join("appdata/settings.json");
    put(&cfg, &json!({"game": path_str(&game)}).to_string());
    let hooks = Hooks {
        rename: Box::new(|a, b| fs::rename(a, b)),
        launch: Box::new(|| Ok(())),
        proc: Box::new(|| Proc::None),
        running: Box::new(|| false),
        kill: Box::new(|| {}),
        judge: Box::new(|_, _, _| Judge { crash: false, errors: vec![] }),
    };
    let mut ctx = Ctx::new(cfg, local, hooks);
    ctx.tick = Duration::from_millis(1);
    ctx.pause = Duration::from_millis(1);
    Fx { _t: t, root, p, ctx }
}

/// structure + content hash of a tree; MiseryBuilds/_saves (the save backups a switch makes on purpose) is skipped
fn tree(d: &Path, out: &mut Vec<String>, base: &Path) {
    let mut names: Vec<_> = fs::read_dir(d).unwrap().flatten().collect();
    names.sort_by_key(|e| e.file_name());
    for e in names {
        let p = e.path();
        let r = rel(&p, base);
        if r.ends_with("_saves") {
            continue;
        }
        if p.is_dir() {
            out.push(format!("D {}", r));
            tree(&p, out, base);
        } else {
            let mut h = DefaultHasher::new();
            fs::read(&p).unwrap().hash(&mut h);
            out.push(format!("F {} {:x}", r, h.finish()));
        }
    }
}

fn snap(f: &Fx) -> Vec<String> {
    let mut v = vec![];
    tree(&f.root.join("game"), &mut v, &f.root);
    tree(&f.root.join("local"), &mut v, &f.root);
    v
}

fn with_build(base: &str) -> Fx {
    let f = fx();
    set_active(&f.p, "Main").unwrap();
    build_create(&f.p, &json!("Alt"), base).unwrap();
    f
}

#[test]
fn build_switch_failure_at_every_move_restores_tree() {
    for base in ["clean", "copy"] {
        // count the moves of a successful switch
        let mut f = with_build(base);
        let n = Arc::new(AtomicUsize::new(0));
        let n2 = n.clone();
        f.ctx.hooks.rename = Box::new(move |a, b| {
            n2.fetch_add(1, Ordering::SeqCst);
            fs::rename(a, b)
        });
        build_switch(&f.ctx, &f.p, "Alt").unwrap();
        let total = n.load(Ordering::SeqCst);
        assert!(total >= 9, "{} moves for {}", total, base);
        for k in 1..=total {
            let mut f = with_build(base);
            let before = snap(&f);
            let c = Arc::new(AtomicUsize::new(0));
            f.ctx.hooks.rename = Box::new(move |a, b| {
                if c.fetch_add(1, Ordering::SeqCst) + 1 == k {
                    Err(std::io::Error::other("injected failure"))
                } else {
                    fs::rename(a, b)
                }
            });
            let e = build_switch(&f.ctx, &f.p, "Alt").unwrap_err();
            assert!(e.contains("injected"), "{}", e);
            assert_eq!(snap(&f), before, "tree changed after a failure at move {} ({})", k, base);
            assert_eq!(active_build(&f.p), "Main");
        }
    }
}

#[test]
fn build_round_trip_restores_every_byte() {
    for base in ["clean", "copy"] {
        let f = with_build(base);
        let before = snap(&f);
        build_switch(&f.ctx, &f.p, "Alt").unwrap();
        assert_eq!(active_build(&f.p), "Alt");
        if base == "clean" {
            assert!(!f.p.mods.join("ModA").exists());
            assert!(paks(&f.p).is_empty());
        }
        assert_ne!(snap(&f), before);
        build_switch(&f.ctx, &f.p, "Main").unwrap();
        assert_eq!(active_build(&f.p), "Main");
        assert_eq!(snap(&f), before, "round trip changed bytes ({})", base);
        // the save backup that each switch makes on purpose
        let bk = fs::read_dir(broot(&f.p).join("_saves")).unwrap().count();
        assert!(bk >= 1);
    }
}

#[test]
fn build_take_copies_one_mod() {
    let f = with_build("clean");
    put(&broot(&f.p).join("Other/Mods/Extra/Scripts/main.lua"), "x");
    assert_eq!(crate::builds::builds_json(&f.p)["take"]["Other"], json!(["Extra"]));
    crate::builds::build_take(&f.p, "Other", "Extra").unwrap();
    assert!(f.p.mods.join("Extra/Scripts/main.lua").is_file());
    assert!(broot(&f.p).join("Other/Mods/Extra").is_dir(), "source kept");
    assert_eq!(read_modstxt(&f.p).unwrap().1.get("Extra"), Some(&true));
    assert!(crate::builds::build_take(&f.p, "Other", "Extra").is_err());
    assert!(crate::builds::build_take(&f.p, "Other", "..").is_err());
    assert!(crate::builds::build_take(&f.p, "Main", "Extra").is_err());
}

#[test]
fn build_names_are_validated() {
    let f = with_build("clean");
    put(&broot(&f.p).join("_saves/x/slot.sav"), "keep");
    build_create(&f.p, &json!("Beta"), "clean").unwrap();
    let before = snap(&f);
    let e = build_create(&f.p, &json!("beta"), "copy").unwrap_err();
    assert_eq!(e, "Сборка с таким именем уже есть");
    assert!(build_create(&f.p, &json!("main"), "copy").is_err()); // clashes with the active build too
    assert!(f.p.game.join("MiseryBuilds/Beta/Mods").is_dir());
    for bad in ["", "..", "_x", " . "] {
        assert_eq!(build_create(&f.p, &json!(bad), "clean").unwrap_err(), "Недопустимое имя сборки", "{:?}", bad);
    }
    assert_eq!(snap(&f), before);
    for bad in ["", "..", "_saves", "Main", "nope"] {
        assert!(build_delete(&f.p, bad).is_err(), "{:?}", bad);
    }
    assert_eq!(snap(&f), before, "a refused delete touched the tree");
    assert_eq!(fs::read_to_string(broot(&f.p).join("_saves/x/slot.sav")).unwrap(), "keep");
    build_delete(&f.p, "Beta").unwrap();
    assert!(!f.p.game.join("MiseryBuilds/Beta").exists());
    assert!(f.p.game.join("MiseryBuilds/Alt/Mods").is_dir());
}

fn pak_on(f: &Fx, rel: &str) -> bool {
    f.p.paks.join(rel).is_file()
}

#[test]
fn bisect_finds_culprit_and_restores() {
    for (culprit, id, expect) in [("pak", "pak:~mods|Beta_P", "Beta_P (пак)"), ("lua", "ModB", "ModB"), ("last", "pak:LogicMods|Gamma_P", "Gamma_P (пак)")] {
        let f = fx();
        let orig_state = read_modstxt(&f.p).unwrap();
        let orig_paks: Vec<_> = paks(&f.p).iter().map(|x| (x.dir.clone(), x.name.clone(), x.on)).collect();
        let before = snap(&f);
        bisect_start(&f.ctx, &f.p).unwrap();
        let mut steps = 0;
        loop {
            let b = Bisect::from_value(&bisect_state(&f.ctx));
            if b.done.is_some() {
                assert_eq!(b.done.as_deref(), Some(expect), "{}", culprit);
                break;
            }
            steps += 1;
            assert!(steps < 20);
            // the "game" is broken while the culprit is enabled
            let off = if let Some(r) = id.strip_prefix("pak:") {
                let (d, n) = r.split_once('|').unwrap();
                !pak_on(&f, &format!("{}/{}.pak", d, n))
            } else {
                !read_modstxt(&f.p).unwrap().1[id]
            };
            bisect_answer(&f.ctx, &f.p, off).unwrap();
        }
        assert_eq!(read_modstxt(&f.p).unwrap().1, orig_state.1);
        let now: Vec<_> = paks(&f.p).iter().map(|x| (x.dir.clone(), x.name.clone(), x.on)).collect();
        assert_eq!(now, orig_paks);
        // only mods.txt (rewritten in the same order) and its backup may differ
        let after = snap(&f);
        let diff: Vec<_> = after.iter().filter(|l| !before.contains(l)).collect();
        assert!(diff.iter().all(|l| l.contains("mods.txt")), "{:?}", diff);
    }
}

#[test]
fn bisect_stop_restores() {
    let f = fx();
    let live = paks(&f.p).iter().filter(|x| x.on).count();
    bisect_start(&f.ctx, &f.p).unwrap();
    assert!(paks(&f.p).iter().filter(|x| x.on).count() < live || read_modstxt(&f.p).unwrap().1.values().any(|v| !*v));
    bisect_stop(&f.ctx, &f.p).unwrap();
    assert!(read_modstxt(&f.p).unwrap().1.values().all(|v| *v));
    assert_eq!(paks(&f.p).iter().filter(|x| x.on).count(), live);
    assert_eq!(bisect_state(&f.ctx), Value::Null);
}

fn cfg_mod(f: &Fx, name: &str, file: &str, text: &str) {
    put(&f.p.mods.join(name).join(file), text);
}

fn vals(v: Value) -> Map<String, Value> {
    v.as_object().unwrap().clone()
}

#[test]
fn config_lua_ini_json_and_annotated() {
    let f = fx();
    // lua
    cfg_mod(&f, "L", "Scripts/config.lua", "-- Master switch\nEnabled = true,  -- turn on\nSpeed = 1.5, -- speed factor\nName = \"abc\"\nlocal x = 5\n");
    let r = read_config(&f.p, "L").unwrap();
    let fl = r["fields"].as_array().unwrap();
    assert_eq!(fl.len(), 3);
    assert_eq!((fl[0]["type"].as_str(), fl[0]["label"].as_str(), fl[0]["value"].as_str()), (Some("bool"), Some("turn on"), Some("true")));
    assert_eq!(fl[1]["label"], "speed factor");
    assert_eq!(fl[2]["value"], "abc");
    write_config(&f.p, "L", &vals(json!({"Enabled": false, "Speed": "2.5", "Name": "xyz"}))).unwrap();
    let t = fs::read_to_string(f.p.mods.join("L/Scripts/config.lua")).unwrap();
    assert_eq!(t, "-- Master switch\nEnabled = false,  -- turn on\nSpeed = 2.5, -- speed factor\nName = \"xyz\"\nlocal x = 5\n");
    assert!(f.p.mods.join("L/Scripts/config.lua.launcher_bak").is_file());
    // plain ini
    cfg_mod(&f, "I", "config.ini", "# global comment\n[General]\n# speed of things\nSpeed = 5\nDebug=true\n; semi comment\n[Other]\nName = foo\n");
    let r = read_config(&f.p, "I").unwrap();
    let fl = r["fields"].as_array().unwrap();
    assert_eq!(fl.len(), 3);
    assert_eq!((fl[0]["label"].as_str(), fl[0]["cat"].as_str()), (Some("speed of things"), Some("General")));
    assert_eq!((fl[1]["type"].as_str(), fl[2]["cat"].as_str()), (Some("bool"), Some("Other")));
    write_config(&f.p, "I", &vals(json!({"Speed": "7", "Debug": false, "Name": "bar"}))).unwrap();
    let t = fs::read_to_string(f.p.mods.join("I/config.ini")).unwrap();
    assert_eq!(t, "# global comment\n[General]\n# speed of things\nSpeed = 7\nDebug=false\n; semi comment\n[Other]\nName = bar\n");
    // flat json
    cfg_mod(&f, "J", "config.json", r#"{"a": true, "b": 1, "c": "s", "d": 1.5, "e": [1]}"#);
    let r = read_config(&f.p, "J").unwrap();
    assert_eq!(r["fields"].as_array().unwrap().len(), 4);
    write_config(&f.p, "J", &vals(json!({"a": "false", "b": "3", "c": "zz", "d": "2.5", "e": "ignored?"}))).unwrap();
    let j: Value = serde_json::from_str(&fs::read_to_string(f.p.mods.join("J/config.json")).unwrap()).unwrap();
    assert_eq!((j["a"].clone(), j["b"].clone(), j["c"].clone(), j["d"].clone()), (json!(false), json!(3), json!("zz"), json!(2.5)));
    // annotated ini
    // "; @desc" / "; @version" (MiseryCfg header lines for the in-game panel) are skipped and kept on write
    let ann = "; @title My Mod\n; @desc What it does\n; @version 1.2\n[Main]\n; @category Main Visual\n; @bool Enable glow\n; @desc not a label\nGlow = true\n; @number 0 10 0.5 Strength\nStrength = 3\n; plain note\nOther = x\n";
    cfg_mod(&f, "N", "settings.ini", ann);
    let r = read_config(&f.p, "N").unwrap();
    assert_eq!(r["title"], "My Mod");
    let fl = r["fields"].as_array().unwrap();
    assert_eq!((fl[0]["type"].as_str(), fl[0]["label"].as_str(), fl[0]["cat"].as_str()), (Some("bool"), Some("Enable glow"), Some("Visual")));
    assert_eq!((fl[1]["type"].as_str(), fl[1]["min"].as_f64(), fl[1]["max"].as_f64(), fl[1]["step"].as_f64(), fl[1]["label"].as_str()), (Some("number"), Some(0.0), Some(10.0), Some(0.5), Some("Strength")));
    assert_eq!(fl[2]["label"], "plain note");
    write_config(&f.p, "N", &vals(json!({"Glow": false, "Strength": "7"}))).unwrap();
    let t = fs::read_to_string(f.p.mods.join("N/settings.ini")).unwrap();
    assert_eq!(t, ann.replace("Glow = true", "Glow = false").replace("Strength = 3", "Strength = 7"));
    // MiseryKit 2 writes this (help lines, the category before every setting of a group, extras at the end)
    let kit2 = "; @title Deep snow\n; @desc Snow that piles up\n; @version 1.2\n; @help Enabled Turns it off\n; @tr ru title Глубокий снег\n; @tr ru label Depth Глубина\n; @tr ru category 1 Вид\n; Settings of Deep snow. Change them in game (МОДЫ menu) or in the launcher.\n; @bool Enabled\nEnabled=true\n; @category 1 Look\n; @number 0 100 5 Depth (cm)\nDepth=40\n; @category 1 Look\n; @icon /Game/UI/T_Snow Snow icon\nShowIcon=true\n; @category 2 Sound\n; @number 0 1 0.05 Громкость Р\nVolume=0.8\n; Not in the menu:\nLogFile=snow.log\n";
    cfg_mod(&f, "K", "config.ini", kit2);
    let r = read_config(&f.p, "K").unwrap();
    assert_eq!(r["title"], "Deep snow");
    let fl = r["fields"].as_array().unwrap();
    let by = |k: &str| fl.iter().find(|x| x["key"] == k).cloned().unwrap_or(Value::Null);
    assert_eq!((by("Enabled")["type"].as_str(), by("Enabled")["label"].as_str()), (Some("bool"), Some("Enabled")));
    assert_eq!((by("Depth")["type"].as_str(), by("Depth")["cat"].as_str(), by("Depth")["max"].as_f64()), (Some("number"), Some("Look"), Some(100.0)));
    assert_eq!(by("ShowIcon")["cat"].as_str(), Some("Look"));
    assert_eq!((by("Volume")["cat"].as_str(), by("Volume")["label"].as_str()), (Some("Sound"), Some("Громкость Р")));
    write_config(&f.p, "K", &vals(json!({"Depth": "60", "Volume": "0.5"}))).unwrap();
    let t = fs::read_to_string(f.p.mods.join("K/config.ini")).unwrap();
    assert_eq!(t, kit2.replace("Depth=40", "Depth=60").replace("Volume=0.8", "Volume=0.5"));
    // no config at all
    assert_eq!(read_config(&f.p, "ModB").unwrap()["file"], Value::Null);
}

#[test]
fn engine_ini_sets_only_write_listed_keys() {
    let f = fx();
    let s = ini_set(&f.ctx, &f.p, "__ue4ss").unwrap();
    put(&f.p.ue4ss.join("UE4SS-settings.ini"), "[Debug]\n; note\nConsoleEnabled = 1\nUnlisted = keep\n");
    let r = read_ini_set(&s, "__ue4ss").unwrap();
    assert_eq!(r["fields"].as_array().unwrap().len(), 1);
    write_ini_set(&s, "__ue4ss", &vals(json!({"Debug|ConsoleEnabled": false, "Debug|Unlisted": "boom", "General|UseCache": true, "Nope|x": 1}))).unwrap();
    let t = fs::read_to_string(f.p.ue4ss.join("UE4SS-settings.ini")).unwrap();
    assert_eq!(t, "[Debug]\n; note\nConsoleEnabled = 0\nUnlisted = keep\n\n[General]\nUseCache=1\n");
    let e = ini_set(&f.ctx, &f.p, "__engine").unwrap();
    let r = read_ini_set(&e, "__engine").unwrap();
    assert_eq!(r["fields"].as_array().unwrap().len(), 9); // engine cvars are always offered
    assert_eq!(r["fields"][0]["unset"], true);
}

struct Fake {
    running: bool,
    calls: usize,
    launches: usize,
}

#[test]
fn auto_search_finds_broken_pak_and_restores() {
    let mut f = fx();
    let orig_state = read_modstxt(&f.p).unwrap().1;
    let orig_paks: Vec<_> = paks(&f.p).iter().map(|x| (x.dir.clone(), x.name.clone(), x.on)).collect();
    let fake = Arc::new(Mutex::new(Fake { running: false, calls: 0, launches: 0 }));
    let broken = f.p.paks.join("~mods/Beta_P.pak");
    let (b1, b2, log) = (broken.clone(), broken.clone(), f.p.log.clone());
    let (f1, f2, f3) = (fake.clone(), fake.clone(), fake.clone());
    f.ctx.hooks.launch = Box::new(move || {
        let mut s = f1.lock().unwrap();
        *s = Fake { running: true, calls: 0, launches: s.launches + 1 };
        std::thread::sleep(Duration::from_millis(40)); // file times tick coarser than SystemTime
        fs::write(&log, "UE4SS log").map_err(e2s)
    });
    f.ctx.hooks.proc = Box::new(move || {
        let mut s = f2.lock().unwrap();
        if !s.running {
            return Proc::None;
        }
        s.calls += 1;
        if s.calls > 1 && b1.is_file() {
            s.running = false; // the fake game crashes while the broken pak is enabled
            Proc::None
        } else {
            Proc::Ok
        }
    });
    f.ctx.hooks.kill = Box::new(move || f3.lock().unwrap().running = false);
    f.ctx.hooks.judge = Box::new(move |_, _, _| Judge { crash: b2.is_file(), errors: vec![] });
    auto_search(&f.ctx, "crash", 0.0);
    let a = lk(&f.ctx.auto);
    assert_eq!(a.status, "Виновник: Beta_P (пак)");
    assert!(!a.running);
    assert_eq!(a.history.len(), fake.lock().unwrap().launches);
    assert_eq!(a.history[0]["problem"], true);
    drop(a);
    assert_eq!(read_modstxt(&f.p).unwrap().1, orig_state);
    let now: Vec<_> = paks(&f.p).iter().map(|x| (x.dir.clone(), x.name.clone(), x.on)).collect();
    assert_eq!(now, orig_paks);
    assert_eq!(f.ctx.load_cfg()["bisect"]["done"], "Beta_P (пак)");
    assert_eq!(f.ctx.load_cfg()["runs"].as_array().unwrap().len(), fake.lock().unwrap().launches);

    // no problem with all mods -> nothing is touched
    let mut f = fx();
    f.ctx.hooks.proc = Box::new(|| Proc::Ok);
    let lp = f.p.log.clone();
    put(&lp, "log");
    f.ctx.hooks.launch = Box::new(move || {
        std::thread::sleep(Duration::from_millis(40));
        fs::write(&lp, "again").map_err(e2s)
    });
    let before = snap(&f);
    auto_search(&f.ctx, "crash", 0.0);
    assert!(lk(&f.ctx.auto).status.starts_with("Со всеми модами проблема не повторилась"));
    let after = snap(&f);
    assert!(after.iter().filter(|l| !before.contains(l)).all(|l| l.contains("UE4SS.log")), "only the log may change");
    assert_eq!(after.len(), before.len());
}

#[test]
fn api_basics() {
    let mut f = fx();
    let p = f.p.clone();
    f.ctx.hooks.running = Box::new(|| true); // game "running"
    let ctx = Arc::new(f.ctx);
    let (c, v) = crate::server::post(&ctx, "/api/build/create", &json!({"name": "X"}));
    assert_eq!((c, v["error"].as_str()), (409, Some("Сначала закрой игру")));
    let (c, v) = crate::server::post(&ctx, "/api/nope", &json!({}));
    assert_eq!((c, v["error"].as_str()), (404, Some("unknown")));
    let st = crate::server::state(&ctx, &p).unwrap();
    for k in ["paths", "mods", "log", "crashes", "paks", "running", "profiles", "bisect", "auto", "runs", "suspects", "builds", "vanilla", "ue4ss"] {
        assert!(st.get(k).is_some(), "{}", k);
    }
    assert_eq!(st["running"], true);
    assert_eq!(st["mods"].as_array().unwrap().len(), 4 + 4); // 4 lua mods (shared hidden) + 4 pak mods
    let (c, _) = crate::server::post(&ctx, "/api/toggle", &json!({"name": "ModA", "on": false}));
    assert_eq!(c, 200);
    assert_eq!(read_modstxt(&p).unwrap().1["ModA"], false);
    assert!(p.modstxt.with_file_name("mods.txt.launcher_bak").is_file());
    let (c, _) = crate::server::post(&ctx, "/api/profile/save", &json!({"name": "p1"}));
    assert_eq!(c, 200);
    let (c, _) = crate::server::post(&ctx, "/api/toggle", &json!({"name": "ModA", "on": true}));
    assert_eq!(c, 200);
    let (c, _) = crate::server::post(&ctx, "/api/profile/load", &json!({"name": "p1"}));
    assert_eq!(c, 409); // guarded while the game runs
    assert_eq!(read_modstxt(&p).unwrap().1["ModA"], true);
    let (c, v) = crate::server::post(&ctx, "/api/config/get", &json!({"name": "ModA"}));
    assert_eq!((c, v["file"].as_str()), (200, Some("ModA\\config.ini")));
}

#[test]
fn install_zip_and_pak() {
    let f = fx();
    let src = f.root.join("src");
    put(&src.join("NewMod/Scripts/main.lua"), "-- new");
    put(&src.join("ModA/Scripts/main.lua"), "-- updated");
    put(&src.join("extra_P.pak"), "pak");
    let zip = f.root.join("m.zip");
    let ok = std::process::Command::new("tar").arg("-a").arg("-cf").arg(&zip).arg("-C").arg(&src).args(["NewMod", "ModA", "extra_P.pak"]).status().unwrap();
    assert!(ok.success());
    let (done, st) = crate::install::install(&f.p, "m.zip", &fs::read(&zip).unwrap(), true).unwrap();
    assert_eq!(done.len(), 3, "{:?}", done);
    assert_eq!(fs::read_to_string(f.p.mods.join("ModA/Scripts/main.lua")).unwrap(), "-- updated");
    assert!(f.p.mods.join("ModA/config.ini").exists()); // old folder moved to backup, files the archive lacks come back
    assert!(walk_files(&broot(&f.p).join("_replaced")).iter().any(|x| x.ends_with("config.ini")));
    assert!(f.p.paks.join("~mods/extra_P.pak").is_file());
    assert_eq!(read_modstxt(&f.p).unwrap().1.get("NewMod"), Some(&true));
    crate::install::install(&f.p, "solo_P.utoc", b"x", true).unwrap();
    assert!(f.p.paks.join("~mods/solo_P.utoc").is_file());
    assert!(crate::install::install(&f.p, "junk.zip", b"not a zip", true).is_err());
    // shared libs come along file by file; the framework's other shared files stay
    put(&f.p.mods.join("shared/framework.lua"), "-- fw");
    let s2 = f.root.join("src2");
    put(&s2.join("ue4ss/Mods/CamMod/Scripts/main.lua"), "-- cam");
    put(&s2.join("ue4ss/Mods/shared/MiseryKit.lua"), "-- kit");
    let z2 = f.root.join("c.zip");
    assert!(std::process::Command::new("tar").arg("-a").arg("-cf").arg(&z2).arg("-C").arg(&s2).arg("ue4ss").status().unwrap().success());
    let (d2, _) = crate::install::install(&f.p, "c.zip", &fs::read(&z2).unwrap(), true).unwrap();
    assert_eq!(fs::read_to_string(f.p.mods.join("shared/MiseryKit.lua")).unwrap(), "-- kit", "{:?}", d2);
    assert!(f.p.mods.join("shared/framework.lua").is_file() && f.p.mods.join("CamMod/Scripts/main.lua").is_file());

    // undo puts ModA back and removes NewMod and the pak
    crate::install::undo(&f.p, &st).unwrap();
    assert_eq!(fs::read_to_string(f.p.mods.join("ModA/config.ini")).unwrap(), "[x]
k=1
");
    assert!(!f.p.mods.join("NewMod").exists() && !f.p.paks.join("~mods/extra_P.pak").exists());
    assert!(crate::install::undo(&f.p, &st).is_err());
}

#[test]
fn install_keeps_settings_and_replaces_old_pak() {
    let f = fx();
    put(&f.p.mods.join("ModA/config.ini"), "[x]
k=7
");
    let src = f.root.join("src");
    put(&src.join("ModA/Scripts/main.lua"), "-- v2");
    put(&src.join("ModA/config.ini"), "[x]
k=1
new=5
");
    let zip = f.root.join("a.zip");
    assert!(std::process::Command::new("tar").arg("-a").arg("-cf").arg(&zip).arg("-C").arg(&src).arg("ModA").status().unwrap().success());
    crate::install::install(&f.p, "a.zip", &fs::read(&zip).unwrap(), true).unwrap();
    assert_eq!(fs::read_to_string(f.p.mods.join("ModA/config.ini")).unwrap(), "[x]
k=7
new=5
");
    // "take the archive's settings": new values win
    crate::install::install(&f.p, "a.zip", &fs::read(&zip).unwrap(), false).unwrap();
    assert!(fs::read_to_string(f.p.mods.join("ModA/config.ini")).unwrap().contains("k=1"));
    // archive with only config.default.ini: the user's value goes to a fresh config.ini, the default stays untouched
    put(&f.p.mods.join("ModA/config.ini"), "[x]
k=7
");
    fs::remove_file(src.join("ModA/config.ini")).unwrap();
    put(&src.join("ModA/config.default.ini"), "[x]
k=1
");
    let zd = f.root.join("d.zip");
    assert!(std::process::Command::new("tar").arg("-a").arg("-cf").arg(&zd).arg("-C").arg(&src).arg("ModA").status().unwrap().success());
    crate::install::install(&f.p, "d.zip", &fs::read(&zd).unwrap(), true).unwrap();
    assert!(fs::read_to_string(f.p.mods.join("ModA/config.ini")).unwrap().contains("k=7"));
    assert!(fs::read_to_string(f.p.mods.join("ModA/config.default.ini")).unwrap().contains("k=1"));
    put(&f.p.paks.join("~mods/Gun_v1.0_P.pak"), "old");
    put(&f.p.paks.join("~mods/Gun2_P.pak"), "other");
    crate::install::install(&f.p, "Gun_v1.1_P.pak", b"new", true).unwrap();
    assert!(!f.p.paks.join("~mods/Gun_v1.0_P.pak").exists());
    assert!(f.p.paks.join("~mods/Gun2_P.pak").exists());
    assert_eq!(crate::install::pak_key("Foo-2.0_P"), "foo_p");
}

#[test]
fn journal_records_actions() {
    let f = fx();
    let ctx = Arc::new(f.ctx);
    crate::server::post(&ctx, "/api/toggle", &json!({"name": "ModB", "on": false}));
    crate::server::post(&ctx, "/api/profile/load", &json!({"name": "nope"}));
    let j = ctx.load_cfg()["journal"].as_array().unwrap().clone();
    assert_eq!(j.len(), 2);
    assert_eq!(j[0]["text"], "Мод ModB выключен");
    assert!(j[1]["error"].is_string());
}

#[test]
fn journal_text_follows_language() {
    // written while the UI was English, shown now (tests run in Russian)
    let e = crate::server::journal_lang(json!({"t": 1, "text": "Mod ModB off", "url": "/api/toggle", "a": {"name": "ModB", "on": false}}));
    assert_eq!(e["text"], "Мод ModB выключен");
    assert_eq!(crate::server::journal_lang(json!({"text": "Game started"}))["text"], "Запуск игры");
    assert_eq!(crate::server::journal_lang(json!({"text": "something else"}))["text"], "something else");
}

#[test]
fn share_code_round_trip() {
    let a = fx();
    let code = crate::share::export(&a.p).unwrap();
    let b = fx();
    put(&b.p.mods.join("ModA/config.ini"), "[x]
k=9
");
    fs::remove_dir_all(b.p.mods.join("ModC")).unwrap();
    put(&b.p.mods.join("Extra/Scripts/main.lua"), "--");
    put(&b.p.modstxt, "BPModLoaderMod : 1
ModA : 0
ModB : 1
Extra : 1
");
    let pre = crate::share::import(&b.p, &code, false).unwrap();
    assert_eq!(pre["missing"], json!(["мод ModC"]));
    assert_eq!(pre["on"], json!(["ModA"]));
    assert_eq!(pre["off"], json!(["Extra"]));
    assert_eq!(pre["settings"], json!(["ModA"]));
    assert_eq!(read_modstxt(&b.p).unwrap().1.get("ModA"), Some(&false)); // preview changes nothing
    crate::share::import(&b.p, &code, true).unwrap();
    let st = read_modstxt(&b.p).unwrap().1;
    assert_eq!((st.get("ModA"), st.get("Extra")), (Some(&true), Some(&false)));
    assert_eq!(fs::read_to_string(b.p.mods.join("ModA/config.ini")).unwrap(), "[x]
k=1
");
    assert!(crate::share::import(&b.p, "hello", false).is_err());
    assert!(crate::share::import(&b.p, "MISERY1:@@@", false).is_err());
}

#[test]
fn config_reset_to_defaults() {
    let f = fx();
    assert!(!has_defaults(&f.p, "ModA"));
    assert!(reset_config(&f.p, "ModA").is_err());
    put(&f.p.mods.join("ModA/config.ini"), "; @bool On\nOn=false\n; @number 0 9 1 Size\nSize=7\n");
    put(&f.p.mods.join("ModA/config.default.ini"), "; Defaults of A\nOn=true\nSize=3\n");
    assert!(has_defaults(&f.p, "ModA"));
    reset_config(&f.p, "ModA").unwrap();
    let t = fs::read_to_string(f.p.mods.join("ModA/config.ini")).unwrap();
    assert!(t.contains("On=true") && t.contains("Size=3") && t.contains("@number 0 9 1 Size"), "{}", t);
}

#[test]
fn crash_cause_guesses() {
    use crate::core::crash_cause;
    assert!(crash_cause("Unhandled Exception: EXCEPTION_ACCESS_VIOLATION reading address 0xffffffffffffffff", "ntdll", "").contains("удалённому"));
    assert!(crash_cause("x", "nvwgf2umx.dll!0x1", "").contains("Видеокарта"));
    assert!(crash_cause("x", "UE4SS.dll!lua_pcall", "").contains("UE4SS"));
    assert!(crash_cause("x", "y", "").contains("не определить"));
}

#[test]
fn lint_finds_kept_objects() {
    use crate::lint::lint_text;
    let bad = "local cachedCam = nil\nlocal function T()\n    cachedCam = FindFirstOf(\"CameraComponent\")\nend\nlocal shots = {}\nRegisterHook(\"x\", function(ctx)\n    shots[#shots + 1] = ctx:get()\nend)\n";
    let f = lint_text(bad);
    let names: Vec<&str> = f.iter().map(|x| x.name.as_str()).collect();
    assert_eq!(names, vec!["cachedCam", "shots"], "{:?}", names);
    let good = "local camPath = nil\nlocal function T(pawn)\n    camPath = Kit.PathOf(pawn.FirstPersonCamera)\n    local cam = StaticFindObject(camPath)\n    hudAddr = hud:GetAddress()\nend\n";
    assert!(lint_text(good).is_empty(), "{:?}", lint_text(good).iter().map(|x| x.name.clone()).collect::<Vec<_>>());
}

// ---------- crash capture and diagnosis ----------
const FX_XML: &str = include_str!("fixtures/crash.xml");
const FX_LOG_A: &str = include_str!("fixtures/ue4ss_run_a.log");
const FX_LOG_B: &str = "[2026-12-07 01:59:59.7404830] Console created\n[2026-12-07 01:59:59.9000000] [Lua] [ModC] new run\n";

/// a crash report folder whose report was written at the local time `at` ("[2026-12-07 01:59:53]")
fn crash_dir(f: &Fx, name: &str, at: &str, hash: &str) -> std::path::PathBuf {
    let d = f.p.crashes.join(name);
    let x = d.join("CrashContext.runtime-xml");
    put(&x, &FX_XML.replace("HASH_PLACEHOLDER", hash));
    let t = std::time::UNIX_EPOCH + Duration::from_secs_f64(log_ts(at).unwrap());
    fs::File::options().write(true).open(&x).unwrap().set_modified(t).unwrap();
    d
}

#[test]
fn log_timestamps_are_local_time() {
    let a = log_ts("[2026-12-07 01:59:53.9450192] x").unwrap();
    let b = log_ts("[2026-12-07 02:00:00] x").unwrap();
    assert!((b - a - 6.0549808).abs() < 1e-3, "{}", b - a);
    // within a day of the same wall clock read as UTC (1796608800 = 2026-12-07 02:00:00Z)
    assert!((b - 1_796_608_800.0).abs() < 15.0 * 3600.0, "{}", b);
    assert!(log_ts("Console created").is_none());
}

#[test]
fn callback_stack_and_hooks_are_recognised() {
    let stack = FX_XML.split("<PCallStack>").nth(1).unwrap().split("</PCallStack>").next().unwrap();
    assert_eq!(stack_frames(stack).len(), 13);
    assert_eq!(stack_frames(stack)[0], ("UE4SS".to_string(), "afddca".to_string()));
    assert!(lua_callback_stack(stack));
    assert_eq!(crash_cause("x", stack, ""), cause_callback());
    // UE4SS on top but no frame comes round again, or no game frame under it: not this pattern
    assert!(!lua_callback_stack("UE4SS 0x1 + a\nUE4SS 0x1 + b\nMISERY-Win64-Shipping 0x2 + c\n"));
    assert!(!lua_callback_stack("UE4SS 0x1 + a\nUE4SS 0x1 + a\nKERNEL32 0x2 + c\n"));
    assert!(!lua_callback_stack("MISERY-Win64-Shipping 0x2 + c\nUE4SS 0x1 + a\nUE4SS 0x1 + a\n"));
    let (by_mod, free) = hooks_in_log(&splitlines(FX_LOG_A));
    assert_eq!(by_mod, vec![("ModA".to_string(), vec!["SGK Damage".to_string()])]);
    assert_eq!(free, vec!["AddToViewport".to_string(), "BlueprintGeneratedClass".to_string()]);
}

#[test]
fn relaunch_after_crash_keeps_the_crashed_runs_log() {
    let f = fx();
    let keep = f.root.join("appdata");
    put(&f.p.mods.join("ModB/Scripts/main.lua"), "RegisterHook('/Script/UMG.UserWidget:AddToViewport', function() end)");
    let old = crash_dir(&f, "UECC-old", "[2026-12-07 01:00:00]", "H1");
    put(&f.p.log, FX_LOG_A);
    track_log(&f.p, &keep);
    assert!(!old.join("UE4SS_at_crash.log").exists(), "a crash from before this run must not get this run's log");
    // the game dies, the player starts it again and the new run rewrites the log before the next tick
    let d = crash_dir(&f, "UECC-new", "[2026-12-07 01:59:53.9]", "H1");
    put(&f.p.log, FX_LOG_B);
    track_log(&f.p, &keep);
    assert_eq!(fs::read_to_string(d.join("UE4SS_at_crash.log")).unwrap(), FX_LOG_A);
    assert!(!old.join("UE4SS_at_crash.log").exists());
    // the run after that: still nothing for the old folders, and the copy in place is not replaced
    track_log(&f.p, &keep);
    assert_eq!(fs::read_to_string(d.join("UE4SS_at_crash.log")).unwrap(), FX_LOG_A);
    assert_eq!(fs::read_to_string(keep.join("UE4SS_prev.log")).unwrap(), FX_LOG_A);
    assert_eq!(fs::read_to_string(keep.join("UE4SS_run.log")).unwrap(), FX_LOG_B);

    let c = crashes(&f.p);
    assert_eq!(c.len(), 1, "same hash = one group");
    let c = &c[0];
    assert_eq!(c["name"], "UECC-new");
    assert_eq!(c["count"], 2);
    assert_eq!(c["first"], json!(log_ts("[2026-12-07 01:00:00]").unwrap()));
    assert_eq!(c["time"], json!(log_ts("[2026-12-07 01:59:53.9]").unwrap()));
    assert_eq!(c["cause"], cause_callback());
    assert!(c.get("logStale").is_none());
    assert_eq!(c["lastMod"], "ModA");
    assert_eq!(c["stack"].as_array().unwrap().len(), 13);
    // ModA said "hooked" in the log; AddToViewport is found in ModB's script; nobody owns the class notification
    assert_eq!(c["hooks"], json!([
        {"mod": "ModA", "names": ["SGK Damage"], "last": ["[Lua] [ModA] hooked /Game/Kit/BP_SGKMasterCharacter.BP_SGKMasterCharacter_C:SGK Damage", "[Lua] [ModA] hit 1", "[Lua] [ModA] hit 2"]},
        {"mod": "ModB", "names": ["AddToViewport"], "last": ["[Lua] [ModB] widget shown"]}]));
    assert_eq!(c["hooksUnknown"], json!(["BlueprintGeneratedClass"]));
}

#[test]
fn crash_without_relaunch_gets_the_live_log() {
    let f = fx();
    let keep = f.root.join("appdata");
    put(&f.p.log, FX_LOG_A.lines().next().unwrap());
    track_log(&f.p, &keep);
    put(&f.p.log, FX_LOG_A); // lines written after the last tick are still in the live log
    let d = crash_dir(&f, "UECC-new", "[2026-12-07 01:59:53.9]", "H1");
    track_log(&f.p, &keep);
    assert_eq!(fs::read_to_string(d.join("UE4SS_at_crash.log")).unwrap(), FX_LOG_A);
    assert!(!keep.join("UE4SS_prev.log").exists(), "same run: nothing to rotate");
}

#[test]
fn next_runs_log_in_a_crash_folder_is_marked_and_ignored() {
    let f = fx();
    // the copy holds the run that started after the crash
    let d = crash_dir(&f, "UECC-stale", "[2026-12-07 01:59:53.9]", "H2");
    put(&d.join("UE4SS_at_crash.log"), FX_LOG_B);
    crash_dir(&f, "UECC-nohash-1", "[2026-12-06 10:00:00]", "");
    crash_dir(&f, "UECC-nohash-2", "[2026-12-06 09:00:00]", "");
    let c = crashes(&f.p);
    assert_eq!(c.len(), 3, "reports without a hash are not merged");
    assert_eq!(c[0]["name"], "UECC-stale");
    assert_eq!(c[0]["logStale"], true);
    assert_eq!(c[0]["count"], 1);
    assert_eq!(c[0]["cause"], cause_callback());
    for k in ["lastMod", "tail", "hooks"] {
        assert!(c[0].get(k).is_none(), "{} comes from the wrong run", k);
    }
    // the judge looks at the report time, not at the folder, which the log copy touches later
    let after = log_ts("[2026-12-07 01:59:58]").unwrap();
    assert!(!judge_real(&f.ctx, &f.p, after).crash);
    assert!(judge_real(&f.ctx, &f.p, after - 10.0).crash);
}

#[test]
fn relaunch_half_a_second_after_the_crash() {
    let f = fx();
    let keep = f.root.join("appdata");
    put(&f.p.log, FX_LOG_A);
    track_log(&f.p, &keep);
    let d = crash_dir(&f, "UECC-new", "[2026-12-07 01:59:59.2]", "H1");
    put(&f.p.log, FX_LOG_B); // starts 01:59:59.74
    track_log(&f.p, &keep);
    assert_eq!(fs::read_to_string(d.join("UE4SS_at_crash.log")).unwrap(), FX_LOG_A);
    // clean game (no UE4SS): the log on disk is from an earlier run and is not filed
    let v = crash_dir(&f, "UECC-vanilla", "[2026-12-07 03:00:00]", "H9");
    put(&f.p.win64.join("dwmapi.dll.off"), "x");
    track_log(&f.p, &keep);
    assert!(!v.join("UE4SS_at_crash.log").exists());
}

// ---------- language ----------
#[test]
fn every_russian_string_has_english() {
    let cyr = regex::Regex::new("[А-Яа-яЁё]").unwrap();
    let pair = regex::Regex::new(r#""[^"\n]*", "(?:[^"\nА-Яа-яЁё\\]|\\.)*""#).unwrap();
    let srcs = [include_str!("builds.rs"), include_str!("core.rs"), include_str!("diag.rs"), include_str!("install.rs"),
                include_str!("main.rs"), include_str!("gui.rs"), include_str!("server.rs"), include_str!("share.rs"), include_str!("lint.rs"), include_str!("util.rs")];
    for l in srcs.iter().flat_map(|s| s.lines()) {
        if l.trim_start().starts_with("//") || l.contains("HUNG_RU") {
            continue;
        }
        assert!(!cyr.is_match(&pair.replace_all(l, "")), "no English for: {}", l.trim());
    }
}

#[test]
fn language_setting_is_saved_and_reported() {
    // only "ru"/"auto" here: the language is process-wide and other tests read Russian text
    let f = fx();
    let ctx = Arc::new(f.ctx);
    assert_eq!(crate::server::post(&ctx, "/api/lang", &json!({"lang": "ru"})).0, 200);
    assert_eq!(ctx.load_cfg()["lang"], "ru");
    let st = crate::server::state(&ctx, &f.p).unwrap();
    assert_eq!((st["lang"].as_str(), st["langSet"].as_str()), (Some("ru"), Some("ru")));
    crate::server::post(&ctx, "/api/lang", &json!({"lang": "klingon"}));
    assert_eq!(ctx.load_cfg()["lang"], "auto");
    assert_eq!(crate::i18n::norm("en"), "en");
}


#[test]
fn lua_values_cannot_inject_code() {
    assert_eq!(lua_escape("a\"b\\c\nd"), r#"a\"b\\c\nd"#);
}

#[test]
fn workshop_ignores_leftover_unsubscribed_folder() {
    let t = tempfile::tempdir().unwrap();
    let game = t.path().join("steamapps/common/MISERY");
    let p = Paths::new(&game, &t.path().join("local"));
    let ws = t.path().join("steamapps/workshop/content/2119830");
    let m = "MISERY/Binaries/Win64/ue4ss/Mods/";
    put(&p.modstxt, "Mine : 1\n");
    put(&p.mods.join("Mine/Scripts/main.lua"), "hand");
    put(&ws.join("5").join(m).join("Mine/Scripts/main.lua"), "ws");   // Steam left it after unsubscribe
    put(&ws.join("6").join(m).join("Sub/Scripts/main.lua"), "sub");
    put(&t.path().join("steamapps/workshop/appworkshop_2119830.acf"),
        "\"AppWorkshop\"\n{\n\t\"WorkshopItemDetails\"\n\t{\n\t\t\"5\"\n\t\t{\n\t\t\t\"subscribedby\"\t\t\"0\"\n\t\t}\n\t\t\"6\"\n\t\t{\n\t\t\t\"subscribedby\"\t\t\"42\"\n\t\t}\n\t}\n}\n");
    let cfg = t.path().join("s.json");
    put(&cfg, "{}");
    let hooks = Hooks {
        rename: Box::new(|a, b| fs::rename(a, b)),
        launch: Box::new(|| Ok(())),
        proc: Box::new(|| Proc::None),
        running: Box::new(|| false),
        kill: Box::new(|| {}),
        judge: Box::new(|_, _, _| Judge { crash: false, errors: vec![] }),
    };
    let ctx = Ctx::new(cfg, t.path().join("local"), hooks);
    crate::workshop::sync(&ctx, &p).unwrap();
    assert_eq!(fs::read_to_string(p.mods.join("Mine/Scripts/main.lua")).unwrap(), "hand");
    assert!(p.mods.join("Sub/Scripts/main.lua").is_file());
    let a = crate::workshop::annotate(&ctx, vec![json!({"name": "Mine", "kind": "lua"}), json!({"name": "Sub", "kind": "lua"})]);
    assert_eq!(a[0]["src"], "manual");
    assert_eq!(a[1]["src"], "workshop");
    crate::workshop::delete_mod(&ctx, &p, "lua", "", "Mine").unwrap();
    put(&ws.join("6").join(m).join("Sub/Scripts/main.lua"), "sub v2");     // the author updates the item
    let r = crate::workshop::sync(&ctx, &p).unwrap();
    assert_eq!(r["updated"], json!(["Sub"]));
    assert_eq!(crate::workshop::sync(&ctx, &p).unwrap()["updated"], json!([]));
}

#[test]
fn workshop_sync_copies_and_cleans() {
    let t = tempfile::tempdir().unwrap();
    let game = t.path().join("steamapps/common/MISERY");
    let p = Paths::new(&game, &t.path().join("local"));
    let ws = t.path().join("steamapps/workshop/content/2119830");
    let m = "MISERY/Binaries/Win64/ue4ss/Mods/";
    put(&p.modstxt, "Old : 1\n");
    put(&p.mods.join("Old/Scripts/main.lua"), "old");
    put(&ws.join("1").join(m).join("shared/MiseryKit.lua"), "kit");
    put(&ws.join("2").join(m).join("Snow/Scripts/main.lua"), "snow");
    put(&ws.join("2").join(m).join("Snow/config.ini"), "a=1");
    put(&ws.join("2/MISERY/Content/Paks/z_Snow_P.pak"), "pak");
    put(&p.mods.join("Snow/config.ini"), "a=user");
    put(&p.mods.join("shared/MiseryKit.lua"), "old kit from a zip");   // first subscribe must replace it
    let cfg = t.path().join("s.json");
    put(&cfg, "{}");
    let running = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let r2 = running.clone();
    let hooks = Hooks {
        rename: Box::new(|a, b| fs::rename(a, b)),
        launch: Box::new(|| Ok(())),
        proc: Box::new(|| Proc::None),
        running: Box::new(move || r2.load(Ordering::SeqCst)),
        kill: Box::new(|| {}),
        judge: Box::new(|_, _, _| Judge { crash: false, errors: vec![] }),
    };
    let ctx = Ctx::new(cfg, t.path().join("local"), hooks);
    running.store(true, Ordering::SeqCst);
    assert!(crate::workshop::sync(&ctx, &p).is_err());
    assert!(!p.paks.join("z_Snow_P.pak").exists());
    running.store(false, Ordering::SeqCst);
    crate::workshop::sync(&ctx, &p).unwrap();
    assert_eq!(fs::read_to_string(p.mods.join("shared/MiseryKit.lua")).unwrap(), "kit");
    assert!(p.paks.join("z_Snow_P.pak").is_file());
    assert_eq!(fs::read_to_string(p.mods.join("Snow/config.ini")).unwrap(), "a=user");
    let (order, _) = read_modstxt(&p).unwrap();
    assert_eq!(order, vec!["Old", "Snow"]);
    // a local edit survives a sync while the item is unchanged; an author update replaces it, defaults included
    put(&p.mods.join("Snow/Scripts/main.lua"), "local edit");
    crate::workshop::sync(&ctx, &p).unwrap();
    assert_eq!(fs::read_to_string(p.mods.join("Snow/Scripts/main.lua")).unwrap(), "local edit");
    put(&ws.join("2").join(m).join("Snow/Scripts/main.lua"), "snow v2");
    put(&ws.join("2").join(m).join("Snow/config.default.ini"), "a=2");
    put(&p.mods.join("Snow/config.default.ini"), "a=1");
    put(&ws.join("2").join(m).join("Snow/config.ini"), "a=2");
    crate::workshop::sync(&ctx, &p).unwrap();
    assert_eq!(fs::read_to_string(p.mods.join("Snow/Scripts/main.lua")).unwrap(), "snow v2");
    assert_eq!(fs::read_to_string(p.mods.join("Snow/config.ini")).unwrap(), "a=user");
    put(&ws.join("2").join(m).join("Snow/config.default.ini"), "a=33");
    crate::workshop::sync(&ctx, &p).unwrap();
    assert_eq!(fs::read_to_string(p.mods.join("Snow/config.default.ini")).unwrap(), "a=33");
    // unsubscribe Snow: its files and its mods.txt line go, the kit and the user's own mod stay
    fs::remove_dir_all(ws.join("2")).unwrap();
    crate::workshop::sync(&ctx, &p).unwrap();
    assert!(!p.paks.join("z_Snow_P.pak").exists());
    assert!(!p.mods.join("Snow/Scripts/main.lua").exists());
    assert!(p.mods.join("shared/MiseryKit.lua").is_file());
    assert_eq!(read_modstxt(&p).unwrap().0, vec!["Old"]);
    // a mod installed by hand, then subscribed: the Workshop copy wins, unsubscribe brings the hand-installed one back
    put(&p.mods.join("Fog/Scripts/main.lua"), "fog by hand");
    put(&ws.join("5").join(m).join("Fog/Scripts/main.lua"), "fog workshop");
    crate::workshop::sync(&ctx, &p).unwrap();
    assert_eq!(fs::read_to_string(p.mods.join("Fog/Scripts/main.lua")).unwrap(), "fog workshop");
    fs::remove_dir_all(ws.join("5")).unwrap();
    crate::workshop::sync(&ctx, &p).unwrap();
    assert_eq!(fs::read_to_string(p.mods.join("Fog/Scripts/main.lua")).unwrap(), "fog by hand");
    assert!(!p.mods.join("Fog/Scripts/main.lua.pre_workshop").exists());
    assert!(read_modstxt(&p).unwrap().0.contains(&"Fog".to_string()));
    // an item that ships a fake backup leaves nothing behind after unsubscribe
    put(&ws.join("6").join(m).join("Evil/Scripts/main.lua"), "evil");
    put(&ws.join("6").join(m).join("Evil/Scripts/main.lua.pre_workshop"), "evil kept");
    put(&ws.join("6").join(m).join("Evil/Scripts/b.lua.PRE_WORKSHOP"), "evil kept");
    crate::workshop::sync(&ctx, &p).unwrap();
    assert!(!p.mods.join("Evil/Scripts/main.lua.pre_workshop").exists());
    assert!(!p.mods.join("Evil/Scripts/b.lua.PRE_WORKSHOP").exists());
    fs::remove_dir_all(ws.join("6")).unwrap();
    crate::workshop::sync(&ctx, &p).unwrap();
    assert!(!p.mods.join("Evil/Scripts/main.lua").exists());
    // delete from the launcher: a hand-installed mod goes to the trash and leaves mods.txt; Workshop and system mods are refused
    put(&p.mods.join("Hand/Scripts/main.lua"), "hand");
    crate::workshop::sync(&ctx, &p).unwrap();
    put(&ws.join("7").join(m).join("Ws/Scripts/main.lua"), "ws");
    crate::workshop::sync(&ctx, &p).unwrap();
    let list = crate::workshop::annotate(&ctx, mod_list(&p).unwrap());
    let src = |n: &str| list.iter().find(|x| x["name"] == n).map(|x| x["src"].as_str().unwrap_or("").to_string()).unwrap_or_default();
    assert_eq!(src("Ws"), "workshop");
    assert_eq!(src("Hand"), "manual");
    assert!(crate::workshop::delete_mod(&ctx, &p, "lua", "", "Ws").is_err());
    assert!(crate::workshop::delete_mod(&ctx, &p, "lua", "", "BPModLoaderMod").is_err());
    assert!(crate::workshop::delete_mod(&ctx, &p, "lua", "", "../x").is_err());
    let to = crate::workshop::delete_mod(&ctx, &p, "lua", "", "Hand").unwrap();
    assert!(!p.mods.join("Hand").exists());
    assert!(std::path::Path::new(&to).join("Mods/Hand/Scripts/main.lua").is_file());
    assert!(!read_modstxt(&p).unwrap().0.contains(&"Hand".to_string()));
    // live: the UI refresh picks up a subscribe at once, does nothing while nothing changed, waits while the game runs
    put(&ws.join("3").join(m).join("Rain/Scripts/main.lua"), "rain");
    assert!(crate::workshop::sync_if_changed(&ctx, &p).is_some());
    assert!(p.mods.join("Rain/Scripts/main.lua").is_file());
    assert!(crate::workshop::sync_if_changed(&ctx, &p).is_none());
    running.store(true, Ordering::SeqCst);
    fs::remove_dir_all(ws.join("3")).unwrap();
    assert!(crate::workshop::sync_if_changed(&ctx, &p).is_none());
    assert!(p.mods.join("Rain/Scripts/main.lua").is_file());
    running.store(false, Ordering::SeqCst);
    assert!(crate::workshop::sync_if_changed(&ctx, &p).is_some());
    assert!(!p.mods.join("Rain/Scripts/main.lua").exists());
}

#[test]
fn art_comes_from_disk_when_not_embedded() {
    let f = fx();
    put(&f.root.join("appdata/art/img/x.png"), "png");
    assert_eq!(crate::server::art_file(&f.ctx, "img/x.png").unwrap(), b"png");
    assert!(crate::server::art_file(&f.ctx, "index.html").is_none());
    assert!(crate::server::art_file(&f.ctx, "img/missing.png").is_none());
}

#[test]
fn diyagi_fork_is_swapped_back() {
    let f = fx();
    put(&f.p.win64.join("override.txt"), "workshop path");
    put(&f.p.win64.join("dwmapi.dll"), "fork dll");
    put(&f.p.win64.join("UE4SS-settings.ini"), "fork ini");
    assert!(diyagi_fork(&f.p));
    remove_fork(&f.p, &crate::server::UE4SS_BASE).unwrap();
    assert!(!diyagi_fork(&f.p));
    assert_eq!(fs::read_to_string(f.p.win64.join("override.txt.diyagi_off")).unwrap(), "workshop path");
    assert_eq!(fs::read_to_string(f.p.win64.join("dwmapi.dll.diyagi_off")).unwrap(), "fork dll");
    assert_ne!(fs::read(f.p.win64.join("dwmapi.dll")).unwrap(), b"fork dll");
    assert!(!f.p.win64.join("UE4SS-settings.ini").exists());
}

// ---- fable6 fixes ----

fn quiet_ctx(root: &Path) -> Ctx {
    let cfg = root.join("s.json");
    put(&cfg, "{}");
    let hooks = Hooks {
        rename: Box::new(|a, b| fs::rename(a, b)),
        launch: Box::new(|| Ok(())),
        proc: Box::new(|| Proc::None),
        running: Box::new(|| false),
        kill: Box::new(|| {}),
        judge: Box::new(|_, _, _| Judge { crash: false, errors: vec![] }),
    };
    Ctx::new(cfg, root.join("local"), hooks)
}

#[test]
fn workshop_sync_keeps_a_disabled_pak_off() {
    let t = tempfile::tempdir().unwrap();
    let p = Paths::new(&t.path().join("steamapps/common/MISERY"), &t.path().join("local"));
    let ws = t.path().join("steamapps/workshop/content/2119830/2/MISERY/Content/Paks");
    put(&p.modstxt, "");
    put(&ws.join("z_Snow_P.pak"), "v1");
    let ctx = quiet_ctx(t.path());
    crate::workshop::sync(&ctx, &p).unwrap();
    assert_eq!(fs::read_to_string(p.paks.join("z_Snow_P.pak")).unwrap(), "v1");
    toggle_pak(&p, ".", "z_Snow_P", false).unwrap();
    crate::workshop::sync(&ctx, &p).unwrap();
    assert!(!p.paks.join("z_Snow_P.pak").exists(), "sync switched the pak back on");
    put(&ws.join("z_Snow_P.pak"), "v2 longer");                      // the author updates it
    crate::workshop::sync(&ctx, &p).unwrap();
    assert!(!p.paks.join("z_Snow_P.pak").exists());
    assert_eq!(fs::read_to_string(p.paks.join("z_Snow_P.pak.off")).unwrap(), "v2 longer");
}

#[test]
fn enabled_txt_is_switched_by_search_and_share_code() {
    let f = fx();
    let et = f.p.mods.join("ModB/enabled.txt");
    let parked = f.p.mods.join("ModB/enabled.txt.off");
    put(&et, "");
    // search: while ModB is in the tested half it must really be off, and it comes back at the end
    bisect_start(&f.ctx, &f.p).unwrap();
    for _ in 0..20 {
        let b = Bisect::from_value(&bisect_state(&f.ctx));
        if b.done.is_some() { break }
        assert_eq!(b.testing.contains(&"ModB".to_string()), !et.exists() && parked.exists(), "{:?}", b.testing);
        bisect_answer(&f.ctx, &f.p, true).unwrap();
    }
    assert!(et.exists() && !parked.exists());
    // share code that has ModB off
    fs::remove_file(&et).unwrap();
    put(&f.p.modstxt, "BPModLoaderMod : 1\nModA : 1\nModB : 0\nModC : 1\n");
    let code = crate::share::export(&f.p).unwrap();
    put(&et, "");
    put(&f.p.modstxt, "BPModLoaderMod : 1\nModA : 1\nModB : 0\nModC : 1\n");   // mods.txt says off, enabled.txt keeps it on
    crate::share::import(&f.p, &code, true).unwrap();
    assert!(!et.exists() && parked.exists());
}

#[test]
fn share_code_keeps_libraries_and_carries_enabled_txt() {
    let f = fx();
    // sender: ModB on only through enabled.txt, no BPModLoaderMod in the code at all
    put(&f.p.mods.join("ModB/enabled.txt"), "");
    put(&f.p.modstxt, "ModA : 1\nModB : 0\nModC : 0\n");
    let code = crate::share::export(&f.p).unwrap();
    // receiver: library on, ModB off everywhere
    fs::remove_file(f.p.mods.join("ModB/enabled.txt")).unwrap();
    put(&f.p.modstxt, "BPModLoaderMod : 1\nModA : 0\nModB : 0\nModC : 1\n");
    let r = crate::share::import(&f.p, &code, true).unwrap();
    let st = read_modstxt(&f.p).unwrap().1;
    assert_eq!(st.get("ModB"), Some(&true), "{}", r);
    assert_eq!(st.get("ModA"), Some(&true));
    assert_eq!(st.get("ModC"), Some(&false));
    assert_eq!(st.get("BPModLoaderMod"), Some(&true), "a library must not be switched off: {}", r);
}

#[test]
fn search_confirms_the_last_suspect_before_naming_it() {
    // the search narrows to ModB, but with only ModB on the problem is gone: a combination, not one mod
    let f = fx();
    bisect_start(&f.ctx, &f.p).unwrap();
    let mut seen_confirm = false;
    for _ in 0..20 {
        let b = Bisect::from_value(&bisect_state(&f.ctx));
        if b.done.is_some() { break }
        if let Some(c) = &b.confirm {
            seen_confirm = true;
            assert_eq!(b.suspects, vec![c.clone()]);
            assert!(!b.testing.contains(c) && b.testing.len() + 1 == b.all.len());
            bisect_answer(&f.ctx, &f.p, true).unwrap(); // works with only the suspect on
        } else {
            let off = !read_modstxt(&f.p).unwrap().1["ModB"] || !b.suspects.contains(&"ModB".to_string());
            bisect_answer(&f.ctx, &f.p, off).unwrap();
        }
    }
    let b = Bisect::from_value(&bisect_state(&f.ctx));
    assert!(seen_confirm && b.none);
    assert!(read_modstxt(&f.p).unwrap().1.values().all(|v| *v));
}

#[test]
fn runtime_lua_errors_go_to_the_mod_in_the_script_path() {
    let f = fx();
    let log = [
        "[2026-12-07 02:00:00.1000000] UE4SS - v3.0.1",
        "[2026-12-07 02:00:01.0000000] Starting Lua mod 'ModA'",
        "[2026-12-07 02:00:02.0000000] Starting Lua mod 'ModC'",
        r"[2026-12-07 02:00:30.0000000] Error executing hook pre-callback 1: C:\g\ue4ss\Mods\ModA\Scripts\main.lua:5: boom",
        "stack traceback:",
        r"	C:\g\ue4ss\Mods\shared\lib.lua:1: in function 'x'",
        "[2026-12-07 02:00:31.0000000] [Lua::call_function] lua_pcall returned 2 => bad",
        "stack traceback:",
        r"	[C]: in ?",
        r"	C:\g\ue4ss\Mods\shared\lib.lua:1: in function 'x'",
        r"	C:\g\ue4ss\Mods\ModB\Scripts\main.lua:9: in function <x>",
        "[2026-12-07 02:00:32.0000000] [Lua] [ModC] fine",
    ].join("\n");
    put(&f.p.log, &log);
    let a = analyze(&f.ctx, &f.p);
    let n = |m: &str| a["mods"][m]["errors"].as_array().map(|e| e.len()).unwrap_or(0);
    assert_eq!((n("ModA"), n("ModB"), n("ModC")), (1, 1, 0), "{}", a["mods"]);
    assert!(a["logStart"].as_f64().is_some());
}

// ================================================================================================
// Randomized stress test: long random sequences of user events on a fake game folder (tempdir).
// Drives the same entry point the UI uses (server::post), so the route guards are covered too.
// STRESS_LONG=1 runs 200 seeds x 1000 steps; STRESS_SEED=<n> replays one seed.
// ================================================================================================
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::AtomicBool;

struct SRng(u64);
impl SRng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x >> 11
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
    fn pct(&mut self, p: u64) -> bool {
        self.next() % 100 < p
    }
    fn pick<T: Clone>(&mut self, v: &[T]) -> Option<T> {
        if v.is_empty() {
            None
        } else {
            Some(v[self.below(v.len())].clone())
        }
    }
}

const S_B64: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
/// same encoding as share.rs (its encoder is private)
fn s_enc(d: &[u8]) -> String {
    let mut o = String::new();
    for c in d.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            o.push(if i <= c.len() { S_B64[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    o
}

type STrace = Arc<Mutex<Vec<String>>>;
type SStats = BTreeMap<String, (u32, u32)>;

struct SW {
    _t: TempDir,
    root: std::path::PathBuf,
    p: Paths,
    ctx: Arc<Ctx>,
    running: Arc<AtomicBool>,
    rng: SRng,
    n: u64,
    seed: u64,
    trace: STrace,
    stats: SStats,
    /// every hand-made token ever written -> where it was made; each must stay somewhere under the game folder
    seen: BTreeMap<String, String>,
    codes: Vec<String>,
    before: Option<BTreeMap<String, bool>>,
    taint: bool,
    acf_subs: Option<BTreeSet<u32>>,
    unguarded: BTreeSet<String>,
    notes: BTreeMap<String, u32>,
    collide: bool,
    /// a build switch happened: stale Workshop copies inside a stored build are a known finding (see assert_synced)
    switched: bool,
    /// the Nth rename of a build switch fails (0 = off): crash-consistency on random states
    fail: Arc<AtomicUsize>,
    /// the file scans (tmp, tokens, .off twins) run every third check to keep the run short; 0 forces one
    tick: usize,
}

const WS_IDS: [u32; 4] = [11, 12, 13, 14];

impl SW {
    fn new(seed: u64, trace: STrace) -> SW {
        let t = tempfile::tempdir().unwrap();
        let root = t.path().to_path_buf();
        // game = <lib>/steamapps/common/MISERY so that the Workshop folder is inside the tempdir too
        let game = root.join("steamapps/common/MISERY");
        let local = root.join("local");
        let p = Paths::new(&game, &local);
        let cfg = root.join("appdata/settings.json");
        put(&cfg, &json!({"game": path_str(&game)}).to_string());
        let running = Arc::new(AtomicBool::new(false));
        let r2 = running.clone();
        let fail = Arc::new(AtomicUsize::new(0));
        let f2 = fail.clone();
        let hooks = Hooks {
            rename: Box::new(move |a, b| {
                let k = f2.load(Ordering::SeqCst);
                if k > 0 {
                    f2.store(k - 1, Ordering::SeqCst);
                    if k == 1 {
                        return Err(std::io::Error::other("injected failure"));
                    }
                }
                fs::rename(a, b)
            }),
            launch: Box::new(|| panic!("stress test must never launch the game")),
            proc: Box::new(|| Proc::None),
            running: Box::new(move || r2.load(Ordering::SeqCst)),
            kill: Box::new(|| {}),
            judge: Box::new(|_, _, _| Judge { crash: false, errors: vec![] }),
        };
        let mut ctx = Ctx::new(cfg, local.clone(), hooks);
        ctx.tick = Duration::from_millis(1);
        ctx.pause = Duration::from_millis(1);
        let mut w = SW {
            _t: t,
            root,
            p,
            ctx: Arc::new(ctx),
            running,
            rng: SRng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1),
            n: 0,
            seed,
            trace,
            stats: SStats::new(),
            seen: BTreeMap::new(),
            codes: vec![],
            before: None,
            taint: false,
            acf_subs: None,
            unguarded: BTreeSet::new(),
            notes: BTreeMap::new(),
            collide: seed % 3 == 0,
            switched: false,
            fail: fail.clone(),
            tick: 0,
        };
        for _ in 0..3 {
            w.rng.next();
        }
        put(&w.p.modstxt, "BPModLoaderMod : 1\nModdingFramework : 1\nLiveLua : 0\nModA : 1\nModB : 1\nModC : 1\nModE : 0\n");
        for m in ["BPModLoaderMod", "ModdingFramework", "LiveLua"] {
            put(&w.p.mods.join(m).join("Scripts/main.lua"), "-- system");
        }
        put(&w.p.mods.join("shared/lib.lua"), "-- lib");
        for m in ["ModA", "ModB", "ModC", "ModE"] {
            w.lua_files(m);
        }
        put(&w.p.mods.join("ModE/enabled.txt"), ""); // started by enabled.txt although mods.txt says 0
        put(&w.p.win64.join("dwmapi.dll"), "dll");
        put(&w.p.paks.join("MISERY-Windows.pak"), "game");
        put(&w.p.paks.join("global.utoc"), "game");
        w.pak_files(".", "Alpha_P", false, true);
        w.pak_files("~mods", "Beta_P", false, false);
        w.pak_files("~mods", "Off_P", true, false);
        w.pak_files("LogicMods", "Gamma_P", false, true);
        put(&local.join("MISERY/Saved/SaveGames/slot1.sav"), "save");
        w
    }

    fn tok(&mut self, what: &str) -> String {
        self.n += 1;
        let t = format!("H{}:", self.n);
        self.seen.insert(t.clone(), what.to_string());
        t
    }

    fn lua_files(&mut self, name: &str) {
        let t = self.tok(&format!("lua {}", name));
        put(&self.p.mods.join(name).join("Scripts/main.lua"), &t);
    }

    fn pak_files(&mut self, dir: &str, name: &str, off: bool, comps: bool) {
        let sfx = if off { ".off" } else { "" };
        let exts: &[&str] = if comps { &["pak", "ucas", "utoc", "sig"] } else { &["pak"] };
        for e in exts {
            let t = self.tok(&format!("pak {}/{}.{}", dir, name, e));
            put(&self.p.paks.join(dir).join(format!("{}.{}{}", name, e, sfx)), &t);
        }
    }

    fn log(&self, s: String) {
        lk(&self.trace).push(format!("[{}] {}", self.stats.values().map(|x| x.0 + x.1).sum::<u32>(), s));
    }

    fn snap(&self) -> Vec<String> {
        let mut v = vec![];
        tree(&self.root.join("steamapps"), &mut v, &self.root);
        tree(&self.root.join("local"), &mut v, &self.root);
        v
    }

    /// every token (file content "H<n>:") below the game folder, whatever the file is called
    fn scan(&self, base: &Path) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        for f in walk_files(base) {
            if f.to_string_lossy().contains("_saves") {
                continue;
            }
            if let Ok(s) = fs::read_to_string(&f) {
                if s.len() < 32 && s.starts_with('H') && s.ends_with(':') {
                    out.insert(s);
                }
            }
        }
        out
    }

    fn on_map(&self) -> BTreeMap<String, bool> {
        let mut m = BTreeMap::new();
        for x in mod_list(&self.p).unwrap() {
            let n = x["name"].as_str().unwrap().to_string();
            if x["kind"] == "pak" {
                m.insert(format!("pak:{}|{}", x["dir"].as_str().unwrap(), n), x["on"] == true);
            } else {
                m.insert(format!("lua:{}", n), x["on"] == true);
            }
        }
        m
    }

    fn bis_active(&self) -> bool {
        truthy(&bisect_state(&self.ctx))
    }

    /// one API call as the UI makes it, with the checks that hold for every call
    fn call(&mut self, name: &str, url: &str, body: Value) -> (u16, Value) {
        let game = self.ctx.load_cfg().get("game").and_then(|v| v.as_str().map(String::from)).unwrap_or_default();
        assert_eq!(game, path_str(&self.p.game), "settings.json no longer points at the fake game");
        let running = self.running.load(Ordering::SeqCst);
        let apply = body.get("apply").map(truthy).unwrap_or(false);
        let guarded = matches!(url, "/api/build/create" | "/api/build/switch" | "/api/build/delete" | "/api/vanilla" | "/api/mod/delete" | "/api/workshop/sync" | "/api/profile/load")
            || (url == "/api/share/import" && apply);
        let atomic = matches!(url, "/api/build/create" | "/api/build/switch" | "/api/build/delete" | "/api/build/take" | "/api/mod/delete" | "/api/workshop/sync")
            || (url == "/api/share/import" && !apply);
        let was_bis = self.bis_active();
        let snap_before = if guarded || atomic { Some(self.snap()) } else { None };
        if was_bis && matches!(url, "/api/toggle" | "/api/pak" | "/api/profile/load" | "/api/vanilla") || (was_bis && url == "/api/share/import" && apply) {
            self.taint = true;
        }
        let (c, v) = crate::server::post(&self.ctx, url, &body);
        let shown = chars_prefix(&body.to_string(), 90);
        self.log(format!("{} {} {} -> {} {}", name, url, shown, c, if c == 200 { String::new() } else { chars_prefix(&v.to_string(), 80) }));
        let e = self.stats.entry(name.to_string()).or_insert((0, 0));
        if c == 200 { e.0 += 1 } else { e.1 += 1 }
        assert!(matches!(c, 200 | 409 | 500), "{}: unexpected status {} {}", url, c, v);
        if c != 200 {
            let msg = v["error"].as_str().unwrap_or("");
            assert!(!msg.is_empty(), "{}: error without a message: {}", url, v);
            assert!(!msg.contains("panicked"), "{}: {}", url, msg);
        }
        if running && guarded {
            assert_ne!(c, 200, "{} was allowed while the game is running", url);
        }
        if running && c == 200 && matches!(url, "/api/toggle" | "/api/pak" | "/api/profile/load" | "/api/bisect/start" | "/api/build/take" | "/api/move") {
            self.unguarded.insert(url.to_string());
        }
        if c != 200 {
            if let Some(b) = snap_before {
                let now = self.snap();
                // empty MiseryBuilds / _trash folders left behind by a refused call are cosmetic, anything else is not
                let d: Vec<&String> = b.iter().filter(|l| !now.contains(l)).chain(now.iter().filter(|l| !b.contains(l))).filter(|l| !(l.starts_with("D ") && (l.ends_with("MiseryBuilds") || l.contains("_trash")))).collect();
                assert!(d.is_empty(), "{} failed with {} but changed the tree: {:?}", url, v, d);
            }
        }
        (c, v)
    }

    fn names<'a>(&self, ml: &'a [Value], kind: &str) -> Vec<&'a Value> {
        ml.iter().filter(|m| m["kind"] == kind).collect()
    }

    // ------------------------------------------------------------------------------ events
    fn step(&mut self) {
        // states that block most other events are left again fairly soon, otherwise the run is mostly refusals
        let bis = bisect_state(&self.ctx);
        let ev = if self.running.load(Ordering::SeqCst) && self.rng.pct(25) {
            91
        } else if is_vanilla(&self.p) && self.rng.pct(15) {
            94
        } else if truthy(&bis) && !bis["done"].is_null() && self.rng.pct(30) {
            89
        } else {
            self.rng.below(100)
        };
        let ml = mod_list(&self.p).unwrap();
        match ev {
            0..=11 => {
                let c: Vec<String> = self.names(&ml, "lua").iter().filter(|m| m["system"] == false).map(|m| m["name"].as_str().unwrap().to_string()).collect();
                let Some(n) = self.rng.pick(&c) else { return };
                let on = self.rng.pct(50);
                let (code, _) = self.call("toggle", "/api/toggle", json!({"name": n, "on": on}));
                if code == 200 {
                    let now = mod_list(&self.p).unwrap();
                    let m = now.iter().find(|m| m["name"] == n.as_str() && m["kind"] == "lua").unwrap();
                    assert_eq!(m["on"] == true, on, "toggle {} -> {} did not stick", n, on);
                }
            }
            12..=19 => {
                let c: Vec<Value> = self.names(&ml, "pak").into_iter().cloned().collect();
                let Some(k) = self.rng.pick(&c) else { return };
                let on = self.rng.pct(50);
                let (code, _) = self.call("pak", "/api/pak", json!({"dir": k["dir"], "name": k["name"], "on": on}));
                if code == 200 {
                    let now = paks(&self.p);
                    let x = now.iter().find(|x| k["name"] == x.name.as_str() && k["dir"] == x.dir.as_str()).unwrap();
                    assert_eq!(x.on, on, "pak toggle did not stick");
                }
            }
            20..=23 => {
                let n = format!("pr{}", self.rng.below(3));
                self.call("profile_save", "/api/profile/save", json!({"name": n}));
            }
            24..=28 => {
                let n = if self.rng.pct(10) { "nope".to_string() } else { format!("pr{}", self.rng.below(3)) };
                let known = self.ctx.load_cfg().get("profiles").and_then(|p| p.get(&n)).is_some();
                let (c, _) = self.call("profile_load", "/api/profile/load", json!({"name": n}));
                assert_eq!(c == 200, known && !self.running.load(Ordering::SeqCst), "profile {} known={} but status {}", n, known, c);
                if c == 200 {
                    self.assert_applied(&self.ctx.load_cfg()["profiles"][&n].as_str().unwrap_or("").to_string());
                }
            }
            29..=30 => {
                let n = format!("pr{}", self.rng.below(3));
                self.call("profile_delete", "/api/profile/delete", json!({"name": n}));
                assert!(self.ctx.load_cfg().get("profiles").and_then(|p| p.get(&n)).is_none());
            }
            31..=34 => {
                let (c, v) = self.call("export", "/api/share/export", json!({}));
                if c == 200 {
                    let code = v["code"].as_str().unwrap().to_string();
                    assert!(!code.contains("LiveLua"), "LiveLua travels in a code");
                    self.codes.push(code);
                }
            }
            35..=42 => self.import_event(),
            43..=47 => {
                let long = "L".repeat(300);
                let raw = ["B0", "B1", "B2", "B3", "B0", "B1", "main", "Main", "", "..", "_x", "a/b", " x. ", "CON", "nul", "COM1", "Alt.", "\u{436}\u{436}", long.as_str()];
                let name = raw[self.rng.below(raw.len())];
                let base = if self.rng.pct(50) { "copy" } else { "clean" };
                let (c, _) = self.call("build_create", "/api/build/create", json!({"name": name, "base": base}));
                if c == 200 {
                    let cleaned: String = name.chars().filter(|c| !"<>:\"/\\|?*".contains(*c)).collect();
                    let cleaned = cleaned.trim_matches(|c| c == ' ' || c == '.').to_string();
                    assert!(builds(&self.p).1.iter().any(|b| *b == cleaned), "created build {:?} is not listed", cleaned);
                }
            }
            48..=53 => {
                let l = builds(&self.p).1;
                let name = if self.rng.pct(8) { "ghost".to_string() } else { self.rng.pick(&l).unwrap() };
                let inject = self.rng.pct(20);
                if inject {
                    let k = 1 + self.rng.below(14);
                    self.fail.store(k, Ordering::SeqCst);
                }
                let (c, v) = self.call(if inject { "build_switch_fail" } else { "build_switch" }, "/api/build/switch", json!({"name": name}));
                let armed = self.fail.swap(0, Ordering::SeqCst);
                if inject && c == 500 && armed == 0 {
                    assert!(v["error"].as_str().unwrap().contains("injected"), "{}", v);
                }
                if c == 200 {
                    assert_eq!(active_build(&self.p), name);
                    self.switched = true;
                }
            }
            54..=56 => self.build_delete_event(),
            57..=59 => {
                let bj = builds_json(&self.p);
                let cands: Vec<(String, String)> = bj["take"].as_object().unwrap().iter().flat_map(|(b, v)| v.as_array().unwrap().iter().map(|n| (b.clone(), n.as_str().unwrap().to_string()))).collect();
                let (b, n) = if self.rng.pct(10) { ("ghost".into(), "x".into()) } else { match self.rng.pick(&cands) { Some(x) => x, None => return } };
                let (c, _) = self.call("build_take", "/api/build/take", json!({"build": b, "name": n}));
                if c == 200 {
                    assert!(self.p.mods.join(&n).is_dir());
                    assert_eq!(read_modstxt(&self.p).unwrap().1.get(&n), Some(&true));
                }
            }
            60..=64 => {
                let c: Vec<Value> = ml.iter().filter(|m| m["name"] != "shared").cloned().collect();
                let (kind, dir, name) = if self.rng.pct(12) {
                    let bogus = ["BPModLoaderMod", "LiveLua", "..", "a/b", "", ".hid", "nope", "shared"];
                    ("lua".to_string(), String::new(), bogus[self.rng.below(bogus.len())].to_string())
                } else {
                    match self.rng.pick(&c) {
                        Some(m) => (m["kind"].as_str().unwrap().to_string(), m["dir"].as_str().unwrap_or("").to_string(), m["name"].as_str().unwrap().to_string()),
                        None => return,
                    }
                };
                let (code, v) = self.call("mod_delete", "/api/mod/delete", json!({"kind": kind, "dir": dir, "name": name}));
                if code == 200 {
                    let trash = std::path::PathBuf::from(v["trash"].as_str().unwrap());
                    if kind == "pak" {
                        assert!(trash.join("Paks").join(&dir).join(format!("{}.pak", name)).is_file() || trash.join("Paks").join(&dir).join(format!("{}.pak.off", name)).is_file(), "trashed pak {} is not in {:?}", name, trash);
                    } else {
                        assert!(trash.join("Mods").join(&name).is_dir(), "trashed mod {} is not in {:?}", name, trash);
                        assert!(!self.p.mods.join(&name).exists());
                        assert!(!read_modstxt(&self.p).unwrap().1.contains_key(&name), "deleted mod {} is still in mods.txt", name);
                    }
                }
            }
            65..=69 => self.ws_add(),
            70..=71 => {
                let id = WS_IDS[self.rng.below(4)];
                let d = crate::workshop::content_dir(&self.p).unwrap().join(id.to_string());
                let _ = fs::remove_dir_all(&d);
                self.log(format!("ws remove item {}", id));
            }
            72..=73 => {
                let subs: BTreeSet<u32> = [11u32, 12, 13, 14, 15].into_iter().filter(|_| self.rng.pct(60)).collect();
                let mut t = String::from("\"AppWorkshop\"\n{\n\t\"WorkshopItemDetails\"\n\t{\n");
                for id in [11u32, 12, 13, 14, 15] {
                    let by = if subs.contains(&id) { "42" } else { "0" };
                    t.push_str(&format!("\t\t\"{}\"\n\t\t{{\n\t\t\t\"subscribedby\"\t\t\"{}\"\n\t\t}}\n", id, by));
                }
                t.push_str("\t}\n}\n");
                put(&self.acf(), &t);
                self.acf_subs = Some(subs);
                self.log("ws acf written".into());
            }
            74 => {
                let _ = fs::remove_file(self.acf());
                self.acf_subs = None;
                self.log("ws acf removed".into());
            }
            75..=78 => {
                let (c, _) = self.call("ws_sync", "/api/workshop/sync", json!({}));
                if c == 200 {
                    self.assert_synced();
                }
            }
            79..=82 => {
                if !self.bis_active() {
                    let snap = self.on_map();
                    let (c, _) = self.call("bisect_start", "/api/bisect/start", json!({}));
                    if c == 200 {
                        self.before = Some(snap);
                        self.taint = false;
                    }
                }
            }
            83..=88 => {
                let st = bisect_state(&self.ctx);
                if truthy(&st) && st["done"].is_null() {
                    let w = self.rng.pct(50);
                    self.call("bisect_answer", "/api/bisect/answer", json!({"works": w}));
                }
            }
            89..=90 => {
                if self.bis_active() {
                    self.call("bisect_stop", "/api/bisect/stop", json!({}));
                    assert!(bisect_state(&self.ctx).is_null());
                }
            }
            91..=93 => {
                let r = !self.running.load(Ordering::SeqCst);
                self.running.store(r, Ordering::SeqCst);
                self.log(format!("game running = {}", r));
            }
            94..=95 => {
                let on = self.rng.pct(50);
                let was = is_vanilla(&self.p);
                let (c, _) = self.call("vanilla", "/api/vanilla", json!({"on": on}));
                if c == 200 {
                    assert_eq!(is_vanilla(&self.p), on, "vanilla {} (was {}) did not take", on, was);
                    if on && !was {
                        assert!(paks(&self.p).iter().all(|x| !x.on), "clean game left a pak on");
                    }
                }
            }
            96..=98 => {
                self.n += 1;
                let id = self.n;
                if self.rng.pct(50) {
                    let name = format!("M{}", id);
                    self.lua_files(&name);
                    let mode = self.rng.below(4);
                    if mode < 2 {
                        let (mut order, mut state) = read_modstxt(&self.p).unwrap();
                        order.push(name.clone());
                        state.insert(name.clone(), mode == 0);
                        write_modstxt(&self.p, &order, &state).unwrap();
                    }
                    if self.rng.pct(15) {
                        put(&self.p.mods.join(&name).join("enabled.txt"), "");
                    }
                    self.log(format!("hand mod {}", name));
                } else {
                    let dirs = [".", "~mods", "LogicMods"];
                    let (d, off, comps) = (dirs[self.rng.below(3)], self.rng.pct(30), self.rng.pct(50));
                    let name = format!("P{}_P", id);
                    self.pak_files(d, &name, off, comps);
                    self.log(format!("hand pak {}/{}", d, name));
                }
            }
            _ => {
                let (order, _) = read_modstxt(&self.p).unwrap();
                let Some(n) = self.rng.pick(&order) else { return };
                let d = self.rng.below(5) as i64 - 2;
                let before = read_modstxt(&self.p).unwrap().1;
                self.call("move", "/api/move", json!({"name": n, "dir": d}));
                assert_eq!(read_modstxt(&self.p).unwrap().1.iter().map(|(k, v)| (k.clone(), *v)).collect::<BTreeMap<_, _>>(), before.iter().map(|(k, v)| (k.clone(), *v)).collect::<BTreeMap<_, _>>(), "move changed on/off");
            }
        }
    }

    fn acf(&self) -> std::path::PathBuf {
        let c = crate::workshop::content_dir(&self.p).unwrap();
        c.parent().unwrap().parent().unwrap().join("appworkshop_2119830.acf")
    }

    fn ws_mod(&self, id: u32) -> String {
        if id == 13 && self.collide { "ModB".into() } else { format!("Ws{}", id) }
    }

    fn ws_add(&mut self) {
        let id = WS_IDS[self.rng.below(4)];
        self.n += 1;
        let item = crate::workshop::content_dir(&self.p).unwrap().join(id.to_string());
        // unique length every time: the update stamp is size + whole-second mtime
        let body = format!("W{}:{}", self.n, "y".repeat(self.n as usize % 400));
        let m = self.ws_mod(id);
        put(&item.join("MISERY/Binaries/Win64/ue4ss/Mods").join(&m).join("Scripts/main.lua"), &body);
        if self.rng.pct(70) {
            put(&item.join("MISERY/Content/Paks").join(format!("z_Ws{}_P.pak", id)), &body);
        }
        self.log(format!("ws add/update item {} ({})", id, m));
    }

    fn subscribed(&self, id: u32) -> bool {
        self.acf_subs.as_ref().map_or(true, |s| s.contains(&id))
    }

    /// after a successful sync every subscribed item is installed with the author's current bytes
    fn assert_synced(&mut self) {
        let content = crate::workshop::content_dir(&self.p).unwrap();
        for id in WS_IDS {
            let item = content.join(id.to_string());
            if !item.join("MISERY").is_dir() || !self.subscribed(id) {
                continue;
            }
            for f in walk_files(&item.join("MISERY")) {
                let rel = f.strip_prefix(&item).unwrap();
                let live = self.p.game.join(rel);
                let mut off = live.clone().into_os_string();
                off.push(".off");
                let got = fs::read_to_string(&live).or_else(|_| fs::read_to_string(std::path::PathBuf::from(off)));
                let want = fs::read_to_string(&f).ok();
                if self.switched && got.is_ok() && got.as_ref().ok() != want.as_ref() {
                    // BUG (builds x workshop): the stored build still holds an older copy and sync thinks it is current
                    *self.notes.entry("stale Workshop copy kept after a build switch".into()).or_default() += 1;
                    continue;
                }
                assert_eq!(got.ok(), want, "item {}: {:?} is not installed as the author shipped it", id, rel);
            }
        }
        // live Workshop files that match no subscribed item any more: not an invariant of the task, only counted
        let mut current = BTreeSet::new();
        for id in WS_IDS.iter().filter(|id| self.subscribed(**id)) {
            current.extend(walk_files(&content.join(id.to_string()).join("MISERY")).iter().filter_map(|f| fs::read_to_string(f).ok()));
        }
        for f in walk_files(&self.p.mods).into_iter().chain(walk_files(&self.p.paks)) {
            if fs::read_to_string(&f).map_or(false, |s| s.starts_with('W') && s.contains(':') && !current.contains(&s)) {
                *self.notes.entry("live Workshop file that no subscribed item ships (stale copy / leftover of an unsubscribed item)".into()).or_default() += 1;
            }
        }
    }

    /// what a code would still change here: nothing, once it has been applied
    fn assert_applied(&self, code: &str) {
        if code.is_empty() {
            return;
        }
        let r = crate::share::import(&self.p, code, false).unwrap();
        assert_eq!((r["on"].clone(), r["off"].clone()), (json!([]), json!([])), "applied code would still change mods");
    }

    fn import_event(&mut self) {
        let kind = self.rng.below(6);
        let code = match kind {
            0 | 1 => self.rng.pick(&self.codes.clone()),
            2 => crate::share::export(&self.p).ok(),
            3 => {
                // corrupted: cut, one char replaced, or noise
                let Some(c) = self.rng.pick(&self.codes.clone()) else { return };
                let ch: Vec<char> = c.chars().collect();
                let i = 8 + self.rng.below(ch.len().saturating_sub(8).max(1));
                Some(match self.rng.below(5) {
                    0 => ch[..i.min(ch.len())].iter().collect(),
                    1 => ch.iter().enumerate().map(|(k, x)| if k == i { '!' } else { *x }).collect(),
                    2 => ch.iter().enumerate().map(|(k, x)| if k == i { '\u{436}' } else { *x }).collect(),
                    3 => format!("MISERY1:{}", "Zm9v".repeat(self.rng.below(40))),
                    _ => ["", "MISERY1:", "  ", "hello", "MISERY1:{}", "MISERY1:\u{436}\u{436}"][self.rng.below(6)].to_string(),
                })
            }
            _ => {
                // crafted: hostile or wrongly typed content
                let docs = [
                    r#"{"mods":{"LiveLua":true,"BPModLoaderMod":false,"ModdingFramework":false,"../x":true,"ModA":1,"ModB":"yes","ModC":false,"Ghost":true},"paks":{"Alpha_P":false,"..\\x":true,"Beta_P":true},"settings":{"ModA":{"k":"1"},"LiveLua":{"a":1},"../../evil":{"a":1},"ModB":"x"},"x":"ж"}"#,
                    r#"{"mods":[1,2],"paks":"x","settings":null}"#,
                    r#"{}"#,
                    r#"[]"#,
                    r#"{"mods":{"LiveLua":true,"BPModLoaderMod":false},"paks":{}}"#,
                    r#"null"#,
                ];
                Some(format!("MISERY1:{}", s_enc(docs[self.rng.below(docs.len())].as_bytes())))
            }
        };
        let Some(code) = code else { return };
        let apply = self.rng.pct(80);
        let (c, v) = self.call("import", "/api/share/import", json!({"code": code, "apply": apply}));
        if c == 200 && apply && kind != 3 && kind != 5 {
            // a clean apply makes the state match the code; crafted ones may name things that do not exist, still no diff left
            self.assert_applied(&code);
        }
        let _ = v;
    }

    fn build_delete_event(&mut self) {
        let l = builds(&self.p).1;
        let name = if self.rng.pct(8) { "ghost".to_string() } else { self.rng.pick(&l).unwrap() };
        let dir = broot(&self.p).join(&name);
        let gone = self.scan(&dir);
        let (c, _) = self.call("build_delete", "/api/build/delete", json!({"name": name}));
        if c == 200 {
            assert!(!dir.exists());
            // build_delete is remove_dir_all (builds.rs build_delete): the only deliberate permanent delete
            let now = self.scan(&self.p.game);
            let lost: Vec<String> = gone.iter().filter(|t| !now.contains(*t)).cloned().collect();
            if !lost.is_empty() {
                *self.notes.entry("build_delete destroyed files that existed nowhere else (permanent, not trash)".into()).or_default() += lost.len() as u32;
            }
            for t in lost {
                self.seen.remove(&t);
            }
        }
    }

    // ------------------------------------------------------------------------------ invariants
    fn check(&mut self) {
        // mods.txt parses and has the plain "name : 0|1" shape UE4SS wants
        let (_, state) = read_modstxt(&self.p).expect("mods.txt must parse");
        let raw = fs::read_to_string(&self.p.modstxt).unwrap();
        let line = regex::Regex::new(r"^[^\s:;][^:]* : [01]$").unwrap();
        let mut n = 0;
        for l in raw.lines().filter(|l| !l.trim().is_empty()) {
            assert!(line.is_match(l), "mods.txt line {:?} is not in the plain shape", l);
            n += 1;
        }
        assert_eq!(n, state.len(), "mods.txt has duplicate or unparsed lines:\n{}", raw);
        assert_eq!(state.get("BPModLoaderMod"), Some(&true), "BPModLoaderMod is not on:\n{}", raw);
        let ml = mod_list(&self.p).expect("mod_list");
        let ll = ml.iter().find(|m| m["name"] == "LiveLua");
        assert!(ll.map_or(true, |m| m["on"] == false), "LiveLua got switched on:\n{}", raw);
        assert!(state.get("LiveLua").map_or(true, |v| !*v), "LiveLua is on in mods.txt");
        // nothing but our three folders in the tempdir root, no *.tmp anywhere
        let mut top = list_names(&self.root);
        top.sort();
        assert_eq!(top, ["appdata", "local", "steamapps"], "something was created outside the fake game");
        let full = self.tick % 3 == 0;
        self.tick += 1;
        if full {
        let tmp: Vec<_> = walk_files(&self.root).into_iter().filter(|f| f.to_string_lossy().ends_with(".tmp")).collect();
        assert!(tmp.is_empty(), "stray tmp files: {:?}", tmp);
        // nothing ever lost: every token ever written is still somewhere under the game folder
        let now = self.scan(&self.p.game);
        for (t, what) in &self.seen {
            assert!(now.contains(t), "LOST {} ({}) is nowhere under the game folder any more", t, what);
        }
        // a .off must never sit beside its live twin (the next rename would overwrite one of them)
        for f in walk_files(&self.p.game) {
            let s = f.to_string_lossy().to_string();
            if (s.contains("Paks") || s.contains("Mods")) && s.ends_with(".off") && !s.contains("_trash") && !s.contains("MiseryBuilds") {
                assert!(!Path::new(s.trim_end_matches(".off")).exists(), "both {} and its live twin exist", s);
            }
        }
        }
        // a finished or stopped search leaves every surviving mod as it was (unless the user changed things meanwhile)
        if self.before.is_some() {
            let b = bisect_state(&self.ctx);
            let over = b.is_null() || !b["done"].is_null();
            if over {
                if !self.taint {
                    let now = self.on_map();
                    for (k, v) in self.before.as_ref().unwrap() {
                        if let Some(nv) = now.get(k) {
                            assert_eq!(nv, v, "{} is {} after the search, was {} before", k, nv, v);
                        }
                    }
                }
                if b.is_null() {
                    self.before = None;
                }
            }
        }
        if is_vanilla(&self.p) && paks(&self.p).iter().any(|x| x.on) {
            *self.notes.entry("a pak is on while Clean game is on (pak toggle / profile / import is not blocked in clean-game mode)".into()).or_default() += 1;
        }
        let ghosts = state.keys().filter(|k| !self.p.mods.join(k.as_str()).is_dir()).count();
        if ghosts > 0 {
            *self.notes.entry("mods.txt lines without a folder (seen after the step)".into()).or_default() += 1;
        }
    }

}

fn s_run(seed: u64, steps: usize, trace: STrace, stats: &mut SStats, notes: &mut BTreeMap<String, u32>, unguarded: &mut BTreeSet<String>) {
    let mut w = SW::new(seed, trace.clone());
    w.check();
    for i in 0..steps {
        lk(&trace).push(format!("--- seed {} step {}", seed, i));
        if i == 40 && std::env::var("STRESS_SABOTAGE").is_ok() {
            // self-check of the harness: destroy every copy of the first token, the run must then fail with LOST
            for f in walk_files(&w.p.game) {
                if fs::read_to_string(&f).map_or(false, |s| s == "H1:") {
                    fs::remove_file(f).unwrap();
                }
            }
        }
        w.step();
        w.check();
    }
    // wind down: a still-running search must stop cleanly and the game folder must still hold every build
    w.running.store(false, Ordering::SeqCst);
    if w.bis_active() {
        w.call("bisect_stop", "/api/bisect/stop", json!({}));
    }
    w.tick = 0;
    w.check();
    for (k, v) in &w.stats {
        let e = stats.entry(k.clone()).or_insert((0, 0));
        e.0 += v.0;
        e.1 += v.1;
    }
    for (k, v) in &w.notes {
        *notes.entry(k.clone()).or_default() += v;
    }
    unguarded.extend(w.unguarded.iter().cloned());
    let _ = w.seed;
}

#[test]
fn stress_random_events() {
    let long = std::env::var("STRESS_LONG").is_ok();
    let (seeds, steps): (Vec<u64>, usize) = match std::env::var("STRESS_SEED").ok().and_then(|s| s.parse::<u64>().ok()) {
        Some(s) => (vec![s], if long { 1000 } else { 300 }),
        None if long => ((1..=200).collect(), 1000),
        None => ((1..=20).collect(), 300),
    };
    // every seed has its own tempdir and Ctx, so seeds run side by side on a few threads
    let next = AtomicUsize::new(0);
    let done: Mutex<(SStats, BTreeMap<String, u32>, BTreeSet<String>)> = Mutex::new(Default::default());
    let failed: Mutex<Vec<(u64, Vec<String>, String)>> = Mutex::new(vec![]);
    let workers = std::thread::available_parallelism().map_or(2, |n| n.get()).min(8);
    std::thread::scope(|sc| {
        for _ in 0..workers {
            sc.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::SeqCst);
                let Some(&seed) = seeds.get(i) else { break };
                let trace: STrace = Arc::new(Mutex::new(vec![]));
                let (mut stats, mut notes, mut ung) = (SStats::new(), BTreeMap::new(), BTreeSet::new());
                let t2 = trace.clone();
                let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| s_run(seed, steps, t2, &mut stats, &mut notes, &mut ung)));
                match r {
                    Ok(()) => {
                        let mut d = lk(&done);
                        for (k, v) in stats {
                            let e = d.0.entry(k).or_insert((0, 0));
                            e.0 += v.0;
                            e.1 += v.1;
                        }
                        for (k, v) in notes {
                            *d.1.entry(k).or_default() += v;
                        }
                        d.2.extend(ung);
                    }
                    Err(e) => {
                        let msg = e.downcast_ref::<String>().cloned().or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default();
                        let t = lk(&trace);
                        let keep = if std::env::var("STRESS_FULL").is_ok() { usize::MAX } else { 30 };
                        lk(&failed).push((seed, t.iter().rev().take(keep).rev().cloned().collect(), msg));
                    }
                }
            });
        }
    });
    let d = lk(&done);
    eprintln!("stress: {} seeds x {} steps; events (ok, refused/err):", seeds.len(), steps);
    for (k, v) in &d.0 {
        eprintln!("  {:<16} {:>5} {:>5}", k, v.0, v.1);
    }
    for (k, v) in &d.1 {
        eprintln!("  NOTE x{}: {}", v, k);
    }
    eprintln!("  mutations accepted while the game was running (no guard): {:?}", d.2);
    let mut f = lk(&failed);
    f.sort_by_key(|x| x.0);
    for (seed, t, msg) in f.iter() {
        eprintln!("
STRESS FAILED: seed={} (replay: STRESS_SEED={}): {}
  last events:", seed, seed, msg);
        for l in t {
            eprintln!("    {}", l);
        }
    }
    assert!(f.is_empty(), "stress failed for seeds {:?}", f.iter().map(|x| x.0).collect::<Vec<_>>());
}

// ---- minimal repros of what stress_random_events found (product bugs; #[ignore] until fixed, run with --ignored) ----

fn rw() -> SW {
    let w = SW::new(1, Arc::new(Mutex::new(vec![])));
    set_active(&w.p, "Main").unwrap();
    w
}

fn r_item(w: &SW, id: u32, body: &str) {
    let item = crate::workshop::content_dir(&w.p).unwrap().join(id.to_string());
    put(&item.join("MISERY/Binaries/Win64/ue4ss/Mods/WsR/Scripts/main.lua"), body);
}

/// BUG 1 (workshop.rs sync, `changed` test at the copy step): the record is per item, not per build. An item updated while another
/// build was live is recorded as current, so the older copy inside a stored build is never refreshed after switching back to it.
#[test]
fn repro_workshop_update_missed_by_stored_build() {
    let w = rw();
    build_create(&w.p, &json!("Alt"), "clean").unwrap();
    r_item(&w, 11, "v1");
    crate::workshop::sync(&w.ctx, &w.p).unwrap(); // Main gets v1
    build_switch(&w.ctx, &w.p, "Alt").unwrap();
    r_item(&w, 11, "v2 longer");
    crate::workshop::sync(&w.ctx, &w.p).unwrap(); // Alt gets v2, the record now says v2
    build_switch(&w.ctx, &w.p, "Main").unwrap();
    crate::workshop::sync(&w.ctx, &w.p).unwrap();
    assert_eq!(fs::read_to_string(w.p.mods.join("WsR/Scripts/main.lua")).unwrap(), "v2 longer", "Main still has the old Workshop copy");
}

/// BUG 2 (server.rs profile/load, legacy branch): an old-format profile {mod: on} is applied without the guards share::import has:
/// LiveLua gets switched on and BPModLoaderMod off.
#[test]
fn repro_legacy_profile_ignores_system_mod_guards() {
    let w = rw();
    w.ctx.cfg_edit(|c| {
        c.insert("profiles".into(), json!({"old": {"LiveLua": true, "BPModLoaderMod": false, "ModA": false}}));
        Ok(())
    }).unwrap();
    let (c, _) = crate::server::post(&w.ctx, "/api/profile/load", &json!({"name": "old"}));
    assert_eq!(c, 200);
    let st = read_modstxt(&w.p).unwrap().1;
    assert_eq!(st.get("LiveLua"), Some(&false), "LiveLua was switched on by a profile");
    assert_eq!(st.get("BPModLoaderMod"), Some(&true), "BPModLoaderMod was switched off by a profile");
}

/// BUG 3 (server.rs profile/load vs share/import): /api/share/import apply=true refuses while the game runs, the profile load that
/// applies the very same code does not.
#[test]
fn repro_profile_load_while_game_running() {
    let w = rw();
    crate::server::post(&w.ctx, "/api/profile/save", &json!({"name": "p"}));
    crate::server::post(&w.ctx, "/api/toggle", &json!({"name": "ModA", "on": false}));
    w.running.store(true, Ordering::SeqCst);
    let code = crate::share::export(&w.p).unwrap();
    let (ci, _) = crate::server::post(&w.ctx, "/api/share/import", &json!({"code": code, "apply": true}));
    assert_eq!(ci, 409, "import is guarded");
    let (c, _) = crate::server::post(&w.ctx, "/api/profile/load", &json!({"name": "p"}));
    assert_ne!(c, 200, "profile load changed mods.txt/paks while the game runs");
}

/// BUG 4 (workshop.rs delete_mod, trash dir = whole-second stamp): two deletes of the same pak within one second land in the same
/// _trash/<stamp>/Paks folder and the second rename replaces the first file: the first version is gone for good.
#[test]
fn repro_same_second_pak_delete_overwrites_trash() {
    let mut w = rw();
    let mut hit = false;
    for _ in 0..30 {
        w.pak_files(".", "Dup_P", false, false);
        let a = crate::workshop::delete_mod(&w.ctx, &w.p, "pak", ".", "Dup_P").unwrap();
        w.pak_files(".", "Dup_P", false, false); // e.g. reinstalled / brought back by a build switch
        let b = crate::workshop::delete_mod(&w.ctx, &w.p, "pak", ".", "Dup_P").unwrap();
        if a == b {
            hit = true;
            break;
        }
    }
    assert!(hit, "never got two deletes inside one second");
    let now = w.scan(&w.p.game);
    for (t, what) in &w.seen {
        assert!(now.contains(t), "LOST {} ({})", t, what);
    }
}

/// BUG 5 (diag.rs bisect_start): nothing stops a second start while a search is open (the route has no guard either). The new
/// `saved` is the half-switched-off state, so stopping restores a state with mods off that the user had on.
#[test]
fn repro_second_bisect_start_loses_saved_state() {
    let w = rw();
    let before = w.on_map();
    crate::server::post(&w.ctx, "/api/bisect/start", &json!({}));
    crate::server::post(&w.ctx, "/api/bisect/start", &json!({}));
    crate::server::post(&w.ctx, "/api/bisect/stop", &json!({}));
    assert_eq!(w.on_map(), before, "mods that were on before the first start are still off after stop");
}

/// BUG 6 (diag.rs bisect_answer): an answer that arrives after the search is done (a double click on the last button) is processed
/// again: with `confirm` set it re-runs the verdict and can turn "culprit ModB" into "no single culprit".
#[test]
fn repro_extra_bisect_answer_flips_verdict() {
    let w = rw();
    bisect_start(&w.ctx, &w.p).unwrap();
    let verdict = loop {
        let b = Bisect::from_value(&bisect_state(&w.ctx));
        if let Some(d) = b.done {
            break d;
        }
        // the "game" is broken while ModB is enabled
        let works = !read_modstxt(&w.p).unwrap().1["ModB"];
        bisect_answer(&w.ctx, &w.p, works).unwrap();
    };
    assert_eq!(verdict, "ModB");
    bisect_answer(&w.ctx, &w.p, true).unwrap(); // the second click of a double click
    assert_eq!(Bisect::from_value(&bisect_state(&w.ctx)).done.as_deref(), Some("ModB"), "the verdict changed after it was final");
}

/// BUG 7 (core.rs set_vanilla): with no dwmapi.dll (UE4SS not installed) "clean game on" still switches every pak off and records
/// them, but is_vanilla() stays false, so "off" does nothing and the paks stay off.
#[test]
fn repro_vanilla_without_dll_strands_paks() {
    let w = rw();
    fs::remove_file(w.p.win64.join("dwmapi.dll")).unwrap();
    let before: Vec<_> = paks(&w.p).iter().filter(|x| x.on).map(|x| x.name.clone()).collect();
    assert!(!before.is_empty());
    set_vanilla(&w.ctx, &w.p, true).unwrap();
    set_vanilla(&w.ctx, &w.p, false).unwrap();
    let after: Vec<_> = paks(&w.p).iter().filter(|x| x.on).map(|x| x.name.clone()).collect();
    assert_eq!(after, before, "paks stayed off after Clean game was turned off");
}

/// NOTE 8 (builds.rs build_delete): the one place where a delete is permanent (remove_dir_all, not _trash). A mod that lives only in
/// that build is gone; stress_random_events exempts it and counts it.
#[test]
#[ignore = "NOTE: build_delete is a permanent remove_dir_all, mods that exist only in that build are not moved to _trash"]
fn repro_build_delete_is_not_recoverable() {
    let mut w = rw();
    build_create(&w.p, &json!("Alt"), "copy").unwrap();
    build_switch(&w.ctx, &w.p, "Alt").unwrap();
    w.lua_files("OnlyInAlt");
    build_switch(&w.ctx, &w.p, "Main").unwrap();
    build_delete(&w.p, "Alt").unwrap();
    let now = w.scan(&w.p.game);
    for (t, what) in &w.seen {
        assert!(now.contains(t), "LOST {} ({}) after build_delete", t, what);
    }
}

// ---------- worlds, backups, packing ----------
mod worlds_t {
    use super::*;
    use crate::worlds::*;
    const META_FX: &[u8] = include_bytes!("fixtures/meta.sav");

    fn with_meta(f: &Fx, slots: &[&str]) -> std::path::PathBuf {
        let sv = saves_dir(&f.p);
        let mut m = Meta::parse(META_FX).unwrap();
        m.items.retain(|i| slots.contains(&i.0.as_str()));
        fs::write(sv.join(META), m.build()).unwrap();
        for s in slots { fs::write(sv.join(format!("{}.sav", s)), format!("data {}", s)).unwrap(); }
        sv
    }

    #[test]
    fn meta_parse_rebuild_and_garbage() {
        let m = Meta::parse(META_FX).unwrap();
        let names: Vec<&str> = m.items.iter().map(|i| i.0.as_str()).collect();
        assert_eq!(names, ["Alpha", "Alpha_Auto", "Мир", "Мир_Auto", "Beta"]);
        assert_eq!(m.build(), META_FX);
        // any cut or flipped byte: an error, never a panic
        for n in (0..META_FX.len()).step_by(7) { assert!(Meta::parse(&META_FX[..n]).is_err()); }
        for i in (0..META_FX.len()).step_by(13) {
            let mut d = META_FX.to_vec();
            d[i] ^= 0xff;
            let _ = Meta::parse(&d);
        }
    }

    #[test]
    fn export_import_roundtrip() {
        let a = fx();
        let sv = with_meta(&a, &["Alpha", "Alpha_Auto", "Мир", "Мир_Auto"]);
        let z = a.root.join("out").join("мир");
        fs::create_dir_all(z.parent().unwrap()).unwrap();
        let file = export(&a.p, "Мир", &path_str(&z)).unwrap();
        assert!(file.ends_with(".zip"));
        let w = worlds(&a.p);
        assert!(w.iter().any(|x| x["name"] == "Мир" && x["listed"] == true && x["auto"] == true));

        let b = fx();
        let sv2 = with_meta(&b, &["Beta"]);
        let r = import(&b.p, &file, false).unwrap();
        assert_eq!(r["world"], "Мир");
        let m = Meta::parse(&fs::read(sv2.join(META)).unwrap()).unwrap();
        assert_eq!(m.items.iter().map(|i| i.0.as_str()).collect::<Vec<_>>(), ["Beta", "Мир", "Мир_Auto"]);
        assert_eq!(fs::read_to_string(sv2.join("Мир.sav")).unwrap(), "data Мир");
        assert!(!backups(&b.p).is_empty(), "a backup comes first");
        // a second import asks; replacing keeps one entry per slot
        assert_eq!(import(&b.p, &file, false).unwrap()["exists"], "Мир");
        import(&b.p, &file, true).unwrap();
        let m = Meta::parse(&fs::read(sv2.join(META)).unwrap()).unwrap();
        assert_eq!(m.items.len(), 3);
        let _ = sv;
        // an archive with only the main save replaces the world and drops the stale autosave
        let c = fx();
        with_meta(&c, &["Мир"]);
        let only = export(&c.p, "Мир", &path_str(&c.root.join("only"))).unwrap();
        import(&b.p, &only, true).unwrap();
        assert!(!sv2.join("Мир_Auto.sav").exists());
        let m = Meta::parse(&fs::read(sv2.join(META)).unwrap()).unwrap();
        assert_eq!(m.items.iter().map(|i| i.0.as_str()).collect::<Vec<_>>(), ["Beta", "Мир"]);
    }

    #[test]
    fn import_rejects_bad_zips() {
        let a = fx();
        let sv = with_meta(&a, &["Beta"]);
        let before = fs::read(sv.join(META)).unwrap();
        let bad = |files: &[(&str, &[u8])]| {
            let d = a.root.join(format!("z{}", files.len() + files[0].0.len()));
            fs::create_dir_all(&d).unwrap();
            for (n, b) in files { fs::write(d.join(n), b).unwrap(); }
            let z = a.root.join(format!("{}.zip", files[0].0.replace('.', "_")));
            make_zip(&z, &d, &files.iter().map(|f| f.0.to_string()).collect::<Vec<_>>()).unwrap();
            import(&a.p, &path_str(&z), true)
        };
        let m = Meta::parse(META_FX).unwrap();
        let blob = |slot: &str| { let r = &m.items.iter().find(|i| i.0 == slot).unwrap().1; let mut v = (r.len() as u32).to_le_bytes().to_vec(); v.extend(r); v };
        assert!(bad(&[("SaveGameMetaData.sav", b"x"), ("world_meta.bin", &blob("Alpha"))]).is_err());
        assert!(bad(&[("Alpha.sav", b"x")]).is_err(), "no metadata");
        assert!(bad(&[("Alpha.sav", b"x"), ("world_meta.bin", &blob("Beta"))]).is_err(), "entry for another world");
        let mut two = blob("Alpha"); two.extend(blob("Beta"));
        assert!(bad(&[("Alpha.sav", b"x"), ("world_meta.bin", &two)]).is_err(), "two worlds");
        assert!(bad(&[("Alpha.sav", b"x"), ("world_meta.bin", b"\xff\xff\xff\x7f")]).is_err());
        assert_eq!(fs::read(sv.join(META)).unwrap(), before);
        assert!(!sv.join("Alpha.sav").exists());
        assert!(check_world("..").is_err() && check_world("a/b").is_err() && check_world("settingssave").is_err() && check_world("Мир 2").is_ok());
    }

    #[test]
    fn restore_oldest_of_twenty() {
        let a = fx();
        let root = crate::builds::broot(&a.p).join("_saves");
        for i in 0..20 { put(&root.join(format!("2026-01-{:02}_00-00-00", i + 1)).join("w.sav"), &format!("v{}", i)); }
        // a restore that died between its renames: SaveGames gone, the only copy in restore_old
        let sv = saves_dir(&a.p);
        fs::rename(&sv, sv.with_file_name("SaveGames.restore_old")).unwrap();
        restore(&a.p, "2026-01-01_00-00-00").unwrap();
        assert_eq!(fs::read_to_string(sv.join("w.sav")).unwrap(), "v0");
        assert!(!sv.join("slot1.sav").exists(), "restore is whole");
        assert!(backups(&a.p).iter().any(|b| b["files"] == 1 && b["worlds"] == 1 && fs::read_to_string(root.join(b["name"].as_str().unwrap()).join("slot1.sav")).is_ok()), "fresh backup of the old state");
        assert!(restore(&a.p, "../x").is_err() && restore(&a.p, "nope").is_err());
        backup_delete(&a.p, "2026-01-02_00-00-00").unwrap();
        assert!(!root.join("2026-01-02_00-00-00").exists());
    }

    #[test]
    fn pack_then_install() {
        let a = fx();
        let mods = vec![json!({"kind": "lua", "name": "ModA"}), json!({"kind": "pak", "dir": ".", "name": "Alpha_P"}), json!({"kind": "pak", "dir": "LogicMods", "name": "Gamma_P"}), json!({"kind": "pak", "dir": "~mods", "name": "Off_P"})];
        let z = crate::install::pack(&a.p, &mods, &path_str(&a.root.join("pack"))).unwrap();
        assert!(crate::install::pack(&a.p, &[json!({"kind": "lua", "name": "../x"})], &path_str(&a.root.join("p2"))).is_err());
        let b = fx();
        fs::remove_dir_all(b.p.mods.join("ModA")).unwrap();
        fs::remove_dir_all(b.p.mods.join("shared")).unwrap();
        for f in ["Alpha_P.pak", "Alpha_P.ucas", "Alpha_P.utoc"] { fs::remove_file(b.p.paks.join(f)).unwrap(); }
        fs::remove_dir_all(b.p.paks.join("LogicMods")).unwrap();
        fs::remove_dir_all(b.p.paks.join("~mods")).unwrap();
        crate::install::install(&b.p, "pack.zip", &fs::read(&z).unwrap(), true).unwrap();
        assert_eq!(fs::read_to_string(b.p.mods.join("ModA/data.bin")).unwrap(), "ModA");
        assert_eq!(fs::read_to_string(b.p.mods.join("ModA/config.ini")).unwrap(), "[x]\nk=1\n");
        assert_eq!(fs::read_to_string(b.p.mods.join("shared/lib.lua")).unwrap(), "-- lib");
        for f in ["Alpha_P.pak", "Alpha_P.ucas", "Alpha_P.utoc", "Off_P.pak"] { assert!(b.p.paks.join("~mods").join(f).is_file(), "{}", f); }
        assert!(b.p.paks.join("LogicMods/Gamma_P.pak").is_file());
    }

    #[test]
    fn conflicts_found() {
        let a = fx();
        put(&a.p.paks.join("~mods/Alpha_P_v2.pak"), "new");
        put(&a.p.mods.join("ModB/Scripts/main.lua"), "RegisterHook(\"/Script/Engine.PlayerController:ClientRestart\", f)");
        put(&a.p.mods.join("ModC/Scripts/x.lua"), "RegisterHook('/Script/Engine.PlayerController:ClientRestart', g)");
        let c = crate::lint::conflicts(&a.p);
        assert!(c.iter().any(|x| x["kind"] == "pak" && x["mods"].as_array().unwrap().len() == 2));
        assert!(c.iter().any(|x| x["kind"] == "hook" && x["mods"] == json!(["ModB", "ModC"])));
    }

}

#[test]
fn done_search_stop_keeps_the_mod_the_player_switched_off() {
    let w = rw();
    bisect_start(&w.ctx, &w.p).unwrap();
    loop {
        let b = Bisect::from_value(&bisect_state(&w.ctx));
        if b.done.is_some() { break; }
        let works = !read_modstxt(&w.p).unwrap().1["ModB"];
        bisect_answer(&w.ctx, &w.p, works).unwrap();
    }
    crate::server::post(&w.ctx, "/api/toggle", &json!({"name": "ModB", "on": false}));
    bisect_stop(&w.ctx, &w.p).unwrap();
    assert_eq!(read_modstxt(&w.p).unwrap().1["ModB"], false);
}

#[test]
fn move_swaps_with_the_named_neighbour() {
    let f = fx();
    let ctx = Arc::new(f.ctx);
    let (c, _) = crate::server::post(&ctx, "/api/move", &json!({"name": "ModA", "with": "ModC"}));
    assert_eq!(c, 200);
    assert_eq!(read_modstxt(&f.p).unwrap().0, ["BPModLoaderMod", "ModC", "ModB", "ModA"]);
}

#[test]
fn zip_update_keeps_old_files_and_system_mods() {
    let f = fx();
    put(&f.p.mods.join("ModA/key.txt"), "F9");
    put(&f.p.mods.join("Keybinds/Scripts/main.lua"), "mine");
    let src = f.root.join("src");
    put(&src.join("ModA/Scripts/main.lua"), "-- v2");
    put(&src.join("Keybinds/Scripts/main.lua"), "bundled");
    put(&src.join("LiveLua/Scripts/main.lua"), "live");
    let zip = f.root.join("u.zip");
    assert!(std::process::Command::new("tar").arg("-a").arg("-cf").arg(&zip).arg("-C").arg(&src).args(["ModA", "Keybinds", "LiveLua"]).status().unwrap().success());
    crate::install::install(&f.p, "u.zip", &fs::read(&zip).unwrap(), true).unwrap();
    assert_eq!(fs::read_to_string(f.p.mods.join("ModA/Scripts/main.lua")).unwrap(), "-- v2");
    assert_eq!(fs::read_to_string(f.p.mods.join("ModA/key.txt")).unwrap(), "F9");
    assert_eq!(fs::read_to_string(f.p.mods.join("Keybinds/Scripts/main.lua")).unwrap(), "mine");
    assert!(!f.p.mods.join("LiveLua").exists());
}


#[test]
fn config_save_keeps_cp1251_bytes_first_backup_and_sections() {
    let f = fx();
    let orig: &[u8] = b"; \xcf\xf0\x85\xe8\xe2\xe5\xf2\n[a]\nk=1\n[b]\nk=2\n";
    let ini = f.p.mods.join("ModC/config.ini");
    fs::write(&ini, orig).unwrap();
    let keys: Vec<String> = read_config(&f.p, "ModC").unwrap()["fields"].as_array().unwrap().iter().map(|x| x["key"].as_str().unwrap().to_string()).collect();
    assert_eq!(keys, ["a|k", "b|k"]);
    let mut v = Map::new();
    v.insert("a|k".into(), json!("5"));
    write_config(&f.p, "ModC", &v).unwrap();
    v.insert("a|k".into(), json!("6"));
    write_config(&f.p, "ModC", &v).unwrap();
    assert_eq!(fs::read(&ini).unwrap(), b"; \xcf\xf0\x85\xe8\xe2\xe5\xf2\n[a]\nk=6\n[b]\nk=2\n");
    assert_eq!(fs::read(f.p.mods.join("ModC/config.ini.launcher_bak")).unwrap(), orig);
}

fn zip_of(f: &Fx, src: &Path, name: &str, items: &[&str]) -> Vec<u8> {
    let zip = f.root.join(name);
    assert!(std::process::Command::new("tar").arg("-a").arg("-cf").arg(&zip).arg("-C").arg(src).args(items).status().unwrap().success());
    fs::read(zip).unwrap()
}

#[test]
fn mod_list_without_ue4ss_is_empty() {
    let f = fx();
    fs::remove_dir_all(&f.p.mods).unwrap();
    assert!(mod_list(&f.p).unwrap().iter().all(|m| m["kind"] == "pak")); // no Lua mods, paks still listed
}

#[test]
fn api_game_rejects_a_wrong_folder_and_goes_up_from_the_inner_one() {
    let f = fx();
    let game = f.root.join("g2");
    fs::create_dir_all(game.join("MISERY/Binaries/Win64")).unwrap();
    fs::create_dir_all(f.root.join("empty")).unwrap();
    let ctx = Arc::new(f.ctx);
    let (c, v) = crate::server::post(&ctx, "/api/game", &json!({"path": path_str(&f.root.join("empty"))}));
    assert_eq!(c, 500, "{}", v);
    assert_ne!(ctx.load_cfg()["game"], json!(path_str(&game)));
    // the inner MISERY folder, pasted with quotes as Explorer "Copy as path" gives it
    let (c, v) = crate::server::post(&ctx, "/api/game", &json!({"path": format!("\"{}\" ", path_str(&game.join("MISERY")))}));
    assert_eq!(c, 200, "{}", v);
    assert_eq!(ctx.load_cfg()["game"], json!(path_str(&game)));
}

#[test]
fn corrupt_settings_are_kept_as_bad_and_not_overwritten() {
    let f = fx();
    fs::write(&f.ctx.cfg_path, b"{ not json").unwrap();
    assert!(f.ctx.load_cfg().is_empty());
    let bad = f.ctx.cfg_path.with_file_name("settings.json.bad");
    assert_eq!(fs::read(&bad).unwrap(), b"{ not json");
    f.ctx.cfg_edit(|c| { c.insert("x".into(), json!(1)); Ok(()) }).unwrap();
    assert_eq!(fs::read(&bad).unwrap(), b"{ not json");
}

#[test]
fn second_launcher_finds_the_mutex_taken() {
    use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS};
    assert!(single_instance());
    let key: String = std::env::var("APPDATA").unwrap_or_default().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
    let name: Vec<u16> = format!(r"Local\MiseryLauncher_{}", key).encode_utf16().chain(Some(0)).collect();
    let h = unsafe { windows_sys::Win32::System::Threading::CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
    assert!(!h.is_null() && unsafe { GetLastError() } == ERROR_ALREADY_EXISTS);
    unsafe { CloseHandle(h) };
}

#[test]
fn search_without_suspects_is_refused() {
    let f = fx();
    put(&f.p.modstxt, "BPModLoaderMod : 1\n");
    for d in ["ModA", "ModB", "ModC"] { fs::remove_dir_all(f.p.mods.join(d)).unwrap(); }
    for d in ["~mods", "LogicMods"] { fs::remove_dir_all(f.p.paks.join(d)).unwrap(); }
    for e in ["pak", "ucas", "utoc"] { fs::remove_file(f.p.paks.join(format!("Alpha_P.{}", e))).unwrap(); }
    assert!(bisect_start(&f.ctx, &f.p).is_err());
    assert!(!f.ctx.load_cfg().contains_key("bisect"));
}

#[test]
fn clean_game_is_refused_during_a_search() {
    let f = fx();
    bisect_start(&f.ctx, &f.p).unwrap();
    let ctx = Arc::new(f.ctx);
    assert_eq!(crate::server::post(&ctx, "/api/vanilla", &json!({"on": true})).0, 409);
}

#[test]
fn game_settings_are_refused_while_the_game_runs() {
    let mut f = fx();
    f.ctx.hooks.running = Box::new(|| true);
    let ctx = Arc::new(f.ctx);
    assert_eq!(crate::server::post(&ctx, "/api/config/set", &json!({"name": "__game", "values": {}})).0, 409);
}

#[test]
fn raw_python_errors_do_not_reach_the_player() {
    let f = fx();
    let ctx = Arc::new(f.ctx);
    let (_, v) = crate::server::post(&ctx, "/api/toggle", &json!({}));
    assert!(!v["error"].as_str().unwrap().starts_with('\''), "{}", v);
    assert!(py_float(&json!([])).unwrap_err().contains("число"));
}

#[test]
fn hand_made_save_backup_is_never_pruned() {
    let f = fx();
    crate::server::post(&Arc::new(Ctx::new(f.ctx.cfg_path.clone(), f.root.join("local"), Hooks::real())), "/api/saves/backup", &json!({}));
    let kept: Vec<String> = list_names(&broot(&f.p).join("_saves")).into_iter().filter(|n| n.ends_with(".keep")).collect();
    assert_eq!(kept.len(), 1);
    for _ in 0..25 { backup_saves(&f.p).unwrap(); }
    let root = broot(&f.p).join("_saves");
    assert!(root.join(kept[0].trim_end_matches(".keep")).is_dir());
    assert_eq!(list_names(&root).iter().filter(|n| !n.ends_with(".keep")).count(), 21);
}

#[test]
fn failed_install_is_rolled_back() {
    let f = fx();
    let src = f.root.join("src");
    put(&src.join("NewMod/Scripts/main.lua"), "-- new");
    put(&src.join("extra_P.pak"), "pak");
    fs::remove_dir_all(f.p.paks.join("~mods")).unwrap();
    put(&f.p.paks.join("~mods"), "a file where the folder should be"); // the pak step fails after the mod was copied
    let z = zip_of(&f, &src, "m.zip", &["NewMod", "extra_P.pak"]);
    assert!(crate::install::install(&f.p, "m.zip", &z, true).is_err());
    assert!(!f.p.mods.join("NewMod").exists());
}

#[test]
fn two_versions_of_a_pak_in_one_archive_both_install() {
    let f = fx();
    let src = f.root.join("src");
    put(&src.join("Foo_0_1_P.pak"), "1");
    put(&src.join("Foo_0_2_P.pak"), "2");
    let z = zip_of(&f, &src, "p.zip", &["Foo_0_1_P.pak", "Foo_0_2_P.pak"]);
    crate::install::install(&f.p, "p.zip", &z, true).unwrap();
    assert!(f.p.paks.join("~mods/Foo_0_1_P.pak").is_file() && f.p.paks.join("~mods/Foo_0_2_P.pak").is_file());
}

#[test]
fn top_level_shared_folder_next_to_a_mod_is_installed() {
    let f = fx();
    let src = f.root.join("src");
    put(&src.join("ModX/Scripts/main.lua"), "-- x");
    put(&src.join("shared/lib2.lua"), "-- lib2");
    let z = zip_of(&f, &src, "s.zip", &["ModX", "shared"]);
    crate::install::install(&f.p, "s.zip", &z, true).unwrap();
    assert!(f.p.mods.join("shared/lib2.lua").is_file() && f.p.mods.join("ModX/Scripts/main.lua").is_file());
}
