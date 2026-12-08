#![windows_subsystem = "windows"]
// Native egui window; the UI calls server::post in-process (no browser, no HTTP).
use misery_launcher::core::Ctx;
use misery_launcher::{diag, gui, i18n, server};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

fn main() {
    if !misery_launcher::core::single_instance() { return; }
    let ctx = Arc::new(Ctx::real());
    i18n::set(ctx.load_cfg().get("lang").and_then(|v| v.as_str()).unwrap_or("auto"));
    {
        let c = ctx.clone();
        thread::spawn(move || diag::watcher(c));
    }
    misery_launcher::update::cleanup();
    if let Some(p) = ctx.paths() {
        let _ = misery_launcher::workshop::sync(&ctx, &p); // pick up new subscriptions before the user starts the game
    }
    if server::auto_check(&ctx) {
        // at launch, then every 30 min while the launcher is open: the sidebar shows "Update to X" (errors stay silent)
        thread::spawn(|| loop { let _ = misery_launcher::update::check(); thread::sleep(Duration::from_secs(1800)); });
    }
    let _ = gui::run(ctx);
}
