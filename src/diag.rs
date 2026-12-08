// Profiles, bisect, run journal and the automatic search.
use crate::builds::active_build;
use crate::core::*;
use crate::tr;
use crate::util::*;
use indexmap::IndexMap;
use serde_json::{json, Map, Value};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

pub struct Bisect {
    pub saved: IndexMap<String, bool>,
    pub suspects: Vec<String>,
    pub all: Vec<String>,
    pub step: i64,
    pub testing: Vec<String>,
    pub done: Option<String>,
    /// the one suspect left: the last run has only it on and must still be broken
    pub confirm: Option<String>,
    /// finished without a culprit (the cause is not a single mod)
    pub none: bool,
}

fn vstrs(v: &Value) -> Vec<String> {
    v.as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default()
}

impl Bisect {
    pub fn from_value(v: &Value) -> Bisect {
        Bisect {
            saved: v["saved"].as_object().map(|m| m.iter().map(|(k, v)| (k.clone(), truthy(v))).collect()).unwrap_or_default(),
            suspects: vstrs(&v["suspects"]),
            all: vstrs(&v["all"]),
            step: v["step"].as_i64().unwrap_or(1),
            testing: vstrs(&v["testing"]),
            done: v["done"].as_str().map(String::from),
            confirm: v["confirm"].as_str().map(String::from),
            none: truthy(&v["none"]),
        }
    }
    pub fn to_value(&self) -> Value {
        let saved: Map<String, Value> = self.saved.iter().map(|(k, v)| (k.clone(), json!(v))).collect();
        json!({"saved": saved, "suspects": self.suspects, "all": self.all, "step": self.step, "testing": self.testing, "done": self.done, "confirm": self.confirm, "none": self.none})
    }
}

pub fn bisect_state(ctx: &Ctx) -> Value {
    ctx.load_cfg().get("bisect").cloned().unwrap_or(Value::Null)
}

/// suspects are Lua mod names or "pak:<dir>|<name>" for pak mods
fn bisect_set(p: &Paths, state: &mut IndexMap<String, bool>, n: &str, on: bool) -> R<()> {
    if let Some(r) = n.strip_prefix("pak:") {
        let (d, name) = r.split_once('|').ok_or("not enough values to unpack (expected 2, got 1)")?;
        toggle_pak(p, d, name, on)
    } else {
        state.insert(n.to_string(), on);
        set_enabled_txt(p, n, on)
    }
}

pub fn bisect_apply(p: &Paths, b: &mut Bisect) -> R<()> {
    let (order, mut state) = read_modstxt(p)?;
    let k = std::cmp::max(1, b.suspects.len() / 2);
    let test: Vec<String> = b.suspects.iter().take(k).cloned().collect();
    for n in &b.suspects.clone() {
        bisect_set(p, &mut state, n, !test.contains(n))?; // the tested half is OFF
    }
    let mut t = test;
    t.sort();
    b.testing = t;
    write_modstxt(p, &order, &state)
}

fn suspect_label(d: &str) -> String {
    match d.strip_prefix("pak:") {
        Some(r) => tr!("{} (пак)", "{} (pak)", r.split_once('|').map(|x| x.1).unwrap_or(r)),
        None => d.to_string(),
    }
}

/// last run of the search: the single suspect on, the rest of the set off
fn bisect_confirm(p: &Paths, b: &mut Bisect) -> R<()> {
    let (order, mut state) = read_modstxt(p)?;
    let c = b.suspects[0].clone();
    for n in &b.all.clone() {
        bisect_set(p, &mut state, n, *n == c)?;
    }
    b.testing = b.all.iter().filter(|n| **n != c).cloned().collect();
    b.testing.sort();
    b.confirm = Some(c);
    write_modstxt(p, &order, &state)
}

pub fn bisect_restore(p: &Paths, b: &Bisect) -> R<()> {
    let (order, mut state) = read_modstxt(p)?;
    for (k, v) in &b.saved {
        state.insert(k.clone(), *v);
    }
    for n in &b.all {
        if n.starts_with("pak:") {
            bisect_set(p, &mut state, n, true)?; // every pak suspect was on when the search started
        } else {
            set_enabled_txt(p, n, true)?; // a suspect started by enabled.txt gets it back
        }
    }
    write_modstxt(p, &order, &state)
}

