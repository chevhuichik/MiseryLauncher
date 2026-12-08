// Small helpers. Several mirror Python semantics: the launcher was first written in Python and its files must read the same.
use serde_json::Value;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub type R<T> = Result<T, String>;

pub fn e2s<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

pub fn now() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

pub fn mtime(p: &Path) -> io::Result<f64> {
    let t = fs::metadata(p)?.modified()?;
    Ok(t.duration_since(UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0))
}

/// open(f, encoding="utf-8-sig", errors="ignore").read(): BOM dropped, bad bytes dropped, universal newlines.
pub fn read_text(p: &Path) -> io::Result<String> {
    let b = fs::read(p)?;
    let b = b.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&b);
    let s: String = String::from_utf8_lossy(b).chars().filter(|c| *c != '\u{FFFD}').collect();
    Ok(s.replace("\r\n", "\n").replace('\r', "\n"))
}

/// str.splitlines()
pub fn splitlines(s: &str) -> Vec<String> {
    let mut out = vec![];
    let mut cur = String::new();
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '\r' => {
                if it.peek() == Some(&'\n') {
                    it.next();
                }
                out.push(std::mem::take(&mut cur));
            }
            '\n' | '\x0b' | '\x0c' | '\x1c' | '\x1d' | '\x1e' | '\u{85}' | '\u{2028}' | '\u{2029}' => out.push(std::mem::take(&mut cur)),
            _ => cur.push(c),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// Python truthiness of a JSON value
pub fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().map(|f| f != 0.0).unwrap_or(true),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

/// `v in (True, "true", ...)` where True also equals 1 / 1.0
pub fn is_one_of(v: &Value, strs: &[&str]) -> bool {
    match v {
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64() == Some(1.0),
        Value::String(s) => strs.contains(&s.as_str()),
        _ => false,
    }
}

/// Python str(v) of a JSON value
pub fn py_str(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Bool(true) => "True".into(),
        Value::Bool(false) => "False".into(),
        Value::Null => "None".into(),
        other => other.to_string(),
    }
}

pub fn py_float(v: &Value) -> R<f64> {
    match v {
        Value::Number(n) => Ok(n.as_f64().unwrap_or(0.0)),
        Value::Bool(b) => Ok(*b as i32 as f64),
        Value::String(s) => s.trim().parse::<f64>().map_err(|_| crate::tr!("«{}» — не число", "'{}' is not a number", s)),
        _ => Err("float() argument must be a string or a real number".into()),
    }
}

/// str(float(x)).rstrip("0").rstrip(".") for the usual values
pub fn trim_float(f: f64) -> String {
    let s = format!("{:?}", f);
    if s.contains('.') && !s.contains('e') {
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    } else {
        s
    }
}

pub fn jnum(f: f64) -> Value {
    if f.fract() == 0.0 && f.abs() < 1e15 {
        Value::from(f as i64)
    } else {
        Value::from(f)
    }
}

/// os.path.normcase
pub fn normcase(s: &str) -> String {
    s.replace('/', "\\").to_lowercase()
}

pub fn strs(v: &[String]) -> Value {
    Value::Array(v.iter().map(|s| Value::String(s.clone())).collect())
}

/// shutil.copy2: content plus modification time
pub fn copy2(a: &Path, b: &Path) -> io::Result<()> {
    fs::copy(a, b)?;
    if let Ok(t) = fs::metadata(a).and_then(|m| m.modified()) {
        if let Ok(f) = fs::OpenOptions::new().write(true).open(b) {
            let _ = f.set_modified(t);
        }
    }
    Ok(())
}

pub fn copytree(a: &Path, b: &Path) -> io::Result<()> {
    fs::create_dir_all(b)?;
    for e in fs::read_dir(a)? {
        let e = e?;
        let t = b.join(e.file_name());
        if e.file_type()?.is_dir() {
            copytree(&e.path(), &t)?;
        } else {
            copy2(&e.path(), &t)?;
        }
    }
    Ok(())
}

/// every file below d (recursive)
pub fn walk_files(d: &Path) -> Vec<PathBuf> {
    let mut out = vec![];
    if let Ok(rd) = fs::read_dir(d) {
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                out.extend(walk_files(&p));
            } else {
                out.push(p);
            }
        }
    }
    out
}

/// remove empty directories below (and including) d, bottom-up
pub fn prune(d: &Path) {
    if let Ok(rd) = fs::read_dir(d) {
        for e in rd.flatten() {
            if e.path().is_dir() {
                prune(&e.path());
            }
        }
    }
    if d.is_dir() && fs::read_dir(d).map(|mut r| r.next().is_none()).unwrap_or(false) {
        let _ = fs::remove_dir(d);
    }
}

pub fn list_names(d: &Path) -> Vec<String> {
    fs::read_dir(d).map(|rd| rd.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default()
}

/// glob(dir/*) without hidden names
pub fn glob_all(d: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = list_names(d).into_iter().filter(|n| !n.starts_with('.')).map(|n| d.join(n)).collect();
    v.sort();
    v
}

/// sorted(glob(dir/*.ext)) (case-insensitive like Windows glob)
pub fn glob_ext(d: &Path, ext: &str) -> Vec<PathBuf> {
    let ext = ext.to_lowercase();
    glob_all(d).into_iter().filter(|p| p.file_name().map(|n| n.to_string_lossy().to_lowercase().ends_with(&ext)).unwrap_or(false)).collect()
}

pub fn path_str(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

/// os.path.relpath for a path below base
pub fn rel(p: &Path, base: &Path) -> String {
    match p.strip_prefix(base) {
        Ok(r) if r.as_os_str().is_empty() => ".".into(),
        Ok(r) => path_str(r),
        Err(_) => path_str(p),
    }
}

pub fn chars_prefix(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}
