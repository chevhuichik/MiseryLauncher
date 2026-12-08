// Settings, game detection, mods.txt, log analysis, crashes, paks, vanilla mode, UE4SS install.
use crate::i18n::{pick, Tr};
use crate::tr;
use crate::util::*;
use indexmap::IndexMap;
use serde_json::{json, Map, Value};
use std::fs;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;
use std::sync::{LazyLock, Mutex, MutexGuard};
use std::time::{Duration, Instant};

pub const APP_ID: &str = "2119830";
pub const GAME_EXE: &str = "MISERY-Win64-Shipping.exe";
const NO_WINDOW: u32 = 0x08000000;

macro_rules! re {
    ($name:ident, $pat:expr) => {
        pub static $name: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new($pat).unwrap());
    };
}

pub const SYSTEM: &[&str] = &[
    "BPModLoaderMod", "BPML_GenericFunctions", "LiveLua", "Keybinds", "ModdingFramework", "shared", "ConsoleCommandsMod",
    "ConsoleEnablerMod", "SplitScreenMod", "LineTraceMod", "jsbLuaProfilerMod", "CheatManagerEnablerMod", "ActorDumperMod",
];

const INFO: &[(&str, Tr, Tr)] = &[
    ("MiseryRU", ("Перевод", "Translation"), ("Переводит включённые моды на русский. Должен быть первым в списке.", "Translates enabled mods to Russian. Must be first in the list.")),
    ("Atmosphere", ("Графика", "Graphics"), ("Атмосфера, свет, падающий снег.", "Atmosphere, lighting, falling snow.")),
    ("AutoFocusDOF", ("Графика", "Graphics"), ("Автофокус, виньетка, зерно, цветокоррекция.", "Autofocus, vignette, grain, colour grading.")),
    ("ColdBreath", ("Графика", "Graphics"), ("Пар изо рта зимой на улице.", "Visible breath outdoors in winter.")),
    ("ImmersiveCamera", ("Камера", "Camera"), ("Покачивание, наклон, дрожь и режим бодикам.", "Head bob, lean, shake and a bodycam mode.")),
    ("ImmersiveSound", ("Звук", "Sound"), ("Сердцебиение при низком здоровье, порывы ветра зимой.", "Heartbeat at low health, wind gusts in winter.")),
    ("ScopeGlass", ("Оружие", "Weapons"), ("Стекло и сетка прицела видны всегда.", "Scope glass and reticle always visible.")),
    ("ScopeShadow", ("Оружие", "Weapons"), ("Тень трубы в оптике и картинка в окуляре. Нужен пак z_ScopeShadow_P.", "Scope tube shadow and eyepiece picture. Needs the z_ScopeShadow_P pak.")),
    ("DevKit", ("DevKit", "DevKit"), ("DevKit: предметы, ноклип, читы, все мобы, игроки (ТП, убить, кик), метель. PageUp. Только для хоста.", "DevKit: items, noclip, cheats, every mob, players (teleport, kill, kick), blizzard. PageUp. Host only.")),
    ("Blizzard", ("Графика", "Graphics"), ("Хлопья вместо шариков, ветер, метели с белой мглой; опция туман игры.", "Snowflakes instead of dots, wind, whiteout blizzards; optional game fog.")),
    ("SaveBackup", ("Сервис", "Utility"), ("Резервные копии сохранений.", "Save backups.")),
    ("PlacementGrid", ("Строительство", "Building"), ("Сетка для установки построек.", "Placement grid for building.")),
    ("ModConfig", ("Сервис", "Utility"), ("Старая страница MOD CONFIG в меню Esc. Заменена модом MiseryMenu, вместе не включать.", "Old MOD CONFIG page in the Esc menu. Replaced by MiseryMenu, do not enable both.")),
    ("MiseryMenu", ("Сервис", "Utility"), ("Окно МОДЫ в игре: главное меню, Esc и F9. Настройки и включение модов.", "In-game MODS window: main menu, Esc and F9. Mod settings and on/off.")),
    ("QOLTweaks", ("Удобство", "Quality of life"), ("Сортировка, быстрое складывание, размер интерфейса.", "Sorting, quick stacking, UI scale.")),
    ("BetterBaseBuilding", ("Строительство", "Building"), ("Улучшенное строительство базы.", "Better base building.")),
    ("BodyDrag", ("Удобство", "Quality of life"), ("Перетаскивание тел. Нужен пак MiseryBodyDrag_P.", "Body dragging. Needs the MiseryBodyDrag_P pak.")),
    ("ContainerLabels", ("Удобство", "Quality of life"), ("Подписи на ящиках. Нужен пак MiseryContainerLabels_P.", "Labels on containers. Needs the MiseryContainerLabels_P pak.")),
    ("ExpeditionPicker", ("Геймплей", "Gameplay"), ("Выбор вылазки, таймер выброса.", "Expedition picker, emission timer.")),
    ("MiseryLoadingScreen", ("Интерфейс", "Interface"), ("Прячет счётчик дней на загрузке.", "Hides the day counter on the loading screen.")),
    ("RubbleCleaner", ("Строительство", "Building"), ("Уборка завалов. Нужен пак MiseryBaseRubbleCleaner_P.", "Rubble cleanup. Needs the MiseryBaseRubbleCleaner_P pak.")),
    ("StatsBar", ("Интерфейс", "Interface"), ("Полоски показателей на HUD.", "Stat bars on the HUD.")),
    ("ZoneMarkers", ("Интерфейс", "Interface"), ("Метки зон, сущностей, артефактов.", "Markers for zones, entities, artifacts.")),
    ("ModdingFramework", ("Система", "System"), ("Общая библиотека для большинства модов. Не выключать.", "Shared library for most mods. Keep it on.")),
    ("BPModLoaderMod", ("Система", "System"), ("Загрузчик блупринт-модов из паков. Не выключать.", "Loads blueprint mods from paks. Keep it on.")),
    ("BPML_GenericFunctions", ("Система", "System"), ("Функции для блупринт-модов.", "Functions for blueprint mods.")),
    ("LiveLua", ("Система", "System"), ("Консоль Lua для отладки.", "Lua console for debugging.")),
];

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Proc {
    None,
    Ok,
    Hung,
}

pub struct Judge {
    pub crash: bool,
    pub errors: Vec<String>,
}

pub type RenameFn = Box<dyn Fn(&Path, &Path) -> std::io::Result<()> + Send + Sync>;

/// Everything that touches the outside world, replaceable in tests.
pub struct Hooks {
    pub rename: RenameFn,
    pub launch: Box<dyn Fn() -> R<()> + Send + Sync>,
    pub proc: Box<dyn Fn() -> Proc + Send + Sync>,
    /// cheap "is the game process there" (the plain tasklist, no per-window status)
    pub running: Box<dyn Fn() -> bool + Send + Sync>,
    pub kill: Box<dyn Fn() + Send + Sync>,
    pub judge: Box<dyn Fn(&Ctx, &Paths, f64) -> Judge + Send + Sync>,
}

#[derive(Default)]
pub struct AutoState {
    pub running: bool,
    pub status: String,
    pub symptom: Option<String>,
    pub history: Vec<Value>,
    pub found: Option<Value>,
}

pub struct Ctx {
    pub cfg_path: PathBuf,
    pub local_app: PathBuf,
    pub lock: Mutex<()>,
    pub hooks: Hooks,
    pub auto: Mutex<AutoState>,
    pub stop: AtomicBool,
    pub last_ping: Mutex<Instant>,
    pub tick: Duration,
    pub pause: Duration,
}

pub fn lk<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Clone, Debug)]
pub struct Paths {
    pub game: PathBuf,
    pub win64: PathBuf,
    pub ue4ss: PathBuf,
    pub mods: PathBuf,
    pub modstxt: PathBuf,
    pub log: PathBuf,
    pub paks: PathBuf,
    pub crashes: PathBuf,
}

impl Paths {
    pub fn new(game: &Path, local_app: &Path) -> Paths {
        let w = game.join("MISERY").join("Binaries").join("Win64");
        let ue = w.join("ue4ss");
        Paths {
            game: game.into(),
            win64: w.clone(),
            mods: ue.join("Mods"),
            modstxt: ue.join("Mods").join("mods.txt"),
            log: ue.join("UE4SS.log"),
            ue4ss: ue,
            paks: game.join("MISERY").join("Content").join("Paks"),
            crashes: local_app.join("MISERY").join("Saved").join("Crashes"),
        }
    }
    pub fn json(&self) -> Value {
        json!({"game": path_str(&self.game), "win64": path_str(&self.win64), "ue4ss": path_str(&self.ue4ss), "mods": path_str(&self.mods),
               "modstxt": path_str(&self.modstxt), "log": path_str(&self.log), "paks": path_str(&self.paks), "crashes": path_str(&self.crashes)})
    }
}

// ---------- real-world hooks ----------
fn tasklist() -> Vec<u8> {
    Command::new("tasklist")
        .args(["/V", "/FI", &format!("IMAGENAME eq {}", GAME_EXE), "/FO", "CSV", "/NH"])
        .creation_flags(NO_WINDOW)
        .output()
        .map(|o| o.stdout)
        .unwrap_or_default()
}

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty() && hay.windows(needle.len()).any(|w| w == needle)
}

const HUNG_RU: &str = "Не отвечает";

pub fn proc_real() -> Proc {
    let out = tasklist();
    if !contains(&out, GAME_EXE.as_bytes()) {
        return Proc::None;
    }
    // tasklist prints the status localized; on a Russian console in cp866
    let cp866: [u8; 11] = [0x8D, 0xA5, 0x20, 0xAE, 0xE2, 0xA2, 0xA5, 0xE7, 0xA0, 0xA5, 0xE2];
    if contains(&out, b"Not Responding") || contains(&out, HUNG_RU.as_bytes()) || contains(&out, &cp866) {
        Proc::Hung
    } else {
        Proc::Ok
    }
}

