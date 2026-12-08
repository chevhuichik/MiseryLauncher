// The JSON API the window calls in-process, plus the embedded web/ art.
use crate::builds::*;
use crate::core::*;
use crate::tr;
use crate::diag::*;
use crate::util::*;
use include_dir::{include_dir, Dir};
use serde_json::{json, Value};
use std::sync::atomic::Ordering;
use std::path::PathBuf;
use std::sync::Arc;
use std::thread;

pub static WEB: Dir = include_dir!("$CARGO_MANIFEST_DIR/web");
/// Game textures and fonts are not in the public build: they come from <settings folder>/art
/// or from the MiseryKit Workshop item (launcher_art folder, which the sync never copies into the game).
pub const KIT_ITEM: &str = "3852381147";
pub(crate) fn art_file(ctx: &Ctx, rel: &str) -> Option<Vec<u8>> {
    if !(rel.starts_with("img/") || rel.starts_with("fonts/")) { return None }
    let mut dirs = vec![];
    if let Some(d) = ctx.cfg_path.parent() { dirs.push(d.join("art")); }
    if let Some(w) = ctx.paths().as_ref().and_then(crate::workshop::content_dir) { dirs.push(w.join(KIT_ITEM).join("launcher_art")); }
    dirs.iter().find_map(|d| std::fs::read(d.join(rel)).ok())
}
pub static UE4SS_BASE: Dir = include_dir!("$CARGO_MANIFEST_DIR/ue4ss_base");

fn key_err(k: &str) -> String {
    tr!("нет поля «{}»", "missing field '{}'", k)
}

struct A<'a>(&'a Value);

impl A<'_> {
    fn v(&self, k: &str) -> R<&Value> {
        match self.0 {
            Value::Object(m) => m.get(k).ok_or_else(|| key_err(k)),
            _ => Err(tr!("запрос должен быть объектом", "the request must be an object").into()),
        }
    }
    fn s(&self, k: &str) -> R<String> {
        self.v(k).map(py_str)
    }
    fn on(&self, k: &str) -> R<bool> {
        self.v(k).map(truthy)
    }
    fn get(&self, k: &str) -> Option<&Value> {
        self.0.get(k)
    }
}

pub fn state(ctx: &Ctx, p: &Paths) -> R<Value> {
    let mut profs: Vec<String> = ctx.load_cfg().get("profiles").and_then(|v| v.as_object().map(|m| m.keys().cloned().collect())).unwrap_or_default();
    profs.sort();
    let runs: Vec<Value> = ctx.load_cfg().get("runs").and_then(|r| r.as_array().cloned()).unwrap_or_default();
    let runs: Vec<Value> = runs[runs.len().saturating_sub(10)..].iter().rev().cloned().collect();
    let jr: Vec<Value> = ctx.load_cfg().get("journal").and_then(|r| r.as_array().cloned()).unwrap_or_default().into_iter().rev().map(journal_lang).collect();
    let a = lk(&ctx.auto);
    let auto = json!({"running": a.running, "status": a.status, "symptom": a.symptom, "history": a.history, "found": a.found});
    drop(a);
    Ok(json!({"paths": p.json(), "mods": crate::workshop::annotate(ctx, mod_list(p)?), "log": analyze(ctx, p), "crashes": crashes(p), "paks": paks(p).iter().map(Pak::json).collect::<Vec<_>>(),
              "running": ctx.game_running(), "profiles": profs, "bisect": bisect_state(ctx), "auto": auto,
              "runs": runs, "journal": jr, "suspects": suspects(ctx), "builds": builds_json(p), "vanilla": is_vanilla(p) || ctx.load_cfg().contains_key("vanilla_paks"),
              "ue4ss": p.win64.join("dwmapi.dll").is_file(), "fork": diyagi_fork(p), "update": crate::update::state(), "autoCheckUpdates": auto_check(ctx), "notify": ctx.load_cfg().get("notify").map(truthy).unwrap_or(true), "lang": crate::i18n::code(),
              "wsUpdated": crate::workshop::UPDATED.lock().map(|u| json!({"n": u.0, "mods": u.1})).unwrap_or(Value::Null),
              "menuKey": std::fs::read_to_string(p.mods.join("MiseryMenu/key.txt")).map(|s| s.trim().to_string()).unwrap_or_default(), "seen": ctx.load_cfg().get("seen").cloned().unwrap_or(Value::Null), "langSet": crate::i18n::setting(),
              "worlds": crate::worlds::worlds(p), "backups": crate::worlds::backups(p), "conflicts": crate::lint::conflicts(p)}))
}

