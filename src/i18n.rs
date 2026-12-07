// UI language: "ru" or "en". Setting "lang" in settings.json overrides the system language.
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::OnceLock;

/// (ru, en) for const tables
pub type Tr = (&'static str, &'static str);

static LANG: AtomicU8 = AtomicU8::new(0); // 0 auto, 1 ru, 2 en

fn system_ru() -> bool {
    if cfg!(test) {
        return true; // tests assert the Russian text
    }
    static RU: OnceLock<bool> = OnceLock::new();
    // primary language id 0x19 = Russian
    *RU.get_or_init(|| unsafe { windows_sys::Win32::Globalization::GetUserDefaultUILanguage() } & 0x3ff == 0x19)
}

pub fn norm(setting: &str) -> &'static str {
    match setting {
        "ru" => "ru",
        "en" => "en",
        _ => "auto",
    }
}

pub fn set(setting: &str) {
    LANG.store(match norm(setting) { "ru" => 1, "en" => 2, _ => 0 }, Ordering::Relaxed);
}

pub fn setting() -> &'static str {
    ["auto", "ru", "en"][LANG.load(Ordering::Relaxed) as usize % 3]
}

pub fn en() -> bool {
    match LANG.load(Ordering::Relaxed) {
        1 => false,
        2 => true,
        _ => !system_ru(),
    }
}

pub fn code() -> &'static str {
    if en() { "en" } else { "ru" }
}

pub fn pick(t: Tr) -> &'static str {
    if en() { t.1 } else { t.0 }
}

/// tr!("ру", "en") -> &'static str; tr!("ру {}", "en {}", x) -> String
#[macro_export]
macro_rules! tr {
    ($ru:literal, $en:literal) => {
        if $crate::i18n::en() { $en } else { $ru }
    };
    ($ru:literal, $en:literal, $($a:tt)*) => {
        if $crate::i18n::en() { format!($en, $($a)*) } else { format!($ru, $($a)*) }
    };
}