/// true when this is the only launcher; otherwise the running one is brought to the front.
/// Waits up to 12 s so an update restart (new exe starts before the old one exits) still gets through.
pub fn single_instance() -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS};
    // one launcher per settings folder: a copy with its own APPDATA (portable, tests) is a different launcher
    let key: String = std::env::var("APPDATA").unwrap_or_default().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
    let name: Vec<u16> = format!("Local\\MiseryLauncher_{}", key).encode_utf16().chain(Some(0)).collect();
    // long enough for an update restart even when the old process is slow to exit (AV scan)
    for _ in 0..40 {
        let h = unsafe { windows_sys::Win32::System::Threading::CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
        if h.is_null() { return true; } // cannot tell: do not block the start
        if unsafe { GetLastError() } != ERROR_ALREADY_EXISTS { return true; } // the handle stays open until the process ends
        unsafe { CloseHandle(h) };
        std::thread::sleep(Duration::from_millis(300));
    }
    use windows_sys::Win32::UI::WindowsAndMessaging::{FindWindowW, SetForegroundWindow, ShowWindow};
    for title in ["MISERY — моды", "MISERY mods"] {
        let w: Vec<u16> = title.encode_utf16().chain(Some(0)).collect();
        let h = unsafe { FindWindowW(std::ptr::null(), w.as_ptr()) };
        if !h.is_null() { unsafe { ShowWindow(h, 9); SetForegroundWindow(h); } break; }
    }
    false
}

pub fn shell_open(target: &str) -> R<()> {
    use std::os::windows::ffi::OsStrExt;
    let w: Vec<u16> = std::ffi::OsStr::new(target).encode_wide().chain(Some(0)).collect();
    let op: Vec<u16> = "open\0".encode_utf16().collect();
    let r = unsafe { windows_sys::Win32::UI::Shell::ShellExecuteW(std::ptr::null_mut(), op.as_ptr(), w.as_ptr(), std::ptr::null(), std::ptr::null(), 1) };
    if (r as usize) > 32 {
        Ok(())
    } else {
        Err(tr!("[WinError {}] Не удалось открыть: '{}'", "[WinError {}] Could not open: '{}'", r as usize, target))
    }
}

pub fn kill_real() {
    let tk = |f: bool| {
        let mut c = Command::new("taskkill");
        if f {
            c.arg("/F");
        }
        let _ = c.args(["/IM", GAME_EXE]).creation_flags(NO_WINDOW).output();
    };
    tk(false);
    for _ in 0..15 {
        if proc_real() == Proc::None {
            return;
        }
        std::thread::sleep(Duration::from_secs(1));
    }
    tk(true);
    for _ in 0..20 {
        if proc_real() == Proc::None {
            return;
        }
        std::thread::sleep(Duration::from_secs(1));
    }
}

impl Hooks {
    pub fn real() -> Hooks {
        Hooks {
            rename: Box::new(|a, b| fs::rename(a, b)),
            launch: Box::new(|| shell_open(&format!("steam://rungameid/{}", APP_ID))),
            proc: Box::new(proc_real),
            running: Box::new(|| {
                let o = Command::new("tasklist").args(["/FI", &format!("IMAGENAME eq {}", GAME_EXE), "/NH"]).creation_flags(NO_WINDOW).output().map(|o| o.stdout).unwrap_or_default();
                contains(&o, b"MISERY-Win64-Shipping")
            }),
            kill: Box::new(kill_real),
            judge: Box::new(judge_real),
        }
    }
}

impl Ctx {
    pub fn new(cfg_path: PathBuf, local_app: PathBuf, hooks: Hooks) -> Ctx {
        Ctx {
            cfg_path,
            local_app,
            lock: Mutex::new(()),
            hooks,
            auto: Mutex::new(AutoState::default()),
            stop: AtomicBool::new(false),
            last_ping: Mutex::new(Instant::now()),
            tick: Duration::from_secs(2),
            pause: Duration::from_secs(3),
        }
    }

    pub fn real() -> Ctx {
        let appdata = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(|| {
            std::env::current_exe().ok().and_then(|e| e.parent().map(|p| p.to_path_buf())).unwrap_or_default()
        });
        let data = appdata.join("MiseryLauncher");
        let _ = fs::create_dir_all(&data);
        let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_default();
        Ctx::new(data.join("settings.json"), local, Hooks::real())
    }

    // ---------- settings ----------
    pub fn load_cfg(&self) -> Map<String, Value> {
        let raw = fs::read(&self.cfg_path).ok();
        match raw.as_ref().and_then(|b| serde_json::from_slice::<Value>(b).ok()) {
            Some(Value::Object(m)) => m,
            _ => {
                // unparsable file: keep it as .bad so the next save does not wipe profiles and the bisect record
                if raw.map_or(false, |b| !b.is_empty()) {
                    let mut bad = self.cfg_path.clone().into_os_string();
                    bad.push(".bad");
                    let _ = fs::rename(&self.cfg_path, PathBuf::from(bad));
                }
                Map::new()
            }
        }
    }

    fn save_raw(&self, c: &Map<String, Value>) -> R<()> {
        // atomic: a reader in another thread never sees a half-written file
        use serde_json::ser::{PrettyFormatter, Serializer};
        use serde::Serialize;
        let mut buf = Vec::new();
        let mut s = Serializer::with_formatter(&mut buf, PrettyFormatter::with_indent(b" "));
        c.serialize(&mut s).map_err(e2s)?;
        if let Some(d) = self.cfg_path.parent() {
            fs::create_dir_all(d).map_err(e2s)?;
        }
        let tid: String = format!("{:?}", std::thread::current().id()).chars().filter(|c| c.is_ascii_digit()).collect();
        let mut tmp = self.cfg_path.clone().into_os_string();
        tmp.push(format!(".{}.{}.tmp", std::process::id(), tid));
        let tmp = PathBuf::from(tmp);
        fs::write(&tmp, buf).map_err(e2s)?;
        fs::rename(&tmp, &self.cfg_path).map_err(e2s)
    }

    /// load -> modify -> save under the one global lock; nothing is saved if `f` fails
    pub fn cfg_edit<T>(&self, f: impl FnOnce(&mut Map<String, Value>) -> R<T>) -> R<T> {
        let _g = lk(&self.lock);
        let mut c = self.load_cfg();
        let r = f(&mut c)?;
        self.save_raw(&c)?;
        Ok(r)
    }