pub fn auto_check(ctx: &Ctx) -> bool {
    ctx.load_cfg().get("autoCheckUpdates").map(truthy).unwrap_or(true)
}

/// action journal shown in the UI: last 100 things the launcher changed, with errors
pub fn journal(ctx: &Ctx, text: &str, err: Option<&str>) {
    let _ = ctx.cfg_edit(|c| {
        let e = c.entry("journal").or_insert_with(|| json!([]));
        if let Value::Array(a) = e {
            a.push(json!({"t": now(), "text": text, "error": err}));
            let n = a.len().saturating_sub(100);
            a.drain(..n);
        }
        Ok(())
    });
}

// entries keep the request, so the text follows the current UI language; older ones only have the text
const JOURNAL_FIXED: [(&str, &str); 4] = [("Запуск игры", "Game started"), ("Установлен UE4SS", "UE4SS installed"),
    ("Запущен автопоиск виновника", "Auto search started"), ("Применён код от другого лаунчера", "Share code applied")];
pub(crate) fn journal_lang(mut e: Value) -> Value {
    let text = match (e.get("url").and_then(|u| u.as_str()), e.get("a")) {
        (Some(u), Some(a)) => describe(u, a),
        _ => e.get("text").and_then(|t| t.as_str())
            .and_then(|t| JOURNAL_FIXED.iter().find(|p| p.0 == t || p.1 == t))
            .map(|p| crate::i18n::pick(*p).to_string()),
    };
    if let (Some(t), Value::Object(m)) = (text, &mut e) { m.insert("text".into(), json!(t)); }
    e
}

fn journal_undo(ctx: &Ctx, text: &str, st: &str) {
    journal(ctx, text, None);
    let _ = ctx.cfg_edit(|c| {
        if let Some(Value::Array(a)) = c.get_mut("journal") {
            if let Some(Value::Object(e)) = a.last_mut() { e.insert("undo".into(), json!(st)); }
        }
        Ok(())
    });
}

fn describe(url: &str, a: &Value) -> Option<String> {
    let s = |k: &str| a.get(k).map(py_str).unwrap_or_default();
    let on = |k: &str| if a.get(k).map(truthy).unwrap_or(false) { tr!("включён", "on") } else { tr!("выключен", "off") };
    Some(match url {
        "/api/toggle" => tr!("Мод {} {}", "Mod {} {}", s("name"), on("on")),
        "/api/pak" => tr!("Пак {} {}", "Pak {} {}", s("name"), on("on")),
        "/api/launch" => tr!("Запуск игры", "Game started").into(),
        "/api/profile/save" => tr!("Сохранён профиль «{}»", "Profile \"{}\" saved", s("name")),
        "/api/profile/load" => tr!("Включён профиль «{}»", "Profile \"{}\" loaded", s("name")),
        "/api/profile/delete" => tr!("Удалён профиль «{}»", "Profile \"{}\" deleted", s("name")),
        "/api/build/create" => tr!("Создана сборка «{}»", "Build \"{}\" created", s("name")),
        "/api/build/switch" => tr!("Включена сборка «{}»", "Switched to build \"{}\"", s("name")),
        "/api/build/delete" => tr!("Удалена сборка «{}»", "Build \"{}\" deleted", s("name")),
        "/api/vanilla" => tr!("Чистая игра {}", "Clean game {}", if a.get("on").map(truthy).unwrap_or(false) { tr!("включена", "on") } else { tr!("выключена", "off") }),
        "/api/ue4ss" => tr!("Установлен UE4SS", "UE4SS installed").into(),
        "/api/ue4ss/unfork" => tr!("UE4SS от Diyagi заменён обычным", "Diyagi's UE4SS replaced with the regular one").into(),
        "/api/config/set" => tr!("Изменены настройки {}", "Settings changed: {}", s("name")),
        "/api/config/reset" => tr!("Настройки {} сброшены к заводским", "Settings of {} reset to defaults", s("name")),
        "/api/saves/backup" => tr!("Копия сохранений в MiseryBuilds/_saves", "Saves copied to MiseryBuilds/_saves").into(),
        "/api/saves/restore" => tr!("Сохранения восстановлены из копии {}", "Saves restored from backup {}", s("name")),
        "/api/saves/delete" => tr!("Удалена копия сохранений {}", "Save backup {} deleted", s("name")),
        "/api/world/export" => tr!("Мир {} упакован в архив", "World {} exported", s("name")),
        "/api/world/import" => tr!("Импорт мира из {}", "World imported from {}", s("file")),
        "/api/mods/pack" => tr!("Моды упакованы в {}", "Mods packed to {}", s("dest")),
        "/api/auto/start" => tr!("Запущен автопоиск виновника", "Auto search started").into(),
        "/api/share/import" if a.get("apply").map(truthy).unwrap_or(false) => tr!("Применён код от другого лаунчера", "Share code applied").into(),
        "/api/install/undo" => tr!("Откат установки {}", "Install {} undone", s("stamp")),
        "/api/build/take" => tr!("Мод {} взят из сборки «{}»", "Mod {} taken from build \"{}\"", s("name"), s("build")),
        "/api/mod/delete" => tr!("Удалён мод {} (в корзину)", "Mod {} deleted (to the trash)", s("name")),
        _ => return None,
    })
}