pub fn bisect_answer(ctx: &Ctx, p: &Paths, works: bool) -> R<()> {
    ctx.cfg_edit(|c| {
        let mut b = match c.get("bisect") {
            Some(v) if !v.is_null() => Bisect::from_value(v),
            _ => return Ok(()),
        };
        if b.done.is_some() {
            return Ok(()); // a late answer (double click) must not reopen a final verdict
        }
        // works with the half off -> the culprit is in that half; still broken -> it is in the other half
        b.suspects = if works { b.testing.clone() } else { b.suspects.iter().filter(|n| !b.testing.contains(n)).cloned().collect() };
        b.step += 1;
        let none_msg = tr!("Одного виноватого мода нет: проблема не связана с модами или нужна пара модов сразу", "No single culprit: the cause is not a mod, or it takes several mods together");
        if let Some(c) = b.confirm.clone() {
            // confirm run (only `c` was on): broken = it is the culprit, fine = it is not
            bisect_restore(p, &b)?;
            b.none = works;
            b.done = Some(if works { none_msg.to_string() } else { suspect_label(&c) });
        } else if b.suspects.is_empty() {
            bisect_restore(p, &b)?; // every answer was "still broken": none of the suspects matters
            b.none = true;
            b.done = Some(none_msg.to_string());
        } else if b.suspects.len() == 1 {
            // narrowed by elimination only: prove it with a run where just this suspect is on
            bisect_confirm(p, &mut b)?;
        } else {
            bisect_apply(p, &mut b)?;
        }
        c.insert("bisect".into(), b.to_value());
        Ok(())
    })
}

/// suspects: Lua mods with a script and every live pak mod
pub fn bisect_start(ctx: &Ctx, p: &Paths) -> R<()> {
    ctx.cfg_edit(|c| {
        if c.get("bisect").map(|v| !v.is_null()).unwrap_or(false) {
            return Ok(()); // keep the original `saved` state of the open search
        }
        let (_, state) = read_modstxt(p)?;
        let ml = mod_list(p)?;
        let on = |m: &Value| m["on"] == true;
        let mut sus: Vec<String> = ml.iter().filter(|m| m["kind"] == "lua" && on(m) && m["system"] == false && m["script"] == true).map(|m| m["name"].as_str().unwrap_or("").to_string()).collect();
        sus.extend(ml.iter().filter(|m| m["kind"] == "pak" && on(m)).map(|m| format!("pak:{}|{}", m["dir"].as_str().unwrap_or(""), m["name"].as_str().unwrap_or(""))));
        if sus.is_empty() { return Err(tr!("Нечего проверять: нет включённых модов со скриптами и паков", "Nothing to check: no enabled script mods or paks").into()); }
        let mut b = Bisect { saved: state, suspects: sus.clone(), all: sus, step: 1, testing: vec![], done: None, confirm: None, none: false };
        bisect_apply(p, &mut b)?;
        c.insert("bisect".into(), b.to_value());
        Ok(())
    })
}

pub fn bisect_stop(ctx: &Ctx, p: &Paths) -> R<()> {
    let b = ctx.cfg_edit(|c| Ok(c.shift_remove("bisect")))?;
    match b {
        // a finished search already restored the mods; restoring again would re-enable the culprit the player switched off
        Some(v) if !v.is_null() => { let b = Bisect::from_value(&v); if b.done.is_some() { Ok(()) } else { bisect_restore(p, &b) } }
        _ => Ok(()),
    }
}

// ---------- run journal and auto search ----------
fn enabled_set(p: &Paths) -> R<Vec<String>> {
    let mut v: Vec<String> = mod_list(p)?
        .iter()
        .filter(|m| m["on"] == true && m["system"] == false)
        .map(|m| format!("{}{}", m["name"].as_str().unwrap_or(""), if m["kind"] == "pak" { tr!(" (пак)", " (pak)") } else { "" }))
        .collect();
    v.sort();
    Ok(v)
}

fn record(ctx: &Ctx, p: &Paths, start: f64, res: &Judge, hung: bool) -> R<()> {
    let run = json!({"t": start, "mods": enabled_set(p)?, "crash": res.crash, "hung": hung, "errors": res.errors, "build": active_build(p)});
    ctx.cfg_edit(|c| {
        let mut runs = c.get("runs").and_then(|r| r.as_array().cloned()).unwrap_or_default();
        runs.push(run);
        let n = runs.len().saturating_sub(40);
        c.insert("runs".into(), Value::Array(runs.split_off(n)));
        Ok(())
    })
}

