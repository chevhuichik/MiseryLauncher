#![windows_subsystem = "windows"]
// Local HTTP server + WebView2 window; falls back to Edge/Chrome --app.
use misery_launcher::core::{lk, shell_open, Ctx};
use misery_launcher::{diag, i18n, server, tr};
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};
use tao::dpi::LogicalSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tao::window::WindowBuilder;
use wry::{WebContext, WebViewBuilder, WebViewBuilderExtWindows};

fn browser() -> Option<PathBuf> {
    let env = |k: &str| std::env::var(k).unwrap_or_default();
    [
        PathBuf::from(env("PROGRAMFILES")).join(r"Google\Chrome\Application\chrome.exe"),
        PathBuf::from(env("PROGRAMFILES(X86)")).join(r"Google\Chrome\Application\chrome.exe"),
        PathBuf::from(env("PROGRAMFILES(X86)")).join(r"Microsoft\Edge\Application\msedge.exe"),
        PathBuf::from(env("PROGRAMFILES")).join(r"Microsoft\Edge\Application\msedge.exe"),
    ]
    .into_iter()
    .find(|p| p.is_file())
}

/// the page pings every 2 s; when the window is closed the process ends (an auto search keeps going headless)
fn headless_loop(ctx: &Ctx) {
    while lk(&ctx.last_ping).elapsed() < Duration::from_secs(20) || lk(&ctx.auto).running {
        thread::sleep(Duration::from_secs(2));
    }
}

fn fallback(ctx: &Ctx, url: &str, data: &std::path::Path) {
    match browser() {
        Some(b) => {
            let _ = Command::new(b)
                .arg(format!("--app={}", url))
                .arg("--window-size=1280,820")
                .arg(format!("--user-data-dir={}", data.join("window").display()))
                .arg("--no-first-run")
                .arg("--no-default-browser-check")
                .spawn();
        }
        None => {
            let _ = shell_open(url);
        }
    }
    headless_loop(ctx);
}

fn main() {
    let ctx = Arc::new(Ctx::real());
    i18n::set(ctx.load_cfg().get("lang").and_then(|v| v.as_str()).unwrap_or("auto"));
    let data = ctx.cfg_path.parent().map(|p| p.to_path_buf()).unwrap_or_default();
    let port = match server::serve(ctx.clone()) {
        Ok(p) => p,
        Err(_) => return,
    };
    let url = format!("http://127.0.0.1:{}/", port);
    {
        let c = ctx.clone();
        thread::spawn(move || diag::watcher(c));
    }
    misery_launcher::update::cleanup();
    if let Some(p) = ctx.paths() {
        let _ = misery_launcher::workshop::sync(&ctx, &p); // pick up new subscriptions before the user starts the game
    }
    if server::auto_check(&ctx) {
        thread::spawn(|| { let _ = misery_launcher::update::check(); }); // errors stay silent at launch
    }
    let event_loop = EventLoopBuilder::<String>::with_user_event().build();
    let proxy = event_loop.create_proxy();
    let window = match WindowBuilder::new().with_window_icon(tao::window::Icon::from_rgba(include_bytes!("../assets/icon_64.rgba").to_vec(), 64, 64).ok()).with_title(tr!("MISERY — моды", "MISERY mods")).with_decorations(false).with_inner_size(LogicalSize::new(1280.0, 820.0)).build(&event_loop) {
        Ok(w) => w,
        Err(_) => return fallback(&ctx, &url, &data),
    };
    let mut web_ctx = WebContext::new(Some(data.join("window")));
    let webview = match WebViewBuilder::new_with_web_context(&mut web_ctx).with_url(&url).with_devtools(false).with_browser_accelerator_keys(false)
        .with_ipc_handler(move |r| { let _ = proxy.send_event(r.body().clone()); })  // custom title bar
        .build(&window) {
        Ok(w) => w,
        Err(_) => {
            drop(window);
            return fallback(&ctx, &url, &data);
        }
    };
    let mut closing = false;
    event_loop.run(move |event, _, flow| {
        let _keep = (&webview, &web_ctx);
        if closing && !lk(&ctx.auto).running {
            *flow = ControlFlow::Exit;
            return;
        }
        *flow = if closing { ControlFlow::WaitUntil(Instant::now() + Duration::from_secs(1)) } else { ControlFlow::Wait };
        let close = match &event {
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => true,
            Event::UserEvent(m) => {
                match m.as_str() {
                    "drag" => { let _ = window.drag_window(); }
                    "min" => window.set_minimized(true),
                    "max" => window.set_maximized(!window.is_maximized()),
                    _ => {}
                }
                m == "close"
            }
            _ => false,
        };
        match close {
            true => {
                if lk(&ctx.auto).running {
                    closing = true; // an auto search keeps going even if the window was closed
                    window.set_visible(false);
                } else {
                    *flow = ControlFlow::Exit;
                }
            }
            _ => {}
        }
    });
}