fn conflict(m: &str) -> (u16, Value) {
    (409, json!({"error": m}))
}

/// POST /api/...: returns (status, json body)
pub fn post(ctx: &Arc<Ctx>, url: &str, a: &Value) -> (u16, Value) {
    // the game folder can be set before any game is found (the UI asks for it exactly then)
    if url == "/api/game" {
        return match A(a).s("path").and_then(|g| {
            let g = g.trim().trim_matches('"').trim().to_string();
            let mut gp = PathBuf::from(&g);
            // the inner MISERY folder: go one level up
            if !gp.join("MISERY").is_dir() && gp.join("Binaries").join("Win64").is_dir() {
                if let Some(up) = gp.parent() { gp = up.to_path_buf(); }
            }
            if !gp.join("MISERY").join("Binaries").join("Win64").is_dir() {
                return Err(tr!("В этой папке нет MISERY\\Binaries\\Win64. Укажи папку steamapps\\common\\MISERY.", "No MISERY\\Binaries\\Win64 in this folder. Enter the steamapps\\common\\MISERY folder.").to_string());
            }
            let g = path_str(&gp);
            ctx.cfg_edit(|c| {
                c.insert("game".into(), Value::String(g));
                Ok(())
            })
        }) {
            Ok(()) => (200, json!({"ok": true})),
            Err(e) => (500, json!({"error": e})),
        };
    }
    // the launcher's own folder (settings.json): opens without a game
    let what0 = a.get("what").and_then(|w| w.as_str());
    if url == "/api/open" && matches!(what0, Some("launcher") | Some("discord")) {
        let dir = if what0 == Some("discord") { "https://discord.gg/XB27nrbFeJ".to_string() } else { ctx.cfg_path.parent().map(path_str).unwrap_or_default() };
        return match shell_open(&dir) {
            Ok(_) => (200, json!({"ok": true})),
            Err(e) => (500, json!({"error": e.to_string()})),
        };
    }
    match url {
        "/api/update/check" => {
            return match crate::update::check() {
                Ok(v) => (200, json!({"latest": v})),
                Err(e) => (502, json!({"error": e})),
            }
        }
        "/api/update/apply" => {
            return match crate::update::apply() {
                Ok(()) => {
                    thread::spawn(|| std::process::exit(0));
                    (200, json!({"ok": true}))
                }
                Err(e) => (500, json!({"error": e})),
            }
        }
        "/api/notify" => {
            let on = a.get("on").map(truthy).unwrap_or(true);
            return match ctx.cfg_edit(|c| { c.insert("notify".into(), json!(on)); Ok(()) }) {
                Ok(()) => (200, json!({"ok": true})),
                Err(e) => (500, json!({"error": e})),
            };
        }
        "/api/update/auto" => {
            let on = a.get("on").map(truthy).unwrap_or(true);
            return match ctx.cfg_edit(|c| {
                c.insert("autoCheckUpdates".into(), json!(on));
                Ok(())
            }) {
                Ok(()) => (200, json!({"ok": true})),
                Err(e) => (500, json!({"error": e})),
            };
        }
        _ => {}
    }
    if url == "/api/lang" {
        let l = crate::i18n::norm(a.get("lang").and_then(|v| v.as_str()).unwrap_or(""));
        return match ctx.cfg_edit(|c| {
            c.insert("lang".into(), json!(l));
            Ok(())
        }) {
            Ok(()) => {
                crate::i18n::set(l);
                (200, json!({"ok": true}))
            }
            Err(e) => (500, json!({"error": e})),
        };
    }
    let p = match ctx.paths() {
        Some(p) => p,
        None => return (400, json!({"error": tr!("Игра не найдена", "Game not found")})),
    };
    let res = route(ctx, &p, url, a);
    if let Some(what) = describe(url, a) {
        match &res {
            Ok(_) => journal(ctx, &what, None),
            Err(ErrMsg(e)) | Err(Err409(e)) => journal(ctx, &what, Some(e)),
            Err(Err404) => {}
        }
        if !matches!(res, Err(Err404)) {
            let _ = ctx.cfg_edit(|c| {
                if let Some(Value::Object(e)) = c.get_mut("journal").and_then(|j| j.as_array_mut()).and_then(|a| a.last_mut()) {
                    e.insert("url".into(), json!(url));
                    e.insert("a".into(), a.clone());
                }
                Ok(())
            });
        }
    }
    match res {
        Ok(Some(v)) => (200, v),
        Ok(None) => (200, json!({"ok": true})),
        Err(Err409(m)) => conflict(&m),
        Err(Err404) => (404, json!({"error": "unknown"})),
        Err(ErrMsg(e)) => (500, json!({"error": e})),
    }
}