    pub fn find_game(&self) -> Option<PathBuf> {
        let c = self.load_cfg();
        if let Some(g) = c.get("game").and_then(|v| v.as_str()) {
            if !g.is_empty() && Path::new(g).is_dir() {
                return Some(g.into());
            }
        }
        // registry, then libraryfolders.vdf, then common folders on every drive
        let mut roots: Vec<String> = vec![];
        {
            use winreg::enums::*;
            use winreg::RegKey;
            for (hive, key) in [(HKEY_CURRENT_USER, r"Software\Valve\Steam"), (HKEY_LOCAL_MACHINE, r"SOFTWARE\WOW6432Node\Valve\Steam")] {
                if let Ok(k) = RegKey::predef(hive).open_subkey(key) {
                    for name in ["SteamPath", "InstallPath"] {
                        if let Ok(v) = k.get_value::<String, _>(name) {
                            roots.push(v.replace('/', "\\"));
                        }
                    }
                }
            }
        }
        for d in 'A'..='Z' {
            for sub in ["Steam", "SteamLibrary", r"Program Files (x86)\Steam", r"Program Files\Steam", r"Games\Steam", r"Games\SteamLibrary"] {
                roots.push(format!("{}:\\{}", d, sub));
            }
        }
        re!(VDF, r#""path"\s+"([^"]+)""#);
        let mut libs: Vec<String> = vec![];
        for root in roots {
            if !Path::new(&root).is_dir() {
                continue;
            }
            libs.push(root.clone());
            let vdf = Path::new(&root).join("steamapps").join("libraryfolders.vdf");
            if vdf.is_file() {
                let t = fs::read(&vdf).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
                libs.extend(VDF.captures_iter(&t).map(|c| c[1].to_string()));
            }
        }
        let mut seen = std::collections::HashSet::new();
        for lib in libs {
            if !seen.insert(lib.clone()) {
                continue;
            }
            let g = Path::new(&lib.replace("\\\\", "\\")).join("steamapps").join("common").join("MISERY");
            if g.join("MISERY").join("Binaries").join("Win64").is_dir() {
                let gs = path_str(&g);
                let _ = self.cfg_edit(|c| {
                    c.insert("game".into(), Value::String(gs.clone()));
                    Ok(())
                });
                return Some(g);
            }
        }
        None
    }

    pub fn paths(&self) -> Option<Paths> {
        self.find_game().map(|g| Paths::new(&g, &self.local_app))
    }

    pub fn game_running(&self) -> bool {
        (self.hooks.running)()
    }

    pub fn ping(&self) {
        *lk(&self.last_ping) = Instant::now();
    }
}

// ---------- mods.txt ----------
re!(LINE, r"^\s*([^;:\s][^:]*?)\s*:\s*([01])\s*$");

pub fn read_modstxt(p: &Paths) -> R<(Vec<String>, IndexMap<String, bool>)> {
    let raw = match read_text(&p.modstxt) {
        Ok(t) => splitlines(&t),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => vec![],
        Err(e) => return Err(e2s(e)),
    };
    let (mut order, mut state) = (vec![], IndexMap::new());
    for l in raw {
        if let Some(m) = LINE.captures(&l) {
            let n = m[1].to_string();
            if !state.contains_key(&n) {
                order.push(n.clone());
                state.insert(n, &m[2] == "1");
            }
        }
    }
    Ok((order, state))
}

pub fn write_modstxt(p: &Paths, order: &[String], state: &IndexMap<String, bool>) -> R<()> {
    if p.modstxt.is_file() {
        let mut b = p.modstxt.clone().into_os_string();
        b.push(".launcher_bak");
        copy2(&p.modstxt, Path::new(&b)).map_err(e2s)?;
    }
    let mut tmp = p.modstxt.clone().into_os_string();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    // no comment lines: UE4SS 3.x stumbles on them
    let body: String = order.iter().map(|n| format!("{} : {}\n", n, if *state.get(n).unwrap_or(&false) { 1 } else { 0 })).collect();
    fs::write(&tmp, body).map_err(e2s)?;
    fs::rename(&tmp, &p.modstxt).map_err(e2s)
}

/// enabled.txt starts a mod whatever mods.txt says (UE4SS), so "off" must also park it as enabled.txt.off
pub fn set_enabled_txt(p: &Paths, name: &str, on: bool) -> R<()> {
    if name.is_empty() || name.contains(['/', '\\']) || name.contains("..") { return Ok(()) }
    let et = p.mods.join(name).join("enabled.txt");
    let off = et.with_file_name("enabled.txt.off");
    if !on && et.is_file() {
        fs::rename(&et, &off).map_err(e2s)?;
    }
    if on && off.is_file() {
        fs::rename(&off, &et).map_err(e2s)?;
    }
    Ok(())
}

pub fn mod_list(p: &Paths) -> R<Vec<Value>> {
    let (order, state) = read_modstxt(p)?;
    let rd = match fs::read_dir(&p.mods) {
        Ok(r) => Some(r),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None, // no UE4SS yet: empty list, the page still draws
        Err(e) => return Err(format!("{}: '{}'", e, path_str(&p.mods))),
    };
    let mut folders: Vec<String> = rd.into_iter().flatten().flatten().filter(|e| e.path().is_dir()).map(|e| e.file_name().to_string_lossy().into_owned()).filter(|d| d != "shared").collect();
    folders.sort();
    let mut names = order.clone();
    names.extend(folders.into_iter().filter(|d| !order.contains(d)));
    let mut out = vec![];
    for n in names {
        let d = p.mods.join(&n);
        if !d.is_dir() {
            continue;
        }
        let has_script = d.join("Scripts").join("main.lua").is_file() || d.join("dlls").join("main.dll").is_file();
        let (cat, desc) = INFO.iter().find(|x| x.0 == n).map(|x| (pick(x.1), pick(x.2))).unwrap_or((tr!("Другое", "Other"), ""));
        let et = d.join("enabled.txt").is_file();
        out.push(json!({"name": n, "on": *state.get(&n).unwrap_or(&false) || et, "byEnabledTxt": et, "listed": state.contains_key(&n),
                        "system": SYSTEM.contains(&n.as_str()), "cat": cat, "desc": desc, "script": has_script, "lua": d.join("Scripts").join("main.lua").is_file(),
                        "config": find_cfg(p, &n).is_some(), "kind": "lua"}));
    }
    for x in paks(p) {
        let desc = if x.dir != "." { tr!("Пак-мод в Paks\\{}", "Pak mod in Paks\\{}", x.dir) } else { tr!("Пак-мод в Paks", "Pak mod in Paks").to_string() };
        out.push(json!({"name": x.name, "on": x.on, "kind": "pak", "dir": x.dir, "system": false, "listed": true, "byEnabledTxt": false,
                        "cat": tr!("Паки", "Paks"), "desc": desc, "script": false, "config": false}));
    }
    Ok(out)
}

// ---------- log analysis ----------
re!(R_VER, r"UE4SS - (v[\d.]+[^-\n]*)");
re!(R_LOADPATH, r"Loading mods from: (.+)");
re!(R_START, r"Starting (?:Lua|C\+\+) mod '([^']+)'");
re!(R_SCRIPT, r"(?i)Mods[\\/]([^\\/]+)[\\/]Scripts");
re!(R_DIS, r"Mod '([^']+)' disabled in mods.txt");
re!(R_TAG, r"\[Lua\] \[([A-Za-z0-9_]+)\]");
re!(R_ERR, r"\berror\b|failed|not found|attempt to");
re!(R_WARN, r"warn|skipped|could not|unknown");
re!(R_MODNF, r"module '([^']+)' not found");
re!(R_PREFIX, r"^\[[^\]]+\]\s*");

struct ModLog {
    started: bool,
    errors: Vec<String>,
    warnings: Vec<String>,
    off_at_run: bool,
}

fn entry<'a>(mods: &'a mut Vec<(String, ModLog)>, name: &str, started: bool) -> &'a mut ModLog {
    if let Some(i) = mods.iter().position(|m| m.0 == name) {
        return &mut mods[i].1;
    }
    mods.push((name.to_string(), ModLog { started, errors: vec![], warnings: vec![], off_at_run: false }));
    &mut mods.last_mut().unwrap().1
}

pub fn analyze(ctx: &Ctx, p: &Paths) -> Value {
    let mut res = Map::new();
    for (k, v) in [("version", Value::Null), ("path", Value::Null), ("mods", json!({})), ("issues", json!([])), ("logTime", Value::Null), ("last", json!([]))] {
        res.insert(k.into(), v);
    }
    let mut issues: Vec<Value> = vec![];
    let txt = match read_text(&p.log) {
        Ok(t) => t,
        Err(_) => {
            issues.push(json!({"level": "info", "mod": null, "text": tr!("Лога UE4SS ещё нет: запусти игру хотя бы раз.", "No UE4SS log yet: start the game at least once.")}));
            res.insert("issues".into(), Value::Array(issues));
            return Value::Object(res);
        }
    };
    let log_time = mtime(&p.log).unwrap_or(0.0);
    res.insert("logTime".into(), json!(log_time));
    let lines = splitlines(&txt);
    res.insert("version".into(), R_VER.captures(&txt).map(|m| Value::String(m[1].trim().to_string())).unwrap_or(Value::Null));
    let lp = R_LOADPATH.captures(&txt).map(|m| m[1].trim().to_string());
    res.insert("path".into(), lp.clone().map(Value::String).unwrap_or(Value::Null));
    if let Some(lp) = &lp {
        if !lp.is_empty() && !normcase(lp).starts_with(&normcase(&path_str(&p.game))) {
            issues.push(json!({"level": "error", "mod": null, "text": tr!("Игра запущена не из этой папки: {}", "The game was started from another folder: {}", lp)}));
        }
    }
    let mut current: Option<String> = None;
    let mut mods: Vec<(String, ModLog)> = vec![];
    let mut prev_err = false; // the line before was a runtime error: its "stack traceback:" is part of it
    for (i, l) in lines.iter().enumerate() {
        let was_err = std::mem::take(&mut prev_err);
        if let Some(s) = R_START.captures(l) {
            current = Some(s[1].to_string());
            entry(&mut mods, &s[1], true);
            continue;
        }
        if let Some(d) = R_DIS.captures(l) {
            entry(&mut mods, &d[1], false).off_at_run = true;
            continue;
        }
        let tag = R_TAG.captures(l).map(|t| t[1].to_string());
        let who = tag.clone().or_else(|| current.clone());
        let low = l.to_lowercase();
        let msg = R_PREFIX.replace(l, "").to_string();
        // UE4SS's runtime Lua errors carry no [Lua] tag; the mod is the one in the script path of the message or its traceback
        let runtime = low.contains("error executing hook") || low.contains("lua_pcall returned") || msg.starts_with("Error:") || low.contains("error executing script") || low.contains("stack traceback");
        if low.contains("failed to execute main script") || runtime {
            if low.contains("stack traceback") && was_err { prev_err = true; continue; }
            // this line and its traceback lines (they have no timestamp): the first script path that is not a shared library
            let by_path = lines[i..].iter().take(12).enumerate().take_while(|(k, x)| *k == 0 || !R_TS.is_match(x.trim_start_matches('\u{feff}')))
                .flat_map(|(_, x)| R_SCRIPT.captures_iter(x).map(|c| c[1].to_string()).collect::<Vec<_>>())
                .find(|m| !m.eq_ignore_ascii_case("shared"));
            let who = by_path.or(who).filter(|w| !w.is_empty()).unwrap_or_else(|| "?".into());
            entry(&mut mods, &who, true).errors.push(msg);
            prev_err = true;
        } else if tag.is_some() && R_ERR.is_match(&low) {
            entry(&mut mods, &who.unwrap(), true).errors.push(msg);
        } else if tag.is_some() && R_WARN.is_match(&low) {
            entry(&mut mods, &who.unwrap(), true).warnings.push(msg);
        }
    }
    for (n, v) in &mods {
        let mut named = false;
        for e in &v.errors {
            if let Some(mm) = R_MODNF.captures(e) {
                issues.push(json!({"level": "error", "mod": n, "text": tr!("{}: нет библиотеки {} (папка ue4ss/Mods/shared)", "{}: library {} is missing (folder ue4ss/Mods/shared)", n, &mm[1])}));
                named = true;
                break;
            }
        }
        if !named && !v.errors.is_empty() {
            issues.push(json!({"level": "error", "mod": n, "text": tr!("{}: {} ошибок, первая: {}", "{}: {} errors, first: {}", n, v.errors.len(), chars_prefix(&v.errors[0], 160))}));
        }
    }
    let mut mj = Map::new();
    for (n, v) in &mods {
        let mut o = Map::new();
        o.insert("started".into(), json!(v.started));
        o.insert("errors".into(), strs(&v.errors));
        o.insert("warnings".into(), strs(&v.warnings));
        if v.off_at_run {
            o.insert("offAtRun".into(), json!(true));
        }
        mj.insert(n.clone(), Value::Object(o));
    }
    res.insert("mods".into(), Value::Object(mj));
    // mods.txt changed after this run: the per-mod statuses describe an older set
    // run start = the log's first timestamp; without one fall back to the end of the log
    let run_start = lines.first().and_then(|l| log_ts(l));
    res.insert("logStart".into(), json!(run_start));
    res.insert("stale".into(), json!(mtime(&p.modstxt).map(|t| t > run_start.unwrap_or(log_time + 2.0)).unwrap_or(false)));
    let last: Vec<String> = lines[lines.len().saturating_sub(12)..].iter().map(|l| R_PREFIX.replace(l, "").to_string()).collect();
    res.insert("last".into(), strs(&last));
    let newest_crash = glob_all(&p.crashes).iter().map(|d| crash_time(d)).fold(0.0, f64::max);
    if !lines.is_empty() && newest_crash >= run_start.unwrap_or(log_time - 120.0) && !ctx.game_running() {
        // the log stopped without a clean shutdown: the last mod that spoke is the suspect
        let spoke: Vec<String> = lines[lines.len().saturating_sub(40)..].iter().filter_map(|l| R_TAG.captures(l).map(|s| s[1].to_string())).collect();
        issues.push(json!({"level": "error", "mod": spoke.last(),
                           "text": tr!("Последний запуск закончился вылетом (есть свежий отчёт).{}", "The last run ended in a crash (there is a fresh report).{}", spoke.last().map(|s| tr!(" Последним писал мод {}.", " The last mod in the log was {}.", s)).unwrap_or_default())}));
    }
    // game objects kept between frames
    for (m, fs) in crate::lint::lint_mods(p) {
        let names: Vec<String> = fs.iter().take(4).map(|f| tr!("{} (строка {})", "{} (line {})", f.name, f.line)).collect();
        issues.push(json!({"level": "warn", "mod": m,
            "text": tr!("Мод {} хранит объект игры между кадрами: {}. Может уронить игру при смерти, возрождении или входе на сервер.", "Mod {} keeps a game object between frames: {}. This can crash the game on death, respawn or joining a server.", m, names.join(", "))}));
    }
    res.insert("issues".into(), Value::Array(issues));
    Value::Object(res)
}