/// score mods by the journal: in how many bad runs they were on, minus clean runs they survived
pub fn suspects(ctx: &Ctx) -> Value {
    let runs = ctx.load_cfg().get("runs").and_then(|r| r.as_array().cloned()).unwrap_or_default();
    let is_bad = |r: &Value| truthy(&r["crash"]) || truthy(&r["hung"]);
    let (badr, good): (Vec<&Value>, Vec<&Value>) = runs.iter().partition(|r| is_bad(r));
    if badr.is_empty() {
        return json!([]);
    }
    let mut seen: IndexMap<String, (i64, i64)> = IndexMap::new();
    for r in &badr {
        for m in vstrs(&r["mods"]) {
            seen.entry(m).or_default().0 += 1;
        }
    }
    for r in &good {
        for m in vstrs(&r["mods"]) {
            if let Some(e) = seen.get_mut(&m) {
                e.1 += 1;
            }
        }
    }
    let mut out: Vec<(String, i64, i64)> = seen.into_iter().map(|(m, (b, g))| (m, b, g)).collect();
    out.sort_by(|a, b| (-a.1, a.2, &a.0).cmp(&(-b.1, b.2, &b.0)));
    let n = badr.len() as i64;
    let all_bad: Vec<_> = out.iter().filter(|x| x.1 == n).take(8).collect();
    let pick: Vec<_> = if all_bad.is_empty() { out.iter().take(5).collect() } else { all_bad };
    Value::Array(pick.iter().map(|x| json!({"name": x.0, "bad": x.1, "good": x.2, "of": n})).collect())
}

/// background: record every run the user plays (auto search records its own runs)
pub fn watcher(ctx: Arc<Ctx>) {
    {
        // every second, so a quick relaunch does not lose the log
        let c = ctx.clone();
        let keep = c.cfg_path.parent().map(|d| d.to_path_buf()).unwrap_or_default();
        thread::spawn(move || loop {
            if let Some(p) = c.paths() { crate::core::track_log(&p, &keep); }
            thread::sleep(Duration::from_secs(1));
        });
    }
    let mut start: Option<f64> = None;
    loop {
        let st = (ctx.hooks.proc)();
        if st != Proc::None && start.is_none() {
            start = Some(now());
        } else if st == Proc::None && start.is_some() {
            if !lk(&ctx.auto).running {
                if let Some(p) = ctx.paths() {
                    thread::sleep(Duration::from_secs(3)); // let the crash reporter write its folder
                    let s = start.unwrap();
                    let j = (ctx.hooks.judge)(&ctx, &p, s - 5.0);
                    let _ = record(&ctx, &p, s, &j, false);
                }
            }
            start = None;
        }
        thread::sleep(Duration::from_secs(3));
    }
}

fn status(ctx: &Ctx, s: &str) {
    lk(&ctx.auto).status = s.to_string();
}

fn stopped(ctx: &Ctx) -> bool {
    ctx.stop.load(Ordering::SeqCst)
}

/// launch, wait for the mods to start, watch `settle` seconds; true when the problem showed up
fn one_run(ctx: &Ctx, p: &Paths, symptom: &str, settle: f64) -> R<(bool, Judge, bool)> {
    let start = now();
    (ctx.hooks.launch)()?;
    status(ctx, tr!("Запускаю игру…", "Starting the game…"));
    let t0 = Instant::now();
    while (ctx.hooks.proc)() == Proc::None {
        if t0.elapsed().as_secs_f64() > 120.0 || stopped(ctx) {
            return Err(tr!("Игра не запустилась за 2 минуты", "The game did not start within 2 minutes").into());
        }
        thread::sleep(ctx.tick);
    }
    status(ctx, tr!("Игра запущена, жду загрузки модов…", "Game is running, waiting for mods to load…"));
    let t1 = Instant::now();
    let (mut hung_since, mut problem, mut hung): (Option<Instant>, bool, bool) = (None, false, false);
    let any_or = |s: &str| symptom == "any" || symptom == s;
    while t1.elapsed().as_secs_f64() < settle + 60.0 {
        if stopped(ctx) {
            break;
        }
        match (ctx.hooks.proc)() {
            Proc::None => {
                // closed by itself = crashed or quit
                problem = any_or("crash");
                break;
            }
            Proc::Hung => {
                let h = *hung_since.get_or_insert_with(Instant::now);
                if h.elapsed().as_secs_f64() > 25.0 {
                    hung = true;
                    problem = any_or("hang");
                    break;
                }
            }
            Proc::Ok => hung_since = None,
        }
        let logged = p.log.is_file() && mtime(&p.log).map(|t| t >= start).unwrap_or(false);
        status(ctx, &tr!("Наблюдаю за игрой: {} с", "Watching the game: {} s", t1.elapsed().as_secs()));
        if logged && t1.elapsed().as_secs_f64() > settle {
            break;
        }
        thread::sleep(ctx.tick);
    }
    (ctx.hooks.kill)();
    thread::sleep(ctx.pause);
    let res = (ctx.hooks.judge)(ctx, p, start - 5.0);
    if any_or("crash") && res.crash {
        problem = true;
    }
    if any_or("errors") && !res.errors.is_empty() {
        problem = true;
    }
    record(ctx, p, start, &res, hung)?;
    Ok((problem, res, hung))
}

