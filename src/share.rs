// Share code: "MISERY1:" + base64 json with enabled mods/paks and mod settings. Import shows what is missing;
// apply switches mods to match and writes the settings. Nothing is deleted.
use crate::core::*;
use crate::tr;
use crate::util::R;
use serde_json::{json, Map, Value};
use std::collections::HashSet;

const TAG: &str = "MISERY1:";
const B64: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn b64(d: &[u8]) -> String {
    let mut o = String::new();
    for c in d.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            o.push(if i <= c.len() { B64[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    o
}

fn unb64(s: &str) -> Option<Vec<u8>> {
    let v: Vec<u32> = s.bytes().filter(|b| !b.is_ascii_whitespace() && *b != b'=').map(|b| B64.iter().position(|x| *x == b).map(|i| i as u32)).collect::<Option<_>>()?;
    let mut o = vec![];
    for c in v.chunks(4) {
        let n = c.iter().enumerate().fold(0u32, |a, (i, x)| a | x << (18 - 6 * i));
        for i in 0..c.len().saturating_sub(1) {
            o.push((n >> (16 - 8 * i)) as u8);
        }
    }
    Some(o)
}

fn settings_of(p: &Paths, name: &str) -> Map<String, Value> {
    read_config(p, name).ok().map(|c| c["fields"].as_array().into_iter().flatten()
        .filter_map(|f| Some((f["key"].as_str()?.to_string(), f["value"].clone()))).collect()).unwrap_or_default()
}

pub fn export(p: &Paths) -> R<String> {
    let mut mods = Map::new();
    let mut sets = Map::new();
    for m in mod_list(p)?.into_iter().filter(|m| m["kind"] != "pak") {
        let n = m["name"].as_str().unwrap_or_default().to_string();
        if n == "LiveLua" { continue }                          // dev tool: never travels in a code
        mods.insert(n.clone(), json!(m["on"] == true));          // "on" counts enabled.txt, mods.txt alone does not
        let s = settings_of(p, &n);
        if !s.is_empty() { sets.insert(n, Value::Object(s)); }
    }
    let paks: Map<String, Value> = paks(p).into_iter().map(|k| (k.name, json!(k.on))).collect();
    let v = json!({"mods": mods, "paks": paks, "settings": sets});
    Ok(format!("{}{}", TAG, b64(v.to_string().as_bytes())))
}

/// what applying the code would do here; with apply=true it also does it
pub fn import(p: &Paths, code: &str, apply: bool) -> R<Value> {
    let body = code.trim().strip_prefix(TAG).ok_or(tr!("это не код MISERY (должен начинаться с MISERY1:)", "not a MISERY code (it must start with MISERY1:)"))?;
    let v: Value = unb64(body).and_then(|b| serde_json::from_slice(&b).ok()).ok_or(tr!("код повреждён: скопируй его целиком", "the code is damaged: copy all of it"))?;
    let want = |k: &str| v[k].as_object().cloned().unwrap_or_default();
    let (wm, wp, ws) = (want("mods"), want("paks"), want("settings"));
    let local: Vec<Value> = mod_list(p)?;
    let have: HashSet<String> = local.iter().filter_map(|m| m["name"].as_str().map(String::from)).collect();
    let (mut order, mut state) = read_modstxt(p)?;
    // "on" counts enabled.txt too, which mods.txt does not show
    let is_on = |n: &String| local.iter().any(|m| m["name"].as_str() == Some(n) && m["kind"] == "lua" && m["on"] == true);
    let (mut on, mut off, mut missing) = (vec![], vec![], vec![]);
    for (n, w) in &wm {
        let w = w.as_bool().unwrap_or(false);
        // libraries are never switched off by a code (mods just enabled need them); LiveLua is never switched on
        if (SYSTEM.contains(&n.as_str()) && !w) || (n == "LiveLua" && w) { continue }
        if !have.contains(n) {
            if w { missing.push(tr!("мод {}", "mod {}", n)); }
            continue;
        }
        if is_on(n) != w {
            if w { on.push(n.clone()) } else { off.push(n.clone()) }
            if !order.contains(n) { order.push(n.clone()); }
            state.insert(n.clone(), w);
            if apply { set_enabled_txt(p, n, w)?; }
        }
    }
    for n in have.iter().filter(|n| !wm.contains_key(*n) && !SYSTEM.contains(&n.as_str())) {
        if is_on(n) {
            off.push(n.clone());
            state.insert(n.clone(), false);
            if apply { set_enabled_txt(p, n, false)?; }
        }
    }
    let lp = paks(p);
    let mut pak_moves = vec![];
    for (n, w) in &wp {
        let w = w.as_bool().unwrap_or(false);
        match lp.iter().find(|k| &k.name == n) {
            None => if w { missing.push(tr!("пак {}", "pak {}", n)) },
            Some(k) if k.on != w => { (if w { &mut on } else { &mut off }).push(tr!("пак {}", "pak {}", n)); pak_moves.push((k.dir.clone(), n.clone(), w)); }
            _ => {}
        }
    }
    for k in lp.iter().filter(|k| k.on && !wp.contains_key(&k.name)) {
        off.push(tr!("пак {}", "pak {}", k.name));
        pak_moves.push((k.dir.clone(), k.name.clone(), false));
    }
    let cfg: Vec<String> = ws.iter().filter(|(n, s)| have.contains(*n) && find_cfg(p, n).is_some() && Some(*s) != Some(&Value::Object(settings_of(p, n)))).map(|(n, _)| n.clone()).collect();
    if apply {
        write_modstxt(p, &order, &state)?;
        for (d, n, w) in &pak_moves { toggle_pak(p, d, n, *w)?; }
        for n in &cfg {
            if let Some(Value::Object(s)) = ws.get(n) { write_config(p, n, s)?; }
        }
    }
    on.sort(); off.sort(); missing.sort();
    Ok(json!({"on": on, "off": off, "missing": missing, "settings": cfg}))
}

#[cfg(test)]
mod t {
    #[test]
    fn b64_round_trip() {
        for s in ["", "a", "ab", "abc", "abcd", "{43f}{440}{438}"] {
            assert_eq!(super::unb64(&super::b64(s.as_bytes())).unwrap(), s.as_bytes());
        }
        assert_eq!(super::b64(b"Man"), "TWFu");
    }
}
