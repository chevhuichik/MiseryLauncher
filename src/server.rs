// HTTP: static UI files from the embedded web/ folder plus the JSON API.
use crate::builds::*;
use crate::core::*;
use crate::tr;
use crate::diag::*;
use crate::util::*;
use include_dir::{include_dir, Dir};
use serde_json::{json, Map, Value};
use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::thread;
use tiny_http::{Header, Method, Request, Response, Server};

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
    format!("'{}'", k)
}

struct A<'a>(&'a Value);

impl A<'_> {
    fn v(&self, k: &str) -> R<&Value> {
        match self.0 {
            Value::Object(m) => m.get(k).ok_or_else(|| key_err(k)),
            _ => Err("list indices must be integers or slices, not str".into()),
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
              "runs": runs, "journal": jr, "suspects": suspects(ctx), "builds": builds_json(p), "vanilla": is_vanilla(p),
              "ue4ss": p.win64.join("dwmapi.dll").is_file(), "fork": diyagi_fork(p), "update": crate::update::state(), "autoCheckUpdates": auto_check(ctx), "lang": crate::i18n::code(),
              "wsUpdated": crate::workshop::UPDATED.lock().map(|u| json!({"n": u.0, "mods": u.1})).unwrap_or(Value::Null),
              "menuKey": std::fs::read_to_string(p.mods.join("MiseryMenu/key.txt")).map(|s| s.trim().to_string()).unwrap_or_default(), "seen": ctx.load_cfg().get("seen").cloned().unwrap_or(Value::Null), "langSet": crate::i18n::setting()}))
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
            let et = p.mods.join(&name).join("enabled.txt");
            let off = et.with_file_name("enabled.txt.off");
            if !on && et.is_file() {
                std::fs::rename(&et, &off).map_err(e2s)?; // enabled.txt would load it anyway
            }
            if on && off.is_file() {
                std::fs::rename(&off, &et).map_err(e2s)?;
            }
        }
        "/api/move" => {
            let (mut order, state) = read_modstxt(p)?;
            let name = q.s("name")?;
            let d = q.v("dir").map(|v| v.as_i64().or(v.as_f64().map(|f| f as i64)).unwrap_or(0))?;
            let i = order.iter().position(|x| *x == name).ok_or_else(|| format!("'{}' is not in list", name))? as i64;
            let j = std::cmp::max(0, std::cmp::min(order.len() as i64 - 1, i + d)) as usize;
            order.swap(i as usize, j);
            write_modstxt(p, &order, &state)?;
        }
        "/api/pak" => toggle_pak(p, &q.s("dir")?, &q.s("name")?, q.on("on")?)?,
        "/api/launch" => {
            let _ = crate::workshop::sync(ctx, p); // a failed copy must not block the game
            (ctx.hooks.launch)()?
        }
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
                    _ => return Err(key_err(&what).into()),
                }
            } else {
                p.mods.join(q.s("name")?).join("config.ini")
            };
            shell_open(&path_str(&t))?;
        }
        "/api/profile/save" => {
            let name = q.s("name")?;
            let st = read_modstxt(p)?.1;
            let mut sets = Map::new();
            for n in st.keys() {
                if let Ok(cfg) = read_config(p, n) {
                    let v: Map<String, Value> = cfg["fields"].as_array().into_iter().flatten()
                        .filter_map(|f| Some((f["key"].as_str()?.to_string(), f["value"].clone()))).collect();
                    if !v.is_empty() { sets.insert(n.clone(), Value::Object(v)); }
                }
            }
            ctx.cfg_edit(|c| {
                let on: Map<String, Value> = st.iter().map(|(k, v)| (k.clone(), json!(v))).collect();
                let m: Map<String, Value> = [("mods".to_string(), Value::Object(on)), ("settings".to_string(), Value::Object(sets))].into_iter().collect();
                let e = c.entry("profiles").or_insert_with(|| json!({}));
                if let Value::Object(o) = e {
                    o.insert(name, Value::Object(m));
                }
                Ok(())
            })?;
        }
        "/api/profile/load" => {
            let name = q.s("name")?;
            let prof = ctx.load_cfg().get("profiles").and_then(|v| v.get(&name)).cloned().ok_or_else(|| key_err(&name))?;
            let (mut order, mut state) = read_modstxt(p)?;
            // old profiles were a bare {mod: on}; new ones are {mods, settings}
            let on = if prof.get("mods").is_some() { prof["mods"].clone() } else { prof.clone() };
            for (n, vals) in prof.get("settings").and_then(|v| v.as_object()).into_iter().flatten() {
                if let (Some(v), Some(_)) = (vals.as_object(), find_cfg(p, n)) { write_config(p, n, v)?; }
            }
            for (k, v) in on.as_object().into_iter().flatten() {
                if !order.contains(k) {
                    order.push(k.clone());
                }
                state.insert(k.clone(), truthy(v));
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
            if is_vanilla(p) {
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
            if ctx.load_cfg().get("bisect").map(truthy).unwrap_or(false) || is_vanilla(p) {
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
            set_vanilla(ctx, p, q.on("on")?)?;
        }
        "/api/ue4ss" => {
            if ctx.game_running() {
                return Err(Err409(tr!("Сначала закрой игру", "Close the game first").into()));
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
            let vals = q.v("values")?.as_object().cloned().ok_or("'str' object has no attribute 'items'")?;
            match ini_set(ctx, p, &name) {
                Some(s) => write_ini_set(&s, &name, &vals)?,
                None => write_config(p, &name, &vals)?,
            }
        }
        _ => return Err(Err404),
    }
    Ok(None)
}

fn ctype(name: &str) -> &'static str {
    match Path::new(name).extension().and_then(|e| e.to_str()).unwrap_or("") {
        "html" => "text/html; charset=utf-8",
        "css" => "text/css",
        "js" => "application/javascript",
        "png" => "image/png",
        "ttf" => "font/ttf",
        _ => "application/octet-stream",
    }
}

fn send(req: Request, code: u16, body: Vec<u8>, ct: &str) {
    let r = Response::from_data(body)
        .with_status_code(code)
        .with_header(Header::from_bytes("Content-Type", ct).unwrap())
        .with_header(Header::from_bytes("Cache-Control", "no-store").unwrap());
    let _ = req.respond(r);
}

fn send_json(req: Request, code: u16, v: &Value) {
    send(req, code, serde_json::to_vec(v).unwrap_or_default(), "application/json; charset=utf-8");
}

fn header(req: &Request, name: &str) -> Option<String> {
    req.headers().iter().find(|h| h.field.as_str().as_str().eq_ignore_ascii_case(name)).map(|h| h.value.as_str().to_string())
}

fn host_name(netloc: &str) -> &str { netloc.rsplit_once(':').map_or(netloc, |x| x.0) }
pub(crate) fn local_host(h: Option<&str>) -> bool { matches!(h.map(host_name), Some("127.0.0.1") | Some("localhost")) }
pub(crate) fn local_origin(o: &str) -> bool {
    o.strip_prefix("http://").map_or(false, |rest| !rest.contains('/') && local_host(Some(rest)))
}

fn handle(ctx: &Arc<Ctx>, mut req: Request) {
    let url = req.url().split('?').next().unwrap_or("/").to_string();
    // DNS rebinding: a foreign site resolved to 127.0.0.1 still sends its own name as Host
    // and a page of another local server (other port) must not post here: Origin has to be this exact host:port
    let host = header(&req, "Host");
    if !local_host(host.as_deref()) || header(&req, "Origin").filter(|o| !o.is_empty()).map_or(false, |o| !local_origin(&o) || Some(&o[7..]) != host.as_deref()) {
        return send_json(req, 403, &json!({"error": "forbidden"}));
    }
    match req.method() {
        Method::Get => {
            if url == "/api/state" {
                ctx.ping();
                return match ctx.paths() {
                    None => send_json(req, 200, &json!({"noGame": true, "lang": crate::i18n::code(), "langSet": crate::i18n::setting()})),
                    Some(p) => match { crate::workshop::sync_if_changed(ctx, &p); state(ctx, &p) } {
                        Ok(v) => send_json(req, 200, &v),
                        Err(e) => send_json(req, 500, &json!({"error": e})),
                    },
                };
            }
            let rel = url.trim_start_matches('/');
            let rel = if rel.is_empty() { "index.html" } else { rel };
            if rel.split('/').any(|s| s == ".." || s.is_empty() || s.contains('\\') || s.contains(':')) {
                return send_json(req, 404, &json!({"error": "not found"}));
            }
            match WEB.get_file(rel).map(|f| f.contents().to_vec()).or_else(|| art_file(ctx, rel)) {
                Some(b) => send(req, 200, b, ctype(rel)),
                None => send_json(req, 404, &json!({"error": "not found"})),
            }
        }
        Method::Post => {
            let mut body = vec![];
            let _ = req.as_reader().read_to_end(&mut body);
            if url == "/api/install" {
                let name = header(&req, "X-Name").map(|n| pct_decode(&n)).unwrap_or_default();
                let r = ctx.paths().ok_or_else(|| tr!("игра не найдена", "game not found").to_string()).and_then(|p| crate::install::install(&p, &name, &body, header(&req, "X-Keep").as_deref() != Some("0")));
                return match r {
                    Ok((v, st)) => { journal_undo(ctx, &tr!("Установлено из {}: {}", "Installed from {}: {}", name, v.join(", ")), &st); send_json(req, 200, &json!({"ok": true, "done": v})) }
                    Err(e) => { journal(ctx, &tr!("Установка {}", "Install {}", name), Some(&e)); send_json(req, 500, &json!({"error": e})) }
                };
            }
            let a: Value = if body.is_empty() { json!({}) } else {
                match serde_json::from_slice(&body) {
                    Ok(v) => v,
                    Err(_) => return send_json(req, 400, &json!({"error": "bad json"})),
                }
            };
            let (code, v) = post(ctx, &url, &a);
            send_json(req, code, &v);
        }
        _ => send_json(req, 501, &json!({"error": "unsupported method"})),
    }
}

/// start the server on a random local port with a few worker threads; returns the port
pub fn serve(ctx: Arc<Ctx>) -> Result<u16, String> {
    let srv = Arc::new(Server::http("127.0.0.1:0").map_err(|e| e.to_string())?);
    let port = srv.server_addr().to_ip().map(|a| a.port()).ok_or("no port")?;
    for _ in 0..8 {
        let (s, c) = (srv.clone(), ctx.clone());
        thread::spawn(move || {
            for req in s.incoming_requests() {
                handle(&c, req);
            }
        });
    }
    Ok(port)
}

fn pct_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = vec![];
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) { out.push(v); i += 3; continue; }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}