pub fn judge_real(ctx: &Ctx, p: &Paths, since: f64) -> Judge {
    let a = analyze(ctx, p);
    let crash = glob_all(&p.crashes).iter().any(|d| crash_time(d) >= since);
    let mut bad: Vec<String> = a["mods"].as_object().map(|m| m.iter().filter(|(_, v)| v["errors"].as_array().map(|e| !e.is_empty()).unwrap_or(false)).map(|(k, _)| k.clone()).collect()).unwrap_or_default();
    bad.sort();
    Judge { crash, errors: bad }
}

const CRASH_LOG: &str = "UE4SS_at_crash.log";
const CRASH_XML: &str = "CrashContext.runtime-xml";

/// when the game died: the report's own time. The folder's mtime moves when the log copy lands in it.
pub fn crash_time(d: &Path) -> f64 {
    mtime(&d.join(CRASH_XML)).or_else(|_| mtime(d)).unwrap_or(0.0)
}

re!(R_TS, r"^\[(\d{4})-(\d\d)-(\d\d) (\d\d):(\d\d):(\d\d)(\.\d+)?\]");

/// "[2026-12-07 01:59:59.7404830] ..." (UE4SS writes local time) -> unix seconds
pub fn log_ts(line: &str) -> Option<f64> {
    use windows_sys::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows_sys::Win32::System::Time::{SystemTimeToFileTime, TzSpecificLocalTimeToSystemTime};
    let c = R_TS.captures(line.trim_start_matches('\u{feff}'))?;
    let n = |i: usize| c[i].parse::<u16>().unwrap_or(0);
    let frac: f64 = c.get(7).and_then(|m| format!("0{}", m.as_str()).parse().ok()).unwrap_or(0.0);
    let local = SYSTEMTIME { wYear: n(1), wMonth: n(2), wDayOfWeek: 0, wDay: n(3), wHour: n(4), wMinute: n(5), wSecond: n(6), wMilliseconds: 0 };
    let (mut utc, mut ft) = unsafe { (std::mem::zeroed::<SYSTEMTIME>(), std::mem::zeroed::<FILETIME>()) };
    // the system applies the daylight rule of that date, so old logs convert right too
    if unsafe { TzSpecificLocalTimeToSystemTime(std::ptr::null(), &local, &mut utc) == 0 || SystemTimeToFileTime(&utc, &mut ft) == 0 } {
        return None;
    }
    Some((((ft.dwHighDateTime as u64) << 32) | ft.dwLowDateTime as u64) as f64 / 1e7 - 11_644_473_600.0 + frac)
}

/// first line of a log: it names the run (UE4SS starts every log with a timestamped line)
fn log_head(f: &Path) -> Option<String> {
    use std::io::Read;
    let mut buf = vec![];
    fs::File::open(f).ok()?.take(400).read_to_end(&mut buf).ok()?;
    String::from_utf8_lossy(&buf).lines().next().map(|s| s.to_string())
}


/// One watcher tick. A relaunch overwrites UE4SS.log, so the last two runs' logs are kept in `keep`
/// and a new crash folder gets the newest log that began before the crash, or none.
pub fn track_log(p: &Paths, keep: &Path) {
    let (run, prev) = (keep.join("UE4SS_run.log"), keep.join("UE4SS_prev.log"));
    // newest first, with the time each run began; a run without UE4SS writes no log
    let logs: Vec<(&Path, f64)> = [&p.log, &run, &prev].into_iter().filter(|_| !is_vanilla(p)).filter_map(|f| Some((f.as_path(), log_ts(&log_head(f)?)?))).collect();
    for d in glob_all(&p.crashes) {
        if !d.join(CRASH_XML).is_file() || d.join(CRASH_LOG).exists() {
            continue;
        }
        let t = crash_time(&d);
        if let Some((src, _)) = logs.iter().find(|x| x.1 <= t) {
            let _ = fs::copy(src, d.join(CRASH_LOG));
        }
    }
    // fs::copy keeps the write time on Windows, so "same size and time" means nothing new was logged
    let stamp = |f: &Path| fs::metadata(f).ok().map(|m| (m.len(), m.modified().ok()));
    if p.log.is_file() && stamp(&p.log) != stamp(&run) {
        if run.is_file() && log_head(&run) != log_head(&p.log) {
            let _ = fs::rename(&run, &prev);
        }
        let _ = fs::create_dir_all(keep);
        let _ = fs::copy(&p.log, &run);
    }
}

/// "UE4SS  0x00007ffeeb520000 + afddca" -> ("UE4SS", "afddca")
pub fn stack_frames(stack: &str) -> Vec<(String, String)> {
    stack.lines().filter_map(|l| {
        let mut w = l.split_whitespace();
        let m = w.next()?;
        Some((m.to_string(), w.last().unwrap_or("").to_string()))
    }).collect()
}

/// UE4SS frames on top, called from the game exe, with a repeated frame (Lua VM recursion): a Lua callback
pub fn lua_callback_stack(stack: &str) -> bool {
    let f = stack_frames(stack);
    let n = f.iter().take_while(|x| x.0.eq_ignore_ascii_case("UE4SS")).count();
    let mut seen = std::collections::HashSet::new();
    n > 0 && f.get(n).map(|x| x.0.to_lowercase().contains("shipping")).unwrap_or(false) && f[..n].iter().any(|x| !seen.insert(&x.1))
}

pub fn cause_callback() -> &'static str {
    tr!("Lua-колбэк хука/уведомления обратился к удалённому объекту. Виноват мод с хуком, который держит объект игры (пешку, камеру, виджет) дольше, чем тот живёт.", "A Lua hook or notification callback touched a deleted object. The culprit is a mod with a hook that keeps a game object (pawn, camera, widget) longer than it lives.")
}

/// plain-language guess from the crash message, call stack and mod log
pub fn crash_cause(msg: &str, stack: &str, log_tail: &str) -> &'static str {
    let (m, st, lg) = (msg.to_lowercase(), stack.to_lowercase(), log_tail.to_lowercase());
    if st.contains("nvwgf") || st.contains("atidxx") || st.contains("amdxc") || st.contains("d3d12") || m.contains("gpu crashed") || m.contains("device removed") || m.contains("d3d device") {
        tr!("Видеокарта или драйвер (видеопамять, перегрев, разгон). Обнови драйвер, понизь графику, проверь температуру.", "GPU or driver (video memory, overheating, overclock). Update the driver, lower the graphics, check temperatures.")
    } else if m.contains("out of memory") || m.contains("ran out of") {
        tr!("Не хватило памяти. Закрой лишние программы, увеличь файл подкачки.", "Out of memory. Close other programs, enlarge the page file.")
    } else if lua_callback_stack(stack) {
        cause_callback()
    } else if st.contains("ue4ss") || st.contains("lua") || lg.contains("stack traceback") {
        tr!("Упал UE4SS или Lua-мод. Смотри «последний мод» ниже.", "UE4SS or a Lua mod crashed. See \"last mod\" below.")
    } else if m.contains("0xffffffffffffffff") || m.contains("0x0000000000000000") || m.contains("reading address 0x00000000000") {
        tr!("Обращение к удалённому/пустому объекту. Обычно это Lua-мод, который трогает убитого моба, удалённый предмет или сменившуюся карту.", "Access to a deleted or null object. Usually a Lua mod touching a dead mob, a removed item or a level that has changed.")
    } else if m.contains("assertion failed") || m.contains("fatal error") {
        tr!("Внутренняя ошибка игры (assert). Часто вызвана паком, который подменяет ассеты.", "Internal game error (assert). Often caused by a pak that replaces assets.")
    } else {
        tr!("Причину по отчёту не определить. Смотри последний мод и хвост лога.", "The report does not show the cause. Check the last mod and the end of the log.")
    }
}

re!(R_HOOK, r"\[(?:RegisterHook|NotifyOnNewObject)\] Registered .*? for (?:Function )?(\S.*)$");

/// "/Game/X/BP_Y.BP_Y_C:SGK Damage" -> "SGK Damage"; a class path -> its last part
fn short_name(path: &str) -> &str {
    path.trim().rsplit(|c| c == ':' || c == '.').next().unwrap_or(path)
}

