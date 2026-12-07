// English output. Own process: the language is global and the unit tests expect Russian.
use misery_launcher::core::{crash_cause, Ctx, Hooks, Paths};
use misery_launcher::{builds, i18n, server, tr};
use serde_json::json;
use std::sync::Arc;

#[test]
fn english() {
    let d = tempfile::tempdir().unwrap();
    let ctx = Arc::new(Ctx::new(d.path().join("settings.json"), d.path().into(), Hooks::real()));
    assert_eq!(server::post(&ctx, "/api/lang", &json!({"lang": "en"})).0, 200);
    assert_eq!((i18n::code(), i18n::setting()), ("en", "en"));
    assert_eq!(ctx.load_cfg()["lang"], "en");
    assert!(crash_cause("x", "y", "").starts_with("The report does not show"));
    let p = Paths::new(&d.path().join("game"), d.path());
    assert_eq!(builds::build_create(&p, &json!(".."), "clean").unwrap_err(), "Invalid build name");
    assert_eq!(tr!("шаг {}", "step {}", 2), "step 2");
    i18n::set("ru");
    assert_eq!(tr!("шаг {}", "step {}", 2), "шаг 2");
}