fn hist(off: &[String], problem: bool, res: &Judge, hung: bool) -> Value {
    json!({"off": off, "problem": problem, "res": {"crash": res.crash, "errors": res.errors}, "hung": hung})
}

fn restore_after_failure(ctx: &Ctx, p: &Paths) -> R<()> {
    let bb = ctx.cfg_edit(|c| Ok(c.shift_remove("bisect")))?;
    if let Some(v) = bb.filter(|v| !v.is_null()) {
        bisect_restore(p, &Bisect::from_value(&v))?;
    }
    Ok(())
}

pub fn auto_search(ctx: &Ctx, symptom: &str, settle: f64) {
    {
        let mut a = lk(&ctx.auto);
        a.running = true;
        a.symptom = Some(symptom.to_string());
        a.history = vec![];
        a.status = tr!("Проверяю, что проблема есть со всеми модами…", "Checking that the problem shows with all mods on…").into();
    }
    ctx.stop.store(false, Ordering::SeqCst);
    let r = (|| -> R<()> {
        let p = ctx.paths().ok_or(tr!("Игра не найдена", "Game not found"))?;
        let (problem, res, hung) = one_run(ctx, &p, symptom, settle)?;
        lk(&ctx.auto).history.push(hist(&[], problem, &res, hung));
        if !problem {
            status(ctx, tr!("Со всеми модами проблема не повторилась. Увеличь время наблюдения или выбери другой симптом.", "The problem did not show with all mods on. Watch longer or pick another symptom."));
            return Ok(());
        }
        if symptom == "errors" {
            // the log already names the mods
            let mut a = lk(&ctx.auto);
            a.status = tr!("Ошибки в логе у модов: {}", "Mods with errors in the log: {}", res.errors.join(", "));
            a.found = Some(strs(&res.errors));
            return Ok(());
        }
        bisect_start(ctx, &p)?;
        while !stopped(ctx) {
            let b = match ctx.load_cfg().get("bisect") {
                Some(v) if v.is_object() => Bisect::from_value(v),
                _ => return Err(tr!("Поиск не запущен", "No search is running").into()),
            };
            if b.done.is_some() || b.suspects.is_empty() {
                break;
            }
            status(ctx, &tr!("Шаг {}: подозреваемых {}, выключены {}", "Step {}: {} suspects, {} switched off", b.step, b.suspects.len(), b.testing.len()));
            let (problem, res, hung) = one_run(ctx, &p, symptom, settle)?;
            lk(&ctx.auto).history.push(hist(&b.testing, problem, &res, hung));
            bisect_answer(ctx, &p, !problem)?;
        }
        let bs = ctx.load_cfg().get("bisect").cloned().unwrap_or(Value::Null);
        match bs["done"].as_str() {
            Some(d) if truthy(&bs["none"]) => status(ctx, d),
            Some(d) => status(ctx, &tr!("Виновник: {}", "Culprit: {}", d)),
            None => {
                status(ctx, tr!("Остановлено, моды возвращены.", "Stopped, mods restored."));
                restore_after_failure(ctx, &p)?;
            }
        }
        Ok(())
    })();
    if let Err(e) = r {
        status(ctx, &tr!("Ошибка автопроверки: {}", "Auto search failed: {}", e));
        (ctx.hooks.kill)();
        if let Some(p) = ctx.paths() {
            let _ = restore_after_failure(ctx, &p);
        }
    }
    lk(&ctx.auto).running = false;
}