/// hooks registered in this run: (mod, names) when the mod logged "[Lua] [Mod] hooked ..." right after,
/// plus the names nobody claimed
pub fn hooks_in_log(lines: &[String]) -> (Vec<(String, Vec<String>)>, Vec<String>) {
    let (mut by_mod, mut free): (Vec<(String, Vec<String>)>, Vec<String>) = (vec![], vec![]);
    for (i, l) in lines.iter().enumerate() {
        let Some(c) = R_HOOK.captures(l) else { continue };
        let name = short_name(&c[1]).to_string();
        let owner = lines.get(i + 1).filter(|n| n.to_lowercase().contains("hook")).and_then(|n| R_TAG.captures(n)).map(|t| t[1].to_string());
        let list = match owner {
            Some(m) => match by_mod.iter().position(|x| x.0 == m) {
                Some(k) => &mut by_mod[k].1,
                None => { by_mod.push((m, vec![])); &mut by_mod.last_mut().unwrap().1 }
            },
            None => &mut free,
        };
        if !list.contains(&name) { list.push(name); }
    }
    (by_mod, free)
}

/// `hooks_in_log`, then the unclaimed names are looked up in the scripts of the mods that ran
pub fn hook_owners(p: &Paths, lines: &[String]) -> (Vec<(String, Vec<String>)>, Vec<String>) {
    let (mut by_mod, mut free) = hooks_in_log(lines);
    for l in lines {
        let Some(s) = R_START.captures(l) else { continue };
        let src: String = walk_files(&p.mods.join(&s[1]).join("Scripts")).iter().filter(|f| ext_of(f) == ".lua")
            .map(|f| read_text(f).unwrap_or_default()).collect();
        let mine: Vec<String> = free.iter().filter(|n| src.contains(n.as_str())).cloned().collect();
        if mine.is_empty() { continue; }
        match by_mod.iter().position(|x| x.0 == s[1]) {
            Some(k) => for n in mine { if !by_mod[k].1.contains(&n) { by_mod[k].1.push(n); } },
            None => by_mod.push((s[1].to_string(), mine)),
        }
    }
    free.retain(|n| !by_mod.iter().any(|x| x.1.contains(n)));
    (by_mod, free)
}

/// everything the UI shows for one crash folder
fn crash_info(p: &Paths, d: &Path) -> Map<String, Value> {
    re!(R_MSG, r"(?s)<ErrorMessage>(.*?)</ErrorMessage>");
    re!(R_PSTACK, r"(?s)<PCallStack>(.*?)</PCallStack>");
    re!(R_STACK, r"(?s)<CallStack>(.*?)</CallStack>");
    re!(R_HASH, r"<PCallStackHash>([^<]+)</PCallStackHash>");
    let t = crash_time(d);
    let mut info = Map::new();
    info.insert("time".into(), json!(t));
    info.insert("name".into(), json!(d.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()));
    let txt = read_text(&d.join(CRASH_XML)).unwrap_or_default();
    let summary = R_MSG.captures(&txt).map(|m| chars_prefix(m[1].trim(), 300)).unwrap_or_default();
    // the crashed thread is in PCallStack; the first CallStack is usually empty
    let cap = |r: &regex::Regex| r.captures(&txt).map(|m| m[1].trim().to_string()).filter(|s| !s.is_empty());
    let stack = cap(&R_PSTACK).or_else(|| cap(&R_STACK)).unwrap_or_default();
    info.insert("hash".into(), json!(R_HASH.captures(&txt).map(|m| m[1].trim().to_string()).unwrap_or_default()));
    // the log copy made when the game died
    let lg = read_text(&d.join(CRASH_LOG)).unwrap_or_default();
    let mut lines = splitlines(&lg);
    if lines.first().and_then(|l| log_ts(l)).map(|a| a > t).unwrap_or(false) {
        // copied too late: this is the next run's log and says nothing about the crash
        info.insert("logStale".into(), json!(true));
        lines.clear();
    }
    let tail: Vec<String> = lines[lines.len().saturating_sub(15)..].iter().map(|s| chars_prefix(s.trim(), 220)).collect();
    let last_mod = lines.iter().rev().find_map(|l| R_TAG.captures(l).map(|c| c[1].to_string()));
    let lua_err: Vec<String> = lines.iter().filter(|l| { let x = l.to_lowercase(); x.contains("[lua]") && (x.contains("error") || x.contains("traceback") || x.contains("attempt to")) })
        .rev().take(5).map(|s| chars_prefix(s.trim(), 220)).collect();
    let cause = crash_cause(&summary, &stack, &tail.join("\n"));
    info.insert("cause".into(), json!(cause));
    if cause == cause_callback() && !lines.is_empty() {
        let (by_mod, free) = hook_owners(p, &lines);
        let hooks: Vec<Value> = by_mod.iter().map(|(m, names)| {
            let tag = format!("[Lua] [{}]", m);
            let mut last: Vec<String> = lines.iter().rev().filter(|l| l.contains(&tag)).take(3).map(|l| chars_prefix(R_PREFIX.replace(l, "").trim(), 200)).collect();
            last.reverse();
            json!({"mod": m, "names": names, "last": last})
        }).collect();
        info.insert("hooks".into(), Value::Array(hooks));
        if !free.is_empty() { info.insert("hooksUnknown".into(), strs(&free)); }
    }
    if let Some(m) = last_mod { info.insert("lastMod".into(), json!(m)); }
    if !tail.is_empty() { info.insert("tail".into(), strs(&tail)); }
    if !lua_err.is_empty() { info.insert("luaErrors".into(), strs(&lua_err)); }
    info.insert("summary".into(), json!(summary));
    if !stack.is_empty() {
        info.insert("stack".into(), strs(&stack.lines().take(40).map(|s| s.trim().to_string()).collect::<Vec<_>>()));
    }
    info
}

/// crashes grouped by call stack hash, newest group first; each entry is the group's newest crash plus
/// `count` and `first` (time of the oldest one)
pub fn crashes(p: &Paths) -> Vec<Value> {
    // cached: a report does not change once its log copy is in
    static CACHE: LazyLock<Mutex<std::collections::HashMap<(PathBuf, bool, u64, bool), Map<String, Value>>>> = LazyLock::new(Default::default);
    let mut dirs: Vec<(f64, PathBuf)> = glob_all(&p.crashes).into_iter().map(|d| (crash_time(&d), d)).collect();
    dirs.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    let mut groups: IndexMap<String, Map<String, Value>> = IndexMap::new();
    for (t, d) in dirs {
        let key = (d.clone(), d.join(CRASH_LOG).exists(), t.to_bits(), crate::i18n::en()); // xml time in the key: a half-written report is read again
        let info = lk(&CACHE).get(&key).cloned();
        let info = info.unwrap_or_else(|| {
            let i = crash_info(p, &d);
            lk(&CACHE).insert(key, i.clone());
            i
        });
        // reports without a hash stay on their own
        let hash = info["hash"].as_str().filter(|h| !h.is_empty()).map(|h| h.to_string()).unwrap_or_else(|| path_str(&d));
        let g = groups.entry(hash).or_insert(info);
        g.insert("count".into(), json!(g.get("count").and_then(|c| c.as_i64()).unwrap_or(0) + 1));
        g.insert("first".into(), json!(t));
    }
    groups.into_values().take(8).map(Value::Object).collect()
}

// ---------- paks ----------
pub struct Pak {
    pub name: String,
    pub dir: String,
    pub on: bool,
    pub size: u64,
}

impl Pak {
    pub fn json(&self) -> Value {
        json!({"name": self.name, "dir": self.dir, "on": self.on, "size": self.size})
    }
}

fn cut(s: &str, n: usize) -> String {
    let c: Vec<char> = s.chars().collect();
    c[..c.len().saturating_sub(n)].iter().collect()
}

pub fn paks(p: &Paths) -> Vec<Pak> {
    let mut out = vec![];
    for root in [p.paks.clone(), p.paks.join("~mods"), p.paks.join("LogicMods")] {
        let dir = rel(&root, &p.paks);
        for f in glob_ext(&root, ".pak") {
            let n = f.file_name().unwrap().to_string_lossy().into_owned();
            if n.starts_with("MISERY-Windows") || n.starts_with("global") || n.starts_with("pakchunk") {
                continue;
            }
            let ucas = f.with_extension("ucas");
            let size = fs::metadata(if ucas.is_file() { &ucas } else { &f }).map(|m| m.len()).unwrap_or(0);
            out.push(Pak { name: cut(&n, 4), dir: dir.clone(), on: true, size });
        }
        for f in glob_ext(&root, ".pak.off") {
            out.push(Pak { name: cut(&f.file_name().unwrap().to_string_lossy(), 8), dir: dir.clone(), on: false, size: 0 });
        }
    }
    out
}

pub fn toggle_pak(p: &Paths, d: &str, name: &str, on: bool) -> R<()> {
    let root = p.paks.join(d);
    for ext in ["pak", "ucas", "utoc", "sig"] {
        let (a, b) = (root.join(format!("{}.{}", name, ext)), root.join(format!("{}.{}.off", name, ext)));
        let (src, dst) = if on { (b, a) } else { (a, b) };
        if src.is_file() {
            fs::rename(&src, &dst).map_err(e2s)?;
        }
    }
    Ok(())
}

// ---------- clean game: nothing is deleted, only renamed to .off and back ----------
pub fn is_vanilla(p: &Paths) -> bool {
    !p.win64.join("dwmapi.dll").is_file() && p.win64.join("dwmapi.dll.off").is_file()
}

pub fn set_vanilla(ctx: &Ctx, p: &Paths, on: bool) -> R<()> {
    let dll = p.win64.join("dwmapi.dll");
    let off = p.win64.join("dwmapi.dll.off");
    ctx.cfg_edit(|c| {
        // without a dwmapi.dll is_vanilla() never turns true, so the recorded paks mark the state too
        let van = is_vanilla(p) || c.contains_key("vanilla_paks");
        if on && !van {
            let moved = dll.is_file();
            if moved {
                fs::rename(&dll, &off).map_err(e2s)?; // UE4SS is not loaded at all -> no Lua mods
            }
            let live: Vec<Pak> = paks(p).into_iter().filter(|x| x.on).collect();
            for (i, x) in live.iter().enumerate() {
                if let Err(e) = toggle_pak(p, &x.dir, &x.name, false) {
                    // half way: put back what was renamed, or "vanilla_paks" would never list those paks
                    for y in &live[..i] { let _ = toggle_pak(p, &y.dir, &y.name, true); }
                    if moved { let _ = fs::rename(&off, &dll); }
                    return Err(e);
                }
            }
            c.insert("vanilla_paks".into(), Value::Array(live.iter().map(|x| json!([x.dir, x.name])).collect()));
        } else if !on && van {
            if off.is_file() {
                fs::rename(&off, &dll).map_err(e2s)?;
            }
            if let Some(Value::Array(l)) = c.shift_remove("vanilla_paks") {
                for it in l {
                    if let (Some(d), Some(n)) = (it[0].as_str(), it[1].as_str()) {
                        toggle_pak(p, d, n, true)?;
                    }
                }
            }
        }
        Ok(())
    })
}

