// Lint for Lua mods: a game object (camera, HUD, pawn, widget) cached in a file-level variable. Once the game
// frees it, the next access crashes inside UE4SS. Line-based heuristic.
use crate::core::*;
use crate::util::{chars_prefix, glob_all, read_text};
use regex::Regex;
use std::collections::HashSet;
use std::path::Path;
use std::sync::LazyLock;

static TOP_LOCAL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^local\s+([A-Za-z_][\w\s,]*?)\s*(=|$)").unwrap());
static ASSIGN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s+([A-Za-z_]\w*(?:\.[A-Za-z_]\w*)*)\s*=\s*([^=].*)$").unwrap());
static ELEM: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s+([A-Za-z_]\w*)\[[^\]]*\]\s*=\s*(.*)$").unwrap());
// calls and fields that hand back a live UObject
static OBJ: LazyLock<Regex> = LazyLock::new(|| Regex::new(
    r"FindFirstOf\(|FindAllOf\([^)]*\)\s*\[|StaticFindObject\(|ctx:get\(\)|:get\(\)|:GetOwner\(\)|GetPlayerController\(\)|Kit\.PC\(\)|\.Pawn\b|\.FirstPersonCamera\b|\.Mesh\b|\.HUDCanvasPanel\b|\.PlayerInventory\b|\.HoldingItem\b|SpawnActor\(|StaticConstructObject\(|CreateDynamicMaterialInstance\(|ImportFileAsTexture2D\(|\bpawn\b|\bcam\b|\bhud\b|\bmesh\b").unwrap());
// already safe: a path, a name, an address or a number
static SAFE: LazyLock<Regex> = LazyLock::new(|| Regex::new(
    r"PathOf|GetFullName|ToString\(|GetAddress\(|tostring\(|Default__|Kit\.Keep\(|GetActorLocation|GetComponentLocation|GetVelocity|GetSocketLocation|\)\.[XYZ]\b|\bnil\b\s*$|^\s*(true|false|[-\d.]+|\{\s*\}|\x22)").unwrap());

pub struct Finding { pub line: usize, pub name: String, pub code: String }

pub fn lint_text(src: &str) -> Vec<Finding> {
    let lines: Vec<&str> = src.lines().collect();
    let mut top: HashSet<String> = HashSet::new();
    for l in &lines {
        if let Some(c) = TOP_LOCAL.captures(l) {
            if l.starts_with("local function") { continue; }
            for n in c[1].split(',') { let n = n.trim(); if !n.is_empty() { top.insert(n.to_string()); } }
        }
    }
    let mut out = vec![];
    let mut seen = HashSet::new();
    for (i, l) in lines.iter().enumerate() {
        let t = l.trim_start();
        if t.starts_with("--") || t.starts_with("local ") || l.contains("lint: ok") { continue; }
        let code = l.split("--").next().unwrap_or(l);
        let hit = ASSIGN.captures(code).map(|c| (c[1].to_string(), c[2].to_string()))
            .or_else(|| ELEM.captures(code).map(|c| (c[1].to_string(), c[2].to_string())));
        let Some((target, rhs)) = hit else { continue };
        let root = target.split('.').next().unwrap_or("").to_string();
        if !top.contains(&root) || SAFE.is_match(&rhs) || !OBJ.is_match(&rhs) { continue; }
        // "x = x or ..." and lookups by path each time are fine; Find(...) returns a fresh lookup
        if rhs.contains("Find(") && !rhs.contains("FindFirstOf") { continue; }
        if seen.insert(target.clone()) {
            out.push(Finding { line: i + 1, name: target, code: chars_prefix(t, 120) });
        }
    }
    out
}

/// warnings for every enabled Lua mod
pub fn lint_mods(p: &Paths) -> Vec<(String, Vec<Finding>)> {
    let state = read_modstxt(p).map(|(_, s)| s).unwrap_or_default();
    let mut res = vec![];
    for d in glob_all(&p.mods) {
        let n = d.file_name().map(|x| x.to_string_lossy().into_owned()).unwrap_or_default();
        let main = d.join("Scripts").join("main.lua");
        if !main.is_file() || n == "shared" { continue; }
        let on = state.get(&n).copied().unwrap_or(false) || d.join("enabled.txt").is_file();
        if !on { continue; }
        let f = lint_text(&read_text(Path::new(&main)).unwrap_or_default());
        if !f.is_empty() { res.push((n, f)); }
    }
    res
}