use Fail::*;
enum Fail {
    Err409(String),
    Err404,
    ErrMsg(String),
}
impl From<String> for Fail {
    fn from(s: String) -> Fail {
        ErrMsg(s)
    }
}
impl From<&str> for Fail {
    fn from(s: &str) -> Fail {
        ErrMsg(s.into())
    }
}

fn route(ctx: &Arc<Ctx>, p: &Paths, url: &str, a: &Value) -> Result<Option<Value>, Fail> {
    let q = A(a);
    match url {
        "/api/toggle" => {
            let (mut order, mut state) = read_modstxt(p)?;
            let name = q.s("name")?;
            let on = q.on("on")?;
            if !order.contains(&name) {
                order.push(name.clone());
            }
            state.insert(name.clone(), on);
            write_modstxt(p, &order, &state)?;
            set_enabled_txt(p, &name, on)?;
        }
        "/api/move" => {
            let (mut order, state) = read_modstxt(p)?;
            let name = q.s("name")?;
            // `with` = the neighbour the player sees; mods missing from mods.txt are added first
            if let Some(o) = a.get("with").and_then(|v| v.as_str()) {
                for n in [&name, &o.to_string()] { if !order.contains(n) { order.push(n.clone()); } }
                let (i, j) = (order.iter().position(|x| *x == name).unwrap(), order.iter().position(|x| x == o).unwrap());
                order.swap(i, j);
                write_modstxt(p, &order, &state)?;
                return Ok(None);
            }
            let d = q.v("dir").map(|v| v.as_i64().or(v.as_f64().map(|f| f as i64)).unwrap_or(0))?;
            let i = order.iter().position(|x| *x == name).ok_or_else(|| tr!("«{}» нет в списке", "'{}' is not in list", name))? as i64;
            let j = std::cmp::max(0, std::cmp::min(order.len() as i64 - 1, i + d)) as usize;
            order.swap(i as usize, j);
            write_modstxt(p, &order, &state)?;
        }
        "/api/pak" => toggle_pak(p, &q.s("dir")?, &q.s("name")?, q.on("on")?)?,
        "/api/launch" => {
            let _ = crate::workshop::sync(ctx, p); // a failed copy must not block the game
            (ctx.hooks.launch)()?
        }
        "/api/saves/backup" => { backup_saves(p)?; crate::builds::keep_newest_backup(p); }
        "/api/saves/restore" | "/api/world/import" if ctx.game_running() => return Err(Err409(tr!("Сначала закрой игру", "Close the game first").into())),
        "/api/saves/restore" => crate::worlds::restore(p, &q.s("name")?)?,
        "/api/saves/delete" => crate::worlds::backup_delete(p, &q.s("name")?)?,
        "/api/world/export" => return Ok(Some(json!({"file": crate::worlds::export(p, &q.s("name")?, &q.s("dest")?)?}))),
        "/api/world/import" => return Ok(Some(crate::worlds::import(p, &q.s("file")?, q.get("replace").map(truthy).unwrap_or(false))?)),
        "/api/mods/pack" => return Ok(Some(json!({"file": crate::install::pack(p, q.v("mods")?.as_array().map(|a| a.as_slice()).unwrap_or(&[]), &q.s("dest")?)?}))),
        "/api/workshop/sync" => return Ok(Some(crate::workshop::sync(ctx, p)?)),
        "/api/menukey" => {
            let k = q.s("key")?;
            if k.is_empty() || k.len() > 12 || !k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                return Err(key_err(&k).into());
            }
            let d = p.mods.join("MiseryMenu");
            if !d.is_dir() { return Err(tr!("Мод MiseryMenu не установлен", "MiseryMenu is not installed").into()) }
            std::fs::write(d.join("key.txt"), k.to_ascii_uppercase()).map_err(e2s)?;
        }
        "/api/seen" => {
            let v = q.v("list")?.clone();
            ctx.cfg_edit(|c| { c.insert("seen".into(), v); Ok(()) })?;
        }
        "/api/build/take" => crate::builds::build_take(p, &q.s("build")?, &q.s("name")?)?,
        "/api/clipboard" => return Ok(Some(json!({"text": crate::notify::clipboard_text()}))),
        "/api/mod/delete" => {
            let to = crate::workshop::delete_mod(ctx, p, &q.get("kind").map(py_str).unwrap_or_default(), &q.get("dir").map(py_str).unwrap_or_default(), &q.s("name")?)?;
            return Ok(Some(json!({"trash": to})));
        }
        "/api/open" => {
            let what = q.s("what")?;
            let t = if what != "config" {
                match what.as_str() {
                    "mods" => p.mods.clone(),
                    "game" => p.game.clone(),
                    "paks" => p.paks.clone(),
                    "log" => p.log.clone(),
                    "ue4ss_ini" => p.ue4ss.join("UE4SS-settings.ini"),
                    "crashes" => p.crashes.clone(),
                    "savegames" => crate::worlds::saves_dir(p),
                    "saves" => { let d = broot(p).join("_saves"); let _ = std::fs::create_dir_all(&d); d }
                    "moddir" => p.mods.join(q.s("name")?),
                    _ => return Err(key_err(&what).into()),
                }
            } else {
                p.mods.join(q.s("name")?).join("config.ini")
            };
            shell_open(&path_str(&t))?;
        }
        "/api/profile/save" => {
            let name = q.s("name")?;
            // a profile is a share code: mods (enabled.txt too), paks and settings, applied with the same rules
            let code = crate::share::export(p)?;
            ctx.cfg_edit(|c| {
                let e = c.entry("profiles").or_insert_with(|| json!({}));
                if let Value::Object(o) = e {
                    o.insert(name, json!(code));
                }
                Ok(())
            })?;
        }
        "/api/profile/load" => {
            let name = q.s("name")?;
            if ctx.game_running() {
                return Err(Err409(tr!("Сначала закрой игру", "Close the game first").into()));
            }
            let prof = ctx.load_cfg().get("profiles").and_then(|v| v.get(&name)).cloned().ok_or_else(|| key_err(&name))?;
            if let Some(code) = prof.as_str() {
                return Ok(Some(crate::share::import(p, code, true)?));
            }
            let (mut order, mut state) = read_modstxt(p)?;
            // old profiles were a bare {mod: on}; new ones are {mods, settings}
            let on = if prof.get("mods").is_some() { prof["mods"].clone() } else { prof.clone() };
            for (n, vals) in prof.get("settings").and_then(|v| v.as_object()).into_iter().flatten() {
                if let (Some(v), Some(_)) = (vals.as_object(), find_cfg(p, n)) { write_config(p, n, v)?; }
            }
            for (k, v) in on.as_object().into_iter().flatten() {
                // same guards as share::import: libraries are never switched off, LiveLua never on
                if (SYSTEM.contains(&k.as_str()) && !truthy(v)) || (k == "LiveLua" && truthy(v)) { continue }
                if !order.contains(k) {
                    order.push(k.clone());
                }
                state.insert(k.clone(), truthy(v));
                set_enabled_txt(p, k, truthy(v))?;
            }
            write_modstxt(p, &order, &state)?;
        }
        "/api/profile/delete" => {
            let name = q.s("name")?;
            ctx.cfg_edit(|c| {
                if let Some(Value::Object(o)) = c.get_mut("profiles") {
                    o.shift_remove(&name);
                }
                Ok(())
            })?;
        }
        "/api/bisect/start" => bisect_start(ctx, p)?,
        "/api/bisect/answer" => bisect_answer(ctx, p, q.on("works")?)?,
        "/api/bisect/stop" => bisect_stop(ctx, p)?,
        "/api/build/create" | "/api/build/switch" | "/api/build/delete" => {
            if ctx.game_running() {
                return Err(Err409(tr!("Сначала закрой игру", "Close the game first").into()));
            }
            if ctx.load_cfg().get("bisect").map(truthy).unwrap_or(false) {
                return Err(Err409(tr!("Сначала закончи поиск сломанного мода", "Finish the broken mod search first").into()));
            }
            if is_vanilla(p) || ctx.load_cfg().contains_key("vanilla_paks") {
                return Err(Err409(tr!("Сначала верни моды (выключи «Чистую игру»)", "Bring the mods back first (turn off Clean game)").into()));
            }
            match url {
                "/api/build/create" => build_create(p, q.v("name")?, &q.get("base").map(py_str).unwrap_or_else(|| "copy".into()))?,
                "/api/build/switch" => build_switch(ctx, p, &q.s("name")?)?,
                _ => build_delete(p, &q.s("name")?)?,
            }
        }
        "/api/auto/start" => {
            if lk(&ctx.auto).running {
                return Err(Err409(tr!("Автопроверка уже идёт", "Auto search is already running").into()));
            }
            if ctx.game_running() {
                return Err(Err409(tr!("Сначала закрой игру", "Close the game first").into()));
            }
            if ctx.load_cfg().get("bisect").map(truthy).unwrap_or(false) || is_vanilla(p) || ctx.load_cfg().contains_key("vanilla_paks") {
                return Err(Err409(tr!("Сначала закончи ручной поиск / верни моды", "Finish the manual search / bring the mods back first").into()));
            }
            let symptom = q.get("symptom").map(py_str).unwrap_or_else(|| "crash".into());
            let settle = match q.get("settle") {
                Some(v) => py_float(v)?.trunc(),
                None => 60.0,
            };
            {
                let mut au = lk(&ctx.auto);
                if au.running {
                    return Err(Err409(tr!("Автопроверка уже идёт", "Auto search is already running").into()));
                }
                au.running = true; // set here, not in the thread, so two quick clicks cannot start two searches
                au.found = None;
            }
            let c2 = ctx.clone();
            thread::spawn(move || auto_search(&c2, &symptom, settle));
        }
        "/api/auto/stop" => ctx.stop.store(true, Ordering::SeqCst),
        "/api/runs/clear" => ctx.cfg_edit(|c| {
            c.shift_remove("runs");
            Ok(())
        })?,
        "/api/vanilla" => {
            if ctx.game_running() {
                return Err(Err409(tr!("Сначала закрой игру", "Close the game first").into()));
            }
            if ctx.load_cfg().get("bisect").map(truthy).unwrap_or(false) {
                return Err(Err409(tr!("Сначала закончи поиск сломанного мода", "Finish the broken mod search first").into()));
            }
            set_vanilla(ctx, p, q.on("on")?)?;
        }
        "/api/ue4ss" => {
            if ctx.game_running() {
                return Err(Err409(tr!("Сначала закрой игру", "Close the game first").into()));
            }
            // a new dwmapi.dll in Clean game would leave the paks off with UE4SS back
            if is_vanilla(p) || ctx.load_cfg().contains_key("vanilla_paks") {
                return Err(Err409(tr!("Сначала верни моды: выключи «Чистую игру»", "Bring the mods back first: switch Clean game off").into()));
            }
            install_ue4ss(p, &UE4SS_BASE)?;
        }
        "/api/ue4ss/unfork" => {
            if ctx.game_running() {
                return Err(Err409(tr!("Сначала закрой игру", "Close the game first").into()));
            }
            remove_fork(p, &UE4SS_BASE)?;
        }
        "/api/install/undo" => {
            if ctx.game_running() {
                return Err(Err409(tr!("Сначала закрой игру", "Close the game first").into()));
            }
            let st = q.s("stamp")?;
            crate::install::undo(p, &st)?;
            ctx.cfg_edit(|c| {
                for e in c.get_mut("journal").and_then(|j| j.as_array_mut()).into_iter().flatten() {
                    if e.get("undo").and_then(|u| u.as_str()) == Some(st.as_str()) { e["undone"] = json!(true); }
                }
                Ok(())
            })?;
        }
        "/api/share/export" => return Ok(Some(json!({"code": crate::share::export(p)?}))),
        "/api/share/import" => {
            let apply = q.get("apply").map(truthy).unwrap_or(false);
            if apply && ctx.game_running() {
                return Err(Err409(tr!("Сначала закрой игру", "Close the game first").into()));
            }
            return Ok(Some(crate::share::import(p, &q.s("code")?, apply)?));
        }
        "/api/config/get" => {
            let name = q.s("name")?;
            return Ok(Some(match ini_set(ctx, p, &name) {
                Some(s) => read_ini_set(&s, &name)?,
                None => { let mut c = read_config(p, &name)?; c["defaults"] = json!(has_defaults(p, &name)); c }
            }));
        }
        "/api/config/reset" => {
            if ctx.game_running() { return Err(Err409(tr!("Сначала закрой игру", "Close the game first").into())); }
            reset_config(p, &q.s("name")?)?;
        }
        "/api/config/set" => {
            let name = q.s("name")?;
            // UE rewrites GameUserSettings.ini when the game quits: a change made now would be lost
            if name == "__game" && ctx.game_running() { return Err(Err409(tr!("Сначала закрой игру: настройки экрана применятся при следующем запуске", "Close the game first: display settings apply on the next start").into())); }
            let vals = q.v("values")?.as_object().cloned().ok_or_else(|| tr!("values должен быть объектом", "values must be an object"))?;
            match ini_set(ctx, p, &name) {
                Some(s) => write_ini_set(&s, &name, &vals)?,
                None => write_config(p, &name, &vals)?,
            }
        }
        _ => return Err(Err404),
    }
    Ok(None)
}

/// what the window shows: the full state, or noGame when the folder is unknown
pub fn get_state(ctx: &Ctx) -> Value {
    match ctx.paths() {
        None => json!({"noGame": true, "lang": crate::i18n::code(), "langSet": crate::i18n::setting()}),
        Some(p) => {
            crate::workshop::sync_if_changed(ctx, &p);
            state(ctx, &p).unwrap_or_else(|e| json!({"error": e}))
        }
    }
}

/// install one dropped or picked file (zip/7z/pak/utoc/ucas); keep = keep the user's settings
pub fn install_file(ctx: &Ctx, name: &str, body: &[u8], keep: bool) -> (u16, Value) {
    let r = ctx.paths().ok_or_else(|| tr!("игра не найдена", "game not found").to_string()).and_then(|p| crate::install::install(&p, name, body, keep));
    match r {
        Ok((v, st)) => { journal_undo(ctx, &tr!("Установлено из {}: {}", "Installed from {}: {}", name, v.join(", ")), &st); (200, json!({"ok": true, "done": v})) }
        Err(e) => { journal(ctx, &tr!("Установка {}", "Install {}", name), Some(&e)); (500, json!({"error": e})) }
    }
}