pub fn install_ue4ss(p: &Paths, base: &include_dir::Dir) -> R<()> {
    // copies the bundled UE4SS base; never overwrites a file that is already there
    fn walk(d: &include_dir::Dir, p: &Paths) -> R<()> {
        for f in d.files() {
            let dst = p.win64.join(f.path());
            if !dst.exists() {
                if let Some(par) = dst.parent() {
                    fs::create_dir_all(par).map_err(e2s)?;
                }
                fs::write(&dst, f.contents()).map_err(e2s)?;
            }
        }
        for s in d.dirs() {
            walk(s, p)?;
        }
        Ok(())
    }
    walk(base, p)
}

/// Diyagi's Workshop UE4SS fork: its dwmapi.dll boots UE4SS from the Workshop and reads mods from there,
/// so mods the launcher puts in ue4ss/Mods are not loaded. It leaves override.txt next to the game exe.
pub fn diyagi_fork(p: &Paths) -> bool {
    p.win64.join("override.txt").is_file()
}

/// back to the bundled UE4SS: the fork's files are renamed (*.diyagi_off), nothing is deleted
pub fn remove_fork(p: &Paths, base: &include_dir::Dir) -> R<()> {
    for n in ["override.txt", "dwmapi.dll", "UE4SS-settings.ini"] {
        let f = p.win64.join(n);
        if f.is_file() {
            let off = p.win64.join(format!("{}.diyagi_off", n));
            let _ = fs::remove_file(&off);
            fs::rename(&f, &off).map_err(e2s)?;
        }
    }
    install_ue4ss(p, base)
}

// ---------- any mod's settings file: ini (with or without "; @" hints), lua "Key = value" lines, flat json ----------
const CFG_NAMES: [&str; 8] = ["config.ini", "settings.ini", "options.ini", "config.lua", "settings.lua", "options.lua", "config.json", "settings.json"];

pub fn find_cfg(p: &Paths, name: &str) -> Option<PathBuf> {
    let d = p.mods.join(name);
    for sub in ["", "Scripts", "config", "Config"] {
        for n in CFG_NAMES {
            let f = d.join(sub).join(n);
            if f.is_file() {
                return Some(f);
            }
        }
    }
    for sub in ["", "Scripts"] {
        let mut v = glob_ext(&d.join(sub), ".ini");
        v.extend(glob_ext(&d.join(sub), ".json"));
        v.sort();
        if let Some(f) = v.into_iter().next() {
            return Some(f);
        }
    }
    None
}

re!(LUA_LINE, r#"^(\s*)([A-Za-z_][A-Za-z0-9_]*)(\s*=\s*)(true|false|-?\d+(?:\.\d+)?|"[^"\n]*"|'[^'\n]*')(\s*,?)\s*(?:--\s*(.*))?$"#);

fn guess(k: &str, v: &str, label: Option<&str>) -> Map<String, Value> {
    let b = matches!(v.to_lowercase().as_str(), "true" | "false");
    let mut m = Map::new();
    m.insert("type".into(), json!(if b { "bool" } else { "text" }));
    m.insert("label".into(), json!(label.filter(|l| !l.is_empty()).unwrap_or(k)));
    m.insert("key".into(), json!(k));
    m.insert("value".into(), json!(if b { v.to_lowercase() } else { v.to_string() }));
    m
}

pub fn ext_of(f: &Path) -> String {
    f.extension().map(|e| format!(".{}", e.to_string_lossy().to_lowercase())).unwrap_or_default()
}

pub fn read_config(p: &Paths, name: &str) -> R<Value> {
    let f = match find_cfg(p, name) {
        Some(f) => f,
        None => return Ok(json!({"title": name, "fields": [], "file": null})),
    };
    let ext = ext_of(&f);
    let (mut title, mut cat, mut hint) = (name.to_string(), String::new(), String::new());
    let mut meta: Option<Map<String, Value>> = None;
    let mut fields: Vec<Value> = vec![];
    let mut help = std::collections::HashMap::new();
    let text = read_text(&f).map_err(e2s)?;
    if ext == ".json" {
        if let Ok(Value::Object(data)) = serde_json::from_str::<Value>(&text) {
            for (k, v) in data {
                let (t, val) = match &v {
                    Value::Bool(b) => ("bool", if *b { "true" } else { "false" }.to_string()),
                    Value::Number(_) | Value::String(_) => ("text", py_str(&v)),
                    _ => continue,
                };
                fields.push(json!({"type": t, "label": k, "key": k, "value": val, "cat": ""}));
            }
        }
    } else if ext == ".lua" {
        for l in splitlines(&text) {
            let t = l.trim();
            if t.starts_with("--") && t.chars().count() > 2 {
                hint = t.trim_start_matches(|c| c == '-' || c == ' ').trim().to_string(); // a comment line right above a value labels it
                continue;
            }
            if let Some(m) = LUA_LINE.captures(&l) {
                let v = m[4].trim_matches(|c| c == '"' || c == '\'');
                let lab = m.get(6).map(|x| x.as_str()).filter(|x| !x.is_empty()).or(if hint.is_empty() { None } else { Some(hint.as_str()) });
                let mut g = guess(&m[2], v, lab);
                g.insert("cat".into(), json!(""));
                fields.push(Value::Object(g));
            }
            hint.clear();
        }
    } else {
        let mut sec = String::new();
        for l in splitlines(&text) {
            let t = l.trim();
            if t.starts_with('[') && t.ends_with(']') && t.len() >= 2 {
                cat = t[1..t.len() - 1].to_string();
                sec = cat.clone();
            } else if let Some(r) = t.strip_prefix("; @title ") {
                title = r.to_string();
            } else if let Some((k, h)) = t.strip_prefix("; @help ").and_then(|r| r.split_once(' ')) {
                help.insert(k.to_string(), h.trim().to_string());
            } else if let Some(r) = t.strip_prefix("; @category ") {
                cat = r.split_once(' ').map(|x| x.1).unwrap_or(r).to_string();
            } else if let Some(r) = t.strip_prefix("; @bool ") {
                let mut m = Map::new();
                m.insert("type".into(), json!("bool"));
                m.insert("label".into(), json!(r));
                meta = Some(m);
            } else if let Some(r) = t.strip_prefix("; @number ") {
                let a: Vec<&str> = r.splitn(4, ' ').collect();
                let f = |i: usize| -> R<f64> { py_float(&json!(a.get(i).ok_or("list index out of range")?)) };
                let mut m = Map::new();
                m.insert("type".into(), json!("number"));
                m.insert("min".into(), json!(f(0)?));
                m.insert("max".into(), json!(f(1)?));
                m.insert("step".into(), json!(f(2)?));
                m.insert("label".into(), json!(a.get(3).copied().unwrap_or("")));
                meta = Some(m);
            } else if matches!(t.chars().next(), Some(';') | Some('#')) && t.chars().count() > 1 && !t.starts_with("; @") {
                hint = t.trim_start_matches(|c| c == ';' || c == '#' || c == ' ').trim().to_string();
                continue;
            } else if t.contains('=') && !matches!(t.chars().next(), Some(';') | Some('#')) {
                let (k, v) = t.split_once('=').unwrap();
                let (k, v) = (k.trim(), v.trim());
                let mut fd = match meta.take() {
                    Some(m) => m,
                    None => guess(k, v, if hint.is_empty() { None } else { Some(&hint) }),
                };
                let is_bool = fd["type"] == "bool";
                fd.insert("key".into(), json!(k));
                fd.insert("value".into(), json!(if is_bool { v.to_lowercase() } else { v.to_string() }));
                fd.insert("cat".into(), json!(cat));
                fd.insert("sec".into(), json!(sec)); // the real [section]; "; @category" only changes the UI group
                fields.push(Value::Object(fd));
            }
            hint.clear();
        }
    }
    for fd in fields.iter_mut() {
        if let Some(h) = fd["key"].as_str().and_then(|k| help.get(k)) { fd["help"] = json!(h); }
    }
    // the same key in two ini sections: one field per section, keyed "section|key"
    if ext_of(&f) == ".ini" {
        let keys: Vec<String> = fields.iter().map(|fd| fd["key"].as_str().unwrap_or("").to_string()).collect();
        for fd in fields.iter_mut() {
            let k = fd["key"].as_str().unwrap_or("").to_string();
            if keys.iter().filter(|x| **x == k).count() > 1 { fd["key"] = json!(format!("{}|{}", fd["sec"].as_str().unwrap_or(""), k)); }
        }
    }
    Ok(json!({"title": title, "fields": fields, "file": rel(&f, &p.mods)}))
}

fn utf16(b: &[u8]) -> bool { b.starts_with(&[0xFF, 0xFE]) || b.starts_with(&[0xFE, 0xFF]) }

fn backup_and_replace(f: &Path, out: &[u8]) -> R<()> {
    let mut b = f.as_os_str().to_owned();
    b.push(".launcher_bak");
    if !Path::new(&b).exists() { copy2(f, Path::new(&b)).map_err(e2s)?; } // the first backup is the player's original: keep it
    let mut t = f.as_os_str().to_owned();
    t.push(".tmp");
    let t = PathBuf::from(t);
    fs::write(&t, out).map_err(e2s)?;
    fs::rename(&t, f).map_err(e2s) // mods that poll their file pick the change up in game too
}

/// the mod's own defaults: ModConfigLib writes config.default.ini next to config.ini when the mod loads
fn defaults_of(p: &Paths, name: &str) -> Option<Map<String, Value>> {
    let f = find_cfg(p, name)?.with_file_name("config.default.ini");
    let m: Map<String, Value> = splitlines(&read_text(&f).ok()?).iter().map(|l| l.trim())
        .filter(|l| !l.starts_with(';') && l.contains('='))
        .map(|l| { let (k, v) = l.split_once('=').unwrap(); (k.trim().to_string(), json!(v.trim())) }).collect();
    (!m.is_empty()).then_some(m)
}

pub fn reset_config(p: &Paths, name: &str) -> R<()> {
    let d = defaults_of(p, name).ok_or(tr!("у этого мода нет файла заводских настроек: запусти игру с ним один раз", "this mod has no defaults file yet: run the game with it once"))?;
    write_config(p, name, &d)
}

pub fn has_defaults(p: &Paths, name: &str) -> bool { defaults_of(p, name).is_some() }

pub(crate) fn lua_escape(s: &str) -> String {
    let mut o = String::new();
    for c in s.chars() {
        match c {
            '\\' => o.push_str("\\\\"),
            '"' => o.push_str("\\\""),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            c if c.is_control() => o.push_str(&format!("\\{}", c as u32)),
            c => o.push(c),
        }
    }
    o
}

pub fn write_config(p: &Paths, name: &str, values: &Map<String, Value>) -> R<()> {
    let f = find_cfg(p, name).ok_or(tr!("у мода нет файла настроек", "this mod has no settings file"))?;
    let ext = ext_of(&f);
    // not valid UTF-8 (cp1251 comments): edit it as one char per byte so every other byte is written back untouched
    let bytes = fs::read(&f).map_err(e2s)?;
    let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&bytes).to_vec();
    if utf16(&bytes) { return Err(tr!("файл в UTF-16: измени его вручную", "the file is UTF-16: edit it by hand").into()); }
    let raw_mode = ext != ".json" && std::str::from_utf8(&bytes).is_err();
    let text = if raw_mode { bytes.iter().map(|&b| b as char).collect::<String>().replace("\r\n", "\n").replace('\r', "\n") } else { read_text(&f).map_err(e2s)? };
    // raw mode is cp1251 in practice: typed Cyrillic goes in as cp1251 bytes, anything else unknown becomes '?'
    let enc = |s: String| -> String {
        if !raw_mode { return s; }
        s.chars().map(|c| match c as u32 {
            0..=0x7F => c,
            0x410..=0x44F => char::from_u32(c as u32 - 0x410 + 0xC0).unwrap(),
            0x401 => char::from_u32(0xA8).unwrap(),
            0x451 => char::from_u32(0xB8).unwrap(),
            _ => '?',
        }).collect()
    };
    let out;
    if ext == ".json" {
        let mut data: Value = serde_json::from_str(&text).map_err(e2s)?;
        let obj = data.as_object_mut().ok_or("argument of type 'int' is not iterable")?;
        for (k, v) in values {
            if let Some(old) = obj.get(k) {
                let nv = match old {
                    Value::Bool(_) => json!(is_one_of(v, &["true"])),
                    Value::Number(n) if n.is_f64() => json!(py_float(v)?),
                    Value::Number(_) => json!(py_float(v)?.trunc() as i64),
                    _ => json!(py_str(v)),
                };
                obj.insert(k.clone(), nv);
            }
        }
        out = serde_json::to_string_pretty(&data).map_err(e2s)?;
    } else {
        // raw mode splits on LF only: byte 0x85 ("…" in cp1251) is a line break for splitlines
        let mut lines = if raw_mode { text.lines().map(String::from).collect() } else { splitlines(&text) };
        let mut sec = String::new();
        for l in lines.iter_mut() {
            if ext == ".lua" {
                if let Some(m) = LUA_LINE.captures(l) {
                    if let Some(v) = values.get(&m[2]) {
                        let old = m.get(4).unwrap();
                        let nv = if matches!(v, Value::Bool(_)) || old.as_str() == "true" || old.as_str() == "false" {
                            (if is_one_of(v, &["true"]) { "true" } else { "false" }).to_string()
                        } else if old.as_str().starts_with('"') || old.as_str().starts_with('\'') {
                            enc(format!("\"{}\"", lua_escape(&py_str(v))))
                        } else {
                            // an unquoted value is a number: anything else would land in the mod as Lua code
                            let f = py_float(v)?;
                            if !f.is_finite() { return Err(format!("{}: not a number", &m[2])); }
                            f.to_string()
                        };
                        *l = format!("{}{}{}", &l[..old.start()], nv, &l[old.end()..]);
                    }
                }
            } else {
                let t = l.trim();
                if t.starts_with('[') && t.ends_with(']') && t.len() >= 2 {
                    sec = t[1..t.len() - 1].to_string();
                } else if t.contains('=') && !matches!(t.chars().next(), Some(';') | Some('#')) {
                    let k = t.split_once('=').unwrap().0.trim();
                    // a key that exists in two sections is listed as "section|key"
                    if let Some(v) = values.get(&format!("{}|{}", sec, k)).or_else(|| values.get(k)) {
                        let i = l.find('=').unwrap();
                        let vs = match v {
                            Value::Bool(true) => "true".to_string(),
                            Value::Bool(false) => "false".to_string(),
                            o => py_str(o),
                        };
                        if vs.chars().any(|c| c.is_control()) { return Err(format!("{}: control characters are not allowed", k)); }
                        *l = format!("{}{}{}", &l[..i + 1], if l[..i].ends_with(' ') { " " } else { "" }, enc(vs));
                    }
                }
            }
        }
        out = lines.join("\n") + "\n";
    }
    if raw_mode { backup_and_replace(&f, &out.chars().map(|c| c as u8).collect::<Vec<u8>>()) } else { backup_and_replace(&f, out.as_bytes()) }
}

