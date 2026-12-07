// Self-update from GitHub Releases: check the latest release, download MiseryLauncher.exe, swap it in.
use crate::tr;
use serde_json::{json, Value};
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

const API: &str = "https://api.github.com/repos/chevhuichik/MiseryLauncher/releases/latest";
const ASSET: &str = "MiseryLauncher.exe";
pub const CURRENT: &str = env!("CARGO_PKG_VERSION");

/// newer release found by the last check: (version, asset url)
static FOUND: Mutex<Option<(String, String)>> = Mutex::new(None);

/// "v1.2.3" -> [1, 2, 3]; a suffix like "-beta" ends a part, a missing part counts as 0
fn parse_ver(s: &str) -> Vec<u64> {
    s.trim().trim_start_matches(['v', 'V']).split('.').map(|p| p.chars().take_while(|c| c.is_ascii_digit()).collect::<String>().parse().unwrap_or(0)).collect()
}

pub fn is_newer(latest: &str, current: &str) -> bool {
    let (a, b) = (parse_ver(latest), parse_ver(current));
    (0..a.len().max(b.len())).map(|i| (a.get(i).copied().unwrap_or(0), b.get(i).copied().unwrap_or(0))).find(|(x, y)| x != y).is_some_and(|(x, y)| x > y)
}

/// (version without the leading v, download url of MiseryLauncher.exe)
pub fn parse_release(body: &str) -> Result<(String, String), String> {
    let v: Value = serde_json::from_str(body).map_err(|e| e.to_string())?;
    let tag = v.get("tag_name").and_then(|t| t.as_str()).ok_or("no tag_name")?;
    let url = v.get("assets").and_then(|a| a.as_array()).into_iter().flatten()
        .find(|a| a.get("name").and_then(|n| n.as_str()) == Some(ASSET))
        .and_then(|a| a.get("browser_download_url")).and_then(|u| u.as_str())
        .ok_or_else(|| tr!("в релизе нет {}", "the release has no {}", ASSET))?;
    Ok((tag.trim_start_matches(['v', 'V']).to_string(), url.to_string()))
}

fn agent(secs: u64) -> ureq::Agent {
    ureq::AgentBuilder::new().timeout(Duration::from_secs(secs)).user_agent("MiseryLauncher").build()
}

fn http_err(e: ureq::Error) -> String {
    match e {
        ureq::Error::Status(404, _) => tr!("релизов пока нет", "no releases yet").into(),
        ureq::Error::Status(403 | 429, _) => tr!("GitHub ограничил запросы, попробуй позже", "GitHub rate limit, try again later").into(),
        ureq::Error::Status(c, _) => tr!("GitHub ответил {}", "GitHub replied {}", c),
        e => tr!("нет связи с GitHub ({})", "cannot reach GitHub ({})", e),
    }
}

/// asks GitHub; Ok(Some(version)) when a newer release exists. Remembers it for `found`.
pub fn check() -> Result<Option<String>, String> {
    let body = agent(15).get(API).set("Accept", "application/vnd.github+json").call().map_err(http_err)?.into_string().map_err(|e| e.to_string())?;
    let (ver, url) = parse_release(&body)?;
    let newer = is_newer(&ver, CURRENT);
    *FOUND.lock().unwrap_or_else(|e| e.into_inner()) = newer.then(|| (ver.clone(), url));
    Ok(newer.then_some(ver))
}

pub fn found() -> Option<String> {
    FOUND.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|f| f.0.clone())
}

pub fn state() -> Value {
    json!({"current": CURRENT, "latest": found()})
}

fn sibling(exe: &Path, ext: &str) -> PathBuf {
    let mut s = exe.as_os_str().to_owned();
    s.push(ext);
    PathBuf::from(s)
}

/// leftover from the previous update
pub fn cleanup() {
    if let Ok(exe) = std::env::current_exe() {
        let _ = fs::remove_file(sibling(&exe, ".old"));
        let _ = fs::remove_file(sibling(&exe, ".new"));
    }
}

fn download(url: &str, to: &Path) -> Result<(), String> {
    let mut r = agent(300).get(url).call().map_err(http_err)?.into_reader();
    let mut f = fs::File::create(to).map_err(|e| e.to_string())?;
    std::io::copy(&mut r, &mut f).map_err(|e| e.to_string())?;
    f.flush().map_err(|e| e.to_string())
}

/// the file is a non-empty Windows executable
pub fn looks_like_exe(path: &Path) -> bool {
    let mut h = [0u8; 2];
    fs::metadata(path).map(|m| m.len() > 0).unwrap_or(false) && fs::File::open(path).and_then(|mut f| f.read_exact(&mut h)).is_ok() && &h == b"MZ"
}

/// downloads the found release, puts it in place of the running exe and starts it; the caller exits on Ok
pub fn apply() -> Result<(), String> {
    let url = FOUND.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|f| f.1.clone()).ok_or(tr!("обновление не найдено", "no update found"))?;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let (new, old) = (sibling(&exe, ".new"), sibling(&exe, ".old"));
    let res = download(&url, &new).and_then(|_| if looks_like_exe(&new) { Ok(()) } else { Err(tr!("скачанный файл повреждён", "the downloaded file is not a valid exe").into()) }).and_then(|_| swap(&exe, &new, &old));
    if res.is_err() {
        let _ = fs::remove_file(&new);
    }
    res
}

fn swap(exe: &Path, new: &Path, old: &Path) -> Result<(), String> {
    let _ = fs::remove_file(old);
    fs::rename(exe, old).map_err(|e| e.to_string())?;
    if let Err(e) = fs::rename(new, exe) {
        let _ = fs::rename(old, exe);
        return Err(e.to_string());
    }
    if let Err(e) = std::process::Command::new(exe).spawn() {
        let _ = fs::remove_file(exe);
        let _ = fs::rename(old, exe);
        return Err(e.to_string());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions() {
        assert!(is_newer("1.0.1", "1.0.0"));
        assert!(is_newer("v1.10.0", "1.9.9"));
        assert!(is_newer("2.0", "1.9.9"));
        assert!(!is_newer("1.0.0", "1.0.0"));
        assert!(!is_newer("1.0", "1.0.0"));
        assert!(!is_newer("0.9.9", "1.0.0"));
        assert!(!is_newer("1.0.0-beta", "1.0.0"));
        assert_eq!(parse_ver("v1.2.3"), vec![1, 2, 3]);
    }

    const REL: &str = r#"{"tag_name":"v1.2.0","assets":[{"name":"MiseryLauncher.zip","browser_download_url":"https://x/a.zip"},{"name":"MiseryLauncher.exe","browser_download_url":"https://x/MiseryLauncher.exe"}]}"#;

    #[test]
    fn release_json() {
        assert_eq!(parse_release(REL).unwrap(), ("1.2.0".into(), "https://x/MiseryLauncher.exe".into()));
        assert!(parse_release(r#"{"tag_name":"v1","assets":[]}"#).is_err());
        assert!(parse_release(r#"{"message":"Not Found"}"#).is_err());
        assert!(parse_release("nope").is_err());
    }

    #[test]
    fn exe_check() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a");
        fs::write(&p, b"MZ\x90\x00").unwrap();
        assert!(looks_like_exe(&p));
        fs::write(&p, b"<html>").unwrap();
        assert!(!looks_like_exe(&p));
        fs::write(&p, b"").unwrap();
        assert!(!looks_like_exe(&p));
        assert!(!looks_like_exe(&d.path().join("missing")));
    }
}