// ---------- engine-side ini files as forms: a curated list per file; nothing outside the list is ever written ----------
type Ex = Option<(f64, f64, f64)>;
type Fld = (&'static str, &'static str, &'static str, Tr, Ex);
const Q: Ex = Some((0.0, 4.0, 1.0));
const GUS: &str = "/Script/Engine.GameUserSettings";

const GAME_F: &[Fld] = &[
    (GUS, "FullscreenMode", "num", ("Режим окна (0 полный экран, 1 окно без рамки, 2 окно)", "Window mode (0 fullscreen, 1 borderless, 2 windowed)"), Some((0.0, 2.0, 1.0))),
    (GUS, "ResolutionSizeX", "text", ("Ширина экрана", "Screen width"), None),
    (GUS, "ResolutionSizeY", "text", ("Высота экрана", "Screen height"), None),
    (GUS, "FrameRateLimit", "num", ("Лимит FPS (0 без лимита)", "FPS limit (0 = none)"), Some((0.0, 300.0, 5.0))),
    (GUS, "bUseVSync", "boolTF", ("Вертикальная синхронизация", "VSync"), None),
    (GUS, "bUseDynamicResolution", "boolTF", ("Динамическое разрешение", "Dynamic resolution"), None),
    (GUS, "bUseHDRDisplayOutput", "boolTF", ("HDR", "HDR"), None),
    ("ScalabilityGroups", "sg.ViewDistanceQuality", "num", ("Дальность прорисовки", "View distance"), Q),
    ("ScalabilityGroups", "sg.AntiAliasingQuality", "num", ("Сглаживание", "Anti-aliasing"), Q),
    ("ScalabilityGroups", "sg.ShadowQuality", "num", ("Тени", "Shadows"), Q),
    ("ScalabilityGroups", "sg.GlobalIlluminationQuality", "num", ("Глобальное освещение", "Global illumination"), Q),
    ("ScalabilityGroups", "sg.ReflectionQuality", "num", ("Отражения", "Reflections"), Q),
    ("ScalabilityGroups", "sg.PostProcessQuality", "num", ("Постобработка", "Post-processing"), Q),
    ("ScalabilityGroups", "sg.TextureQuality", "num", ("Текстуры", "Textures"), Q),
    ("ScalabilityGroups", "sg.EffectsQuality", "num", ("Эффекты", "Effects"), Q),
    ("ScalabilityGroups", "sg.FoliageQuality", "num", ("Растительность", "Foliage"), Q),
    ("ScalabilityGroups", "sg.ShadingQuality", "num", ("Шейдинг", "Shading"), Q),
    ("ScalabilityGroups", "sg.LandscapeQuality", "num", ("Ландшафт", "Landscape"), Q),
];
const ENGINE_F: &[Fld] = &[
    ("SystemSettings", "r.MotionBlurQuality", "num", ("Размытие в движении (0 выкл)", "Motion blur (0 = off)"), Some((0.0, 4.0, 1.0))),
    ("SystemSettings", "r.SceneColorFringeQuality", "num", ("Хроматическая аберрация (0 выкл)", "Chromatic aberration (0 = off)"), Some((0.0, 1.0, 1.0))),
    ("SystemSettings", "r.DepthOfFieldQuality", "num", ("Глубина резкости (0 выкл)", "Depth of field (0 = off)"), Some((0.0, 4.0, 1.0))),
    ("SystemSettings", "r.BloomQuality", "num", ("Свечение (bloom, 0 выкл)", "Bloom (0 = off)"), Some((0.0, 5.0, 1.0))),
    ("SystemSettings", "r.LensFlareQuality", "num", ("Блики линз (0 выкл)", "Lens flares (0 = off)"), Some((0.0, 3.0, 1.0))),
    ("SystemSettings", "r.Tonemapper.Sharpen", "num", ("Резкость", "Sharpening"), Some((0.0, 2.0, 0.1))),
    ("SystemSettings", "r.Tonemapper.GrainQuantization", "num", ("Зерно тонмаппера (0 выкл)", "Tonemapper grain (0 = off)"), Some((0.0, 1.0, 1.0))),
    ("SystemSettings", "r.ScreenPercentage", "num", ("Разрешение рендера (%)", "Render resolution (%)"), Some((50.0, 200.0, 5.0))),
    ("SystemSettings", "r.MaxAnisotropy", "num", ("Анизотропная фильтрация", "Anisotropic filtering"), Some((0.0, 16.0, 2.0))),
];
const UE4SS_F: &[Fld] = &[
    ("Debug", "ConsoleEnabled", "bool01", ("Консоль UE4SS (окно с логом)", "UE4SS console (log window)"), None),
    ("Debug", "GuiConsoleEnabled", "bool01", ("GUI-консоль (live view, дампы)", "GUI console (live view, dumps)"), None),
    ("Debug", "GuiConsoleVisible", "bool01", ("GUI-консоль открыта при старте", "GUI console visible at start"), None),
    ("Debug", "ToggleGuiKey", "text", ("Клавиша GUI-консоли", "GUI console key"), None),
    ("Debug", "GraphicsAPI", "text", ("Графика GUI-консоли (opengl / dx11 / d3d11)", "GUI console renderer (opengl / dx11 / d3d11)"), None),
    ("Debug", "GuiConsoleFontScaling", "num", ("Масштаб шрифта GUI-консоли", "GUI console font scale"), Some((1.0, 4.0, 1.0))),
    ("Debug", "GuiConsoleMonospaceTextEditors", "bool01", ("Моноширинный шрифт в редакторах GUI-консоли", "Monospace font in GUI console editors"), None),
    ("General", "EnableHotReloadSystem", "bool01", ("Горячая перезагрузка модов клавишей", "Hot reload of mods by key"), None),
    ("General", "HotReloadKey", "text", ("Клавиша перезагрузки (с Ctrl)", "Reload key (with Ctrl)"), None),
    ("General", "EnableAutoReloadingLuaMods", "bool01", ("Перезагружать Lua-моды при изменении файлов", "Reload Lua mods when their files change"), None),
    ("General", "UseCache", "bool01", ("Кэш сканирования (быстрее запуск)", "Scan cache (faster start)"), None),
    ("General", "InvalidateCacheIfDLLDiffers", "bool01", ("Сбрасывать кэш после обновления игры", "Drop the cache after a game update"), None),
    ("General", "SecondsToScanBeforeGivingUp", "num", ("Сколько секунд сканировать игру", "Seconds to scan before giving up"), Some((30.0, 600.0, 10.0))),
    ("General", "DoEarlyScan", "bool01", ("Ранний скан (быстрее старт, может быть нестабильно)", "Early scan (faster start, may be unstable)"), None),
    ("General", "DefaultExecuteInGameThreadMethod", "text", ("Как выполнять в игровом потоке (EngineTick / ProcessEvent)", "Game thread method (EngineTick / ProcessEvent)"), None),
    ("Memory", "MaxMemoryUsageDuringAssetLoading", "num", ("Лимит памяти при загрузке ассетов (%)", "Memory limit while loading assets (%)"), Some((10.0, 100.0, 5.0))),
    ("Threads", "SigScannerNumThreads", "num", ("Потоков сканера", "Scanner threads"), Some((1.0, 32.0, 1.0))),
    ("ObjectDumper", "LoadAllAssetsBeforeDumpingObjects", "bool01", ("Дамп объектов: загружать все ассеты", "Object dumper: load all assets first"), None),
    ("CXXHeaderGenerator", "DumpOffsetsAndSizes", "bool01", ("Генератор заголовков: смещения и размеры", "Header generator: offsets and sizes"), None),
];

pub struct IniSet {
    title: &'static str,
    path: PathBuf,
    fields: &'static [Fld],
}

pub fn ini_set(ctx: &Ctx, p: &Paths, sid: &str) -> Option<IniSet> {
    let saved = |n: &str| ctx.local_app.join("MISERY").join("Saved").join("Config").join("Windows").join(n);
    match sid {
        "__game" => Some(IniSet { title: tr!("Игра: экран и графика", "Game: display and graphics"), path: saved("GameUserSettings.ini"), fields: GAME_F }),
        "__engine" => Some(IniSet { title: tr!("Эффекты картинки", "Image effects"), path: saved("Engine.ini"), fields: ENGINE_F }),
        "__ue4ss" => Some(IniSet { title: "UE4SS", path: p.ue4ss.join("UE4SS-settings.ini"), fields: UE4SS_F }),
        _ => None,
    }
}

fn ini_vals(lines: &[String]) -> std::collections::HashMap<(String, String), String> {
    let (mut sec, mut vals) = (String::new(), std::collections::HashMap::new());
    for l in lines {
        let t = l.trim();
        if t.starts_with('[') && t.ends_with(']') && t.len() >= 2 {
            sec = t[1..t.len() - 1].to_string();
        } else if t.contains('=') && !t.starts_with(';') {
            let (k, v) = t.split_once('=').unwrap();
            vals.insert((sec.clone(), k.trim().to_string()), v.trim().to_string());
        }
    }
    vals
}

fn file_lines(f: &Path) -> Vec<String> {
    if f.is_file() {
        splitlines(&read_text(f).unwrap_or_default())
    } else {
        vec![]
    }
}

pub fn read_ini_set(set: &IniSet, sid: &str) -> R<Value> {
    let vals = ini_vals(&file_lines(&set.path));
    let mut out = vec![];
    for (s, k, typ, label, ex) in set.fields {
        let v = vals.get(&(s.to_string(), k.to_string()));
        if v.is_none() && sid != "__engine" {
            continue; // only offer keys the file has (engine cvars may be added)
        }
        let cat = if s.starts_with('/') { s.rsplit('.').next().unwrap_or(s) } else { s };
        let mut d = Map::new();
        d.insert("key".into(), json!(format!("{}|{}", s, k)));
        d.insert("label".into(), json!(pick(*label)));
        d.insert("cat".into(), json!(cat));
        match *typ {
            "bool01" => {
                d.insert("type".into(), json!("bool"));
                d.insert("value".into(), json!(if v.map(|x| x.as_str()) == Some("1") { "true" } else { "false" }));
            }
            "boolTF" => {
                d.insert("type".into(), json!("bool"));
                d.insert("value".into(), json!(if v.map(|x| x.to_lowercase()).as_deref() == Some("true") { "true" } else { "false" }));
            }
            "num" => {
                let ex = ex.unwrap();
                d.insert("type".into(), json!("number"));
                d.insert("min".into(), jnum(ex.0));
                d.insert("max".into(), jnum(ex.1));
                d.insert("step".into(), jnum(ex.2));
                let val = match v {
                    Some(x) if !x.is_empty() => trim_float(py_float(&json!(x))?),
                    _ => String::new(),
                };
                d.insert("value".into(), json!(val));
                d.insert("unset".into(), json!(v.is_none()));
            }
            _ => {
                d.insert("type".into(), json!("text"));
                d.insert("value".into(), json!(v.cloned().unwrap_or_default()));
            }
        }
        out.push(Value::Object(d));
    }
    let note = tr!("Применится при следующем запуске игры.{}", "Applied the next time the game starts.{}", if sid == "__engine" { tr!(" Пустое значение = как в игре по умолчанию.", " Empty value = game default.") } else { "" });
    Ok(json!({"title": set.title, "fields": out, "note": note}))
}

pub fn write_ini_set(set: &IniSet, sid: &str, values: &Map<String, Value>) -> R<()> {
    let spec: std::collections::HashMap<String, &str> = set.fields.iter().map(|(s, k, t, _, _)| (format!("{}|{}", s, k), *t)).collect();
    let f = &set.path;
    // UE saves an ini with non-ANSI text as UTF-16: UTF-8 lines added to it would break the file
    if fs::read(f).map_or(false, |b| utf16(&b)) { return Err(tr!("файл в UTF-16: измени его вручную", "the file is UTF-16: edit it by hand").into()); }
    let mut lines = file_lines(f);
    let mut sec = String::new();
    let mut done = std::collections::HashSet::new();
    let fmt = |key: &str, v: &Value| -> String {
        match spec[key] {
            "bool01" => (if is_one_of(v, &["true", "1"]) { "1" } else { "0" }).into(),
            "boolTF" => (if is_one_of(v, &["true", "True"]) { "True" } else { "False" }).into(),
            _ => py_str(v).trim().to_string(),
        }
    };
    for l in lines.iter_mut() {
        let t = l.trim().to_string();
        if t.starts_with('[') && t.ends_with(']') && t.len() >= 2 {
            sec = t[1..t.len() - 1].to_string();
        } else if t.contains('=') && !t.starts_with(';') {
            let k = t.split_once('=').unwrap().0.trim().to_string();
            let key = format!("{}|{}", sec, k);
            if let (true, true) = (values.contains_key(&key), spec.contains_key(key.as_str())) {
                *l = if sid == "__ue4ss" { format!("{} = {}", k, fmt(&key, &values[&key])) } else { format!("{}={}", k, fmt(&key, &values[&key])) };
                done.insert(key);
            }
        }
    }
    for (key, v) in values {
        if spec.contains_key(key.as_str()) && !done.contains(key) {
            let (s, k) = key.split_once('|').unwrap_or((key, ""));
            let hdr = format!("[{}]", s);
            if !lines.iter().any(|l| l.trim() == hdr) {
                lines.push(String::new());
                lines.push(hdr.clone());
            }
            let j = lines.iter().position(|l| l.trim() == hdr).unwrap() + 1;
            lines.insert(j, format!("{}={}", k, fmt(key, v)));
        }
    }
    let out = lines.join("\n") + "\n";
    let tmp = {
        let mut t = f.as_os_str().to_owned();
        t.push(".tmp");
        PathBuf::from(t)
    };
    if f.is_file() {
        let mut b = f.as_os_str().to_owned();
        b.push(".launcher_bak");
        if !Path::new(&b).exists() { copy2(f, Path::new(&b)).map_err(e2s)?; }
    }
    fs::write(&tmp, out).map_err(e2s)?;
    fs::rename(&tmp, f).map_err(e2s)
}
