// Native window (egui). Every action goes through server::post on one worker thread, exactly like the old page did over HTTP.
use crate::core::{lk, Ctx};
use crate::server::{art_file, get_state, install_file, post, WEB};
use crate::util::truthy;
use crate::{i18n, tr};
use eframe::egui::{self, pos2, vec2, Align, Align2, Color32, FontFamily, FontId, Id, Key, Layout, Mesh, Rect, Response, RichText, Sense, Shape, TextureHandle, Ui, ViewportCommand};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

fn t(ru: &'static str, en: &'static str) -> &'static str {
    if i18n::en() { en } else { ru }
}

const INK: Color32 = Color32::from_rgb(0xd8, 0xd4, 0xcb);
const DIM: Color32 = Color32::from_rgb(0x8d, 0x87, 0x7c);
const RED: Color32 = Color32::from_rgb(0xe0, 0x61, 0x4f);
const GREEN: Color32 = Color32::from_rgb(0x8f, 0xc4, 0x5f);
const AMBER: Color32 = Color32::from_rgb(0xd9, 0xa4, 0x41);
const WHITE: Color32 = Color32::from_rgb(0xe6, 0xe1, 0xd6);

fn stencil(size: f32) -> FontId { FontId::new(size, FontFamily::Name("stencil".into())) }
fn old(size: f32) -> FontId { FontId::new(size, FontFamily::Proportional) }
fn st(text: &str, size: f32, c: Color32) -> RichText { RichText::new(text.to_uppercase()).font(stencil(size)).color(c) }
fn tx(text: &str, size: f32, c: Color32) -> RichText { RichText::new(text).font(old(size)).color(c) }

static NONE: Value = Value::Null;
fn s<'a>(v: &'a Value, k: &str) -> &'a str { v.get(k).and_then(|x| x.as_str()).unwrap_or("") }
fn b(v: &Value, k: &str) -> bool { v.get(k).map(truthy).unwrap_or(false) }
fn n(v: &Value, k: &str) -> f64 { v.get(k).and_then(|x| x.as_f64()).unwrap_or(0.0) }
fn arr<'a>(v: &'a Value, k: &str) -> &'a [Value] { v.get(k).and_then(|x| x.as_array()).map(|a| a.as_slice()).unwrap_or(&[]) }
fn g<'a>(v: &'a Value, k: &str) -> &'a Value { v.get(k).unwrap_or(&NONE) }
fn strs(v: &Value, k: &str) -> Vec<String> { arr(v, k).iter().map(|x| x.as_str().map(String::from).unwrap_or_else(|| x.to_string())).collect() }
fn mkey(m: &Value) -> String { format!("{}:{}", s(m, "kind"), s(m, "name")) }
fn pak_name(x: &str) -> String { if x.starts_with("pak:") { x.split_once('|').map_or(x, |p| p.1).to_string() } else { x.to_string() } }

/// local date and time like the page's toLocaleString
pub fn when(secs: f64) -> String {
    if secs <= 0.0 { return "—".into(); }
    use windows_sys::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows_sys::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
    let v = (secs * 1e7) as u64 + 116_444_736_000_000_000;
    let ft = FILETIME { dwLowDateTime: v as u32, dwHighDateTime: (v >> 32) as u32 };
    let (mut u, mut l): (SYSTEMTIME, SYSTEMTIME) = unsafe { (std::mem::zeroed(), std::mem::zeroed()) };
    if unsafe { FileTimeToSystemTime(&ft, &mut u) == 0 || SystemTimeToTzSpecificLocalTime(std::ptr::null(), &u, &mut l) == 0 } { return "—".into(); }
    let sep = if i18n::en() { '/' } else { '.' };
    format!("{:02}{sep}{:02}{sep}{}, {:02}:{:02}:{:02}", l.wDay, l.wMonth, l.wYear, l.wHour, l.wMinute, l.wSecond)
}

// ---------- art: game textures as 9-slice panels ----------
#[derive(Clone, Copy)]
enum Bx { Plate, Row, Banner, Grp, Btn, Mini, Input, Play, Side }

struct Art { t: HashMap<&'static str, TextureHandle> }

const IMGS: &[&str] = &["T_BackgroundContainer", "T_ButtonBorderUI", "T_GameSettings_1", "T_IngameMenu_1", "T_IngameMenu_3", "T_IngameMenu_4", "T_IngameMenu_5",
    "T_ItemTooltip_2", "T_ItemTooltip_4", "T_ItemTooltip_5", "T_ItemTooltip_6", "T_KeybindButton", "bg_tile", "slider_thumb", "slider_track", "sw_off", "sw_on"];

fn asset(ctx: &Ctx, rel: &str) -> Option<Vec<u8>> {
    WEB.get_file(rel).map(|f| f.contents().to_vec()).or_else(|| art_file(ctx, rel))
}

impl Art {
    fn load(eg: &egui::Context, ctx: &Ctx) -> Art {
        let mut t = HashMap::new();
        for &name in IMGS {
            let Some(bytes) = asset(ctx, &format!("img/{}.png", name)) else { continue };
            let Ok(img) = image::load_from_memory_with_format(&bytes, image::ImageFormat::Png) else { continue };
            let img = img.to_rgba8();
            let ci = egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw());
            let opt = if name == "bg_tile" { egui::TextureOptions::LINEAR_REPEAT } else { egui::TextureOptions::LINEAR };
            t.insert(name, eg.load_texture(name, ci, opt));
        }
        Art { t }
    }

    /// (texture, source border px x/y, drawn border px x/y)
    fn spec(k: Bx) -> (&'static str, [f32; 4]) {
        match k {
            Bx::Plate => ("T_IngameMenu_4", [40., 40., 34., 34.]),
            Bx::Row => ("T_GameSettings_1", [14., 14., 12., 12.]),
            Bx::Banner => ("T_ItemTooltip_2", [28., 0., 24., 0.]),
            Bx::Grp => ("T_IngameMenu_3", [44., 0., 34., 0.]),
            Bx::Btn => ("T_IngameMenu_5", [12., 12., 10., 10.]),
            Bx::Mini => ("T_ItemTooltip_4", [10., 10., 8., 8.]),
            Bx::Input => ("T_KeybindButton", [10., 10., 9., 9.]),
            Bx::Play => ("T_ButtonBorderUI", [0.; 4]),
            Bx::Side => ("T_IngameMenu_1", [0.; 4]),
        }
    }

    fn shape(&self, k: Bx, r: Rect, tint: Color32) -> Shape {
        let (name, [sx, sy, dx, dy]) = Art::spec(k);
        let Some(tex) = self.t.get(name) else {
            // plain style when the game art is missing
            let fill = match k { Bx::Play => Color32::from_rgb(0x5a, 0x1a, 0x13), Bx::Side => Color32::from_rgb(0x13, 0x12, 0x10), _ => Color32::from_rgb(0x1b, 0x19, 0x16) };
            return Shape::Vec(vec![Shape::rect_filled(r, 0.0, fill), Shape::rect_stroke(r, 0.0, (1.0, Color32::from_rgb(0x4a, 0x45, 0x3e)))]);
        };
        let sz = tex.size_vec2();
        let (ux, uy) = (sx / sz.x, sy / sz.y);
        let (dx, dy) = (dx.min(r.width() / 2.0), dy.min(r.height() / 2.0));
        let xs = [r.left(), r.left() + dx, r.right() - dx, r.right()];
        let ys = [r.top(), r.top() + dy, r.bottom() - dy, r.bottom()];
        let us = [0.0, ux, 1.0 - ux, 1.0];
        let vs = [0.0, uy, 1.0 - uy, 1.0];
        // the middle row and column are tiled at the texture's own scale, not stretched: stretched grain looked smeared
        let kx = if sx > 0.0 { dx / sx } else { r.height() / sz.y };
        let ky = if sy > 0.0 { dy / sy } else { kx };
        // only the big grainy plates tile cleanly; buttons, banners, inputs and the sidebar have no seamless middle
        let tile = matches!(k, Bx::Row); // the plate showed a seam when tiled
        let (tw, th) = if tile { (((sz.x - 2.0 * sx) * kx).max(8.0), ((sz.y - 2.0 * sy) * ky).max(8.0)) } else { (f32::INFINITY, f32::INFINITY) };
        let cuts = |a: f32, b: f32, t: f32, ua: f32, ub: f32, mid: bool| -> Vec<(f32, f32, f32, f32)> {
            if !mid || b - a <= t { return vec![(a, b, ua, if mid { ua + (ub - ua) * ((b - a) / t).min(1.0) } else { ub })]; }
            let mut v = vec![];
            let mut x = a;
            while x < b - 0.5 { let e = (x + t).min(b); v.push((x, e, ua, ua + (ub - ua) * (e - x) / t)); x = e; }
            v
        };
        let mut m = Mesh::with_texture(tex.id());
        for j in 0..3 {
            for i in 0..3 {
                for (x0, x1, u0, u1) in cuts(xs[i], xs[i + 1], tw, us[i], us[i + 1], i == 1 && tile) {
                    for (y0, y1, v0, v1) in cuts(ys[j], ys[j + 1], th, vs[j], vs[j + 1], j == 1 && tile) {
                        if x1 > x0 && y1 > y0 {
                            m.add_rect_with_uv(Rect::from_min_max(pos2(x0, y0), pos2(x1, y1)), Rect::from_min_max(pos2(u0, v0), pos2(u1, v1)), tint);
                        }
                    }
                }
            }
        }
        Shape::mesh(m)
    }

    fn tiled(&self, r: Rect) -> Shape {
        match self.t.get("bg_tile") {
            Some(tex) => {
                let sz = tex.size_vec2();
                let tile = vec2(650.0, 650.0 * sz.y / sz.x);
                let mut m = Mesh::with_texture(tex.id());
                m.add_rect_with_uv(r, Rect::from_min_max(pos2(0.0, 0.0), pos2(r.width() / tile.x, r.height() / tile.y)), Color32::WHITE);
                Shape::mesh(m)
            }
            None => Shape::rect_filled(r, 0.0, Color32::from_rgb(0x0d, 0x0c, 0x0b)),
        }
    }

    /// a panel whose texture is drawn behind whatever `add` lays out
    fn panel<R>(&self, ui: &mut Ui, k: Bx, margin: egui::Margin, left: Option<Color32>, add: impl FnOnce(&mut Ui) -> R) -> R {
        let idx = ui.painter().add(Shape::Noop);
        let ir = egui::Frame::none().inner_margin(margin).show(ui, |ui| { ui.set_width(ui.available_width()); add(ui) });
        let r = ir.response.rect;
        let mut sh = vec![self.shape(k, r, Color32::WHITE)];
        let _ = left; // no side marker: status is the title colour
        ui.painter().set(idx, Shape::Vec(sh));
        ir.inner
    }

    /// a textured button; w = 0 sizes it to the text
    #[allow(clippy::too_many_arguments)]
    fn button(&self, ui: &mut Ui, text: &str, k: Bx, font: FontId, w: f32, h: f32, left: bool, on: bool, enabled: bool) -> Response {
        let g = ui.painter().layout_no_wrap(text.to_string(), font, INK);
        let w = if w > 0.0 { w } else { g.size().x + 28.0 };
        let (r, resp) = ui.allocate_exact_size(vec2(w, h), if enabled { Sense::click() } else { Sense::hover() });
        let hot = enabled && (resp.hovered() || on);
        let v = if !enabled { 120 } else if hot { 255 } else { 205 };
        ui.painter().add(self.shape(k, r, Color32::from_gray(v)));
        let c = if !enabled { DIM } else if hot { Color32::WHITE } else { INK };
        let pos = if left { pos2(r.left() + 14.0, r.center().y - g.size().y / 2.0) } else { r.center() - g.size() / 2.0 };
        ui.painter().galley(pos, g, c);
        if enabled { resp.on_hover_cursor(egui::CursorIcon::PointingHand) } else { resp }
    }
    fn btn(&self, ui: &mut Ui, text: &str) -> Response { self.button(ui, &text.to_uppercase(), Bx::Btn, stencil(17.0), 0.0, 42.0, false, false, true) }
    fn mini(&self, ui: &mut Ui, text: &str) -> Response { self.button(ui, &text.to_uppercase(), Bx::Mini, old(12.0), 0.0, 30.0, false, false, true) }
    fn chip(&self, ui: &mut Ui, text: &str, on: bool) -> Response { self.button(ui, &text.to_uppercase(), Bx::Mini, old(13.0), 0.0, 40.0, false, on, true) }

    fn switch(&self, ui: &mut Ui, on: bool, size: f32) -> Response {
        let (r, resp) = ui.allocate_exact_size(vec2(size, size), Sense::click());
        let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
        let tint = if resp.hovered() { Color32::WHITE } else { Color32::from_gray(225) };
        match self.t.get(if on { "sw_on" } else { "sw_off" }) {
            Some(tex) => { ui.painter().image(tex.id(), r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), tint); }
            None => {
                let body = Rect::from_center_size(r.center(), vec2(52.0, 28.0));
                ui.painter().rect(body, 0.0, Color32::from_rgb(0x26, 0x23, 0x1f), (1.0, Color32::from_rgb(0x4a, 0x45, 0x3e)));
                let k = Rect::from_min_size(body.min + vec2(if on { 27.0 } else { 3.0 }, 3.0), vec2(20.0, 20.0));
                ui.painter().rect_filled(k, 0.0, if on { Color32::from_rgb(0x7f, 0xb3, 0x5a) } else { Color32::from_rgb(0x7d, 0x77, 0x6c) });
            }
        }
        resp
    }

    fn input(&self, ui: &mut Ui, text: &mut String, hint: &str, w: f32) -> Response {
        // the box is allocated first at full size: TextEdit alone shrinks to its text height and the texture became a strip
        let (rect, _) = ui.allocate_exact_size(vec2(w, 40.0), Sense::hover());
        let idx = ui.painter().add(Shape::Noop);
        let r = ui.put(rect, egui::TextEdit::singleline(text).frame(false).hint_text(tx(hint, 14.0, Color32::from_rgb(0x6a, 0x65, 0x5c))).font(old(16.0)).text_color(INK).margin(vec2(12.0, 10.0)).vertical_align(Align::Center));
        ui.painter().set(idx, self.shape(Bx::Input, rect, if r.has_focus() { Color32::WHITE } else { Color32::from_gray(215) }));
        r
    }

    /// game-textured dropdown; returns the picked value
    fn select(&self, ui: &mut Ui, id: &str, cur: &str, opts: &[(String, String)], w: f32) -> Option<String> {
        let label = opts.iter().find(|o| o.0 == cur).map(|o| o.1.clone()).unwrap_or_else(|| cur.to_string());
        let resp = self.button(ui, &label, Bx::Input, old(15.0), w, 40.0, true, false, true);
        let c = pos2(resp.rect.right() - 16.0, resp.rect.center().y);
        ui.painter().add(Shape::convex_polygon(vec![c + vec2(-5.0, -3.0), c + vec2(5.0, -3.0), c + vec2(0.0, 3.0)], DIM, egui::Stroke::NONE));
        let pid = Id::new(("gsel", id));
        if resp.clicked() { ui.memory_mut(|m| m.toggle_popup(pid)); }
        let mut out = None;
        // the game's plate instead of egui's grey rounded popup: the frame is made invisible and the texture painted under it
        // style swapped in place: ui.scope would take a slot in wrapped rows and push the next controls down
        let saved = ui.style().clone();
        {
            let v = &mut ui.style_mut().visuals;
            v.window_fill = Color32::TRANSPARENT;
            v.window_stroke = egui::Stroke::NONE;
            v.window_rounding = egui::Rounding::ZERO;
            v.popup_shadow = egui::epaint::Shadow::NONE;
        }
        {
            egui::popup_below_widget(ui, pid, &resp, egui::PopupCloseBehavior::CloseOnClick, |ui| {
                ui.set_min_width(resp.rect.width());
                self.panel(ui, Bx::Plate, egui::Margin::symmetric(14.0, 16.0), None, |ui| {
                    egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        for (v, l) in opts {
                            let (r, rs) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::click());
                            if rs.hovered() { ui.painter().add(self.shape(Bx::Row, r, Color32::WHITE)); }
                            let c = if v == cur { Color32::from_rgb(0xa6, 0xd4, 0x7a) } else if rs.hovered() { Color32::WHITE } else { INK };
                            ui.painter().text(pos2(r.left() + 12.0, r.center().y), Align2::LEFT_CENTER, l, old(15.0), c);
                            if rs.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() && v != cur { out = Some(v.clone()); }
                        }
                    });
                });
            });
        }
        ui.set_style(saved);
        out
    }

    /// the game's slider; true when the user let go (time to save)
    fn slider(&self, ui: &mut Ui, val: &mut f64, min: f64, max: f64, step: f64, w: f32) -> bool {
        let (r, resp) = ui.allocate_exact_size(vec2(w, 26.0), Sense::click_and_drag());
        let span = (max - min).max(1e-9);
        if let Some(p) = resp.interact_pointer_pos() {
            let f = ((p.x - r.left() - 17.0) / (r.width() - 34.0)).clamp(0.0, 1.0) as f64;
            let mut v = min + f * span;
            if step > 0.0 { v = min + ((v - min) / step).round() * step; }
            *val = (v.clamp(min, max) * 1e6).round() / 1e6;
        }
        let f = ((*val - min) / span).clamp(0.0, 1.0) as f32;
        let track = Rect::from_center_size(r.center(), vec2(r.width(), 12.0));
        let thumb = Rect::from_center_size(pos2(r.left() + 17.0 + f * (r.width() - 34.0), r.center().y), vec2(34.0, 23.0));
        let p = ui.painter();
        let full = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        match (self.t.get("slider_track"), self.t.get("slider_thumb")) {
            (Some(a), Some(b)) => {
                p.image(a.id(), track, full, Color32::WHITE);
                p.image(b.id(), thumb, full, if resp.hovered() || resp.dragged() { Color32::WHITE } else { Color32::from_gray(220) });
            }
            _ => {
                p.rect_filled(track, 0.0, Color32::from_rgb(0x3a, 0x36, 0x31));
                p.rect_filled(Rect::from_center_size(thumb.center(), vec2(14.0, 23.0)), 0.0, Color32::from_rgb(0xb7, 0xb0, 0xa3));
            }
        }
        resp.drag_stopped() || resp.clicked()
    }

    fn grp(&self, ui: &mut Ui, title: &str, count: usize) {
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::hover());
        ui.painter().add(self.shape(Bx::Grp, r, Color32::WHITE));
        let g = ui.painter().layout_no_wrap(title.to_uppercase(), stencil(14.0), Color32::from_rgb(0xcf, 0xc8, 0xba));
        let w = g.size().x;
        ui.painter().galley(pos2(r.left() + 40.0, r.center().y - g.size().y / 2.0), g, Color32::WHITE);
        ui.painter().text(pos2(r.left() + 48.0 + w, r.center().y), Align2::LEFT_CENTER, count.to_string(), old(13.0), DIM);
    }
}

// ---------- worker ----------
type Then = Box<dyn FnOnce(&mut App, Value) + Send>;
enum Job { Post(String, Value, Option<Then>), Install(Vec<PathBuf>, bool) }
enum Msg { State(Value), Done(String, u16, Value, Option<Then>), Toast(String) }

struct Shared { focused: AtomicBool, closing: AtomicBool, hwnd: AtomicIsize }

/// what the page's liveDiff said: mods added/removed, Workshop updates, a new launcher version
fn live_diff(a: &Value, bb: &Value) -> Vec<(String, String)> {
    let mut out = vec![];
    if a.get("mods").is_none() || bb.get("mods").is_none() { return out; }
    let was: HashSet<String> = arr(a, "mods").iter().map(mkey).collect();
    let now: HashSet<String> = arr(bb, "mods").iter().map(mkey).collect();
    let src = |m: &Value| if s(m, "src") == "workshop" { t("из Мастерской", "from the Workshop") } else { t("вручную", "by hand") };
    let add: Vec<String> = arr(bb, "mods").iter().filter(|m| !was.contains(&mkey(m))).map(|m| format!("{} ({})", s(m, "name"), src(m))).collect();
    let gone: Vec<String> = arr(a, "mods").iter().filter(|m| !now.contains(&mkey(m))).map(|m| s(m, "name").to_string()).collect();
    let mut msg = vec![];
    if !add.is_empty() { msg.push(format!("{}{}", t("Появились: ", "Added: "), add.join(", "))); }
    if !gone.is_empty() { msg.push(format!("{}{}", t("Убраны: ", "Removed: "), gone.join(", "))); }
    if !msg.is_empty() { out.push((t("Моды изменились", "Mods changed").to_string(), msg.join(". "))); }
    let (wu, wa) = (g(bb, "wsUpdated"), g(a, "wsUpdated"));
    if wu.is_object() && wa.is_object() && wu["n"] != wa["n"] && !arr(wu, "mods").is_empty() {
        out.push((t("Обновление мода", "Mod update").to_string(), format!("{}{}", t("Обновлён из Мастерской: ", "Updated from the Workshop: "), strs(wu, "mods").join(", "))));
    }
    let (up, was_up) = (s(g(bb, "update"), "latest"), s(g(a, "update"), "latest"));
    if !up.is_empty() && up != was_up {
        out.push((String::new(), format!("{}{}", t("Доступна версия ", "Version available: "), up)));
    }
    out
}

fn worker(ctx: Arc<Ctx>, eg: egui::Context, jobs: Receiver<Job>, out: Sender<Msg>, sh: Arc<Shared>) {
    let mut prev = Value::Null;
    loop {
        match jobs.recv_timeout(Duration::from_millis(2500)) {
            Ok(Job::Post(url, body, then)) => {
                let (code, v) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| post(&ctx, &url, &body))).unwrap_or_else(|_| (500, json!({"error": "panic"})));
                let _ = out.send(Msg::Done(url, code, v, then));
            }
            Ok(Job::Install(files, keep)) => {
                for f in files {
                    let name = f.file_name().map(|x| x.to_string_lossy().into_owned()).unwrap_or_default();
                    let _ = out.send(Msg::Toast(format!("{}{}…", t("Ставлю ", "Installing "), name)));
                    eg.request_repaint();
                    let (code, v) = match std::fs::read(&f) {
                        Ok(bytes) => std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| install_file(&ctx, &name, &bytes, keep))).unwrap_or_else(|_| (500, json!({"error": "panic"}))),
                        Err(e) => (500, json!({"error": e.to_string()})),
                    };
                    let _ = out.send(Msg::Toast(if code == 200 { format!("{}{}", t("Установлено: ", "Installed: "), strs(&v, "done").join(", ")) } else { format!("{}{}", t("Ошибка: ", "Error: "), s(&v, "error")) }));
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        // the window was closed during an auto search: leave once it is over
        if sh.closing.load(Ordering::SeqCst) && !lk(&ctx.auto).running {
            crate::notify::remove(sh.hwnd.load(Ordering::SeqCst));
            std::process::exit(0);
        }
        ctx.ping();
        let st = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| get_state(&ctx))).unwrap_or_else(|_| json!({"error": "panic"}));
        for (title, text) in live_diff(&prev, &st) {
            let away = !sh.focused.load(Ordering::SeqCst) && b(&st, "notify");
            if !title.is_empty() { let _ = out.send(Msg::Toast(text.clone())); }
            if away {
                let title = if title.is_empty() { t("Обновление лаунчера", "Launcher update").to_string() } else { title };
                crate::notify::show(sh.hwnd.load(Ordering::SeqCst), &title, &text.chars().take(250).collect::<String>());
            }
        }
        if st.get("error").is_none() { prev = st.clone(); }
        let _ = out.send(Msg::State(st));
        eg.request_repaint();
    }
}

// ---------- app ----------
#[derive(PartialEq, Clone, Copy)]
enum Tab { Mods, Settings, Worlds, Builds, Diag }
enum Share { None, Manual, Result(Value), Applied, Copy(String) }
type AskFn = Box<dyn FnOnce(&mut App, bool)>;

pub struct App {
    ctx: Arc<Ctx>,
    eg: egui::Context,
    art: Rc<Art>,
    jobs: Sender<Job>,
    msgs: Receiver<Msg>,
    sh: Arc<Shared>,
    st: Rc<Value>,
    tab: Tab,
    q: String,
    cat: String,
    show: &'static str,
    cq: String,
    cfg_mod: Option<String>,
    cf: Option<Value>,
    edits: HashMap<String, String>,
    toast: Option<(String, Instant)>,
    ask: Option<(String, String, String, AskFn)>,
    ask_c: Option<String>, // label of an extra Cancel button; Esc and a click outside then cancel instead of answering "no"
    seen: Option<Vec<String>>,
    lang: String,
    gp: String,
    gp2: Option<String>,
    prof: String,
    bname: String,
    bbase: String,
    share: Share,
    share_code: String,
    share_in: String,
    sym: String,
    settle: String,
    pack: Option<HashSet<String>>,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, ctx: Arc<Ctx>) -> App {
        fonts(&cc.egui_ctx, &ctx);
        style(&cc.egui_ctx);
        let hwnd = {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            match cc.window_handle().map(|h| h.as_raw()) { Ok(RawWindowHandle::Win32(h)) => h.hwnd.get(), _ => 0 }
        };
        let sh = Arc::new(Shared { focused: AtomicBool::new(true), closing: AtomicBool::new(false), hwnd: AtomicIsize::new(hwnd) });
        let (jt, jr) = channel();
        let (mt, mr) = channel();
        {
            let (c, e, s) = (ctx.clone(), cc.egui_ctx.clone(), sh.clone());
            thread::spawn(move || worker(c, e, jr, mt, s));
        }
        let mut app = App {
            art: Rc::new(Art::load(&cc.egui_ctx, &ctx)), eg: cc.egui_ctx.clone(), ctx, jobs: jt, msgs: mr, sh, st: Rc::new(Value::Null), tab: Tab::Mods,
            q: String::new(), cat: String::new(), show: "all", cq: String::new(), cfg_mod: None, cf: None, edits: HashMap::new(), toast: None, ask: None, ask_c: None,
            seen: None, lang: String::new(), gp: String::new(), gp2: None, prof: String::new(), bname: String::new(), bbase: "copy".into(),
            share: Share::None, share_code: String::new(), share_in: String::new(), sym: "crash".into(), settle: "90".into(), pack: None,
        };
        app.start_tab();
        app
    }

    /// MISERY_TAB=worlds|settings|... opens that tab first (screenshots)
    fn start_tab(&mut self) {
        if let Ok(v) = std::env::var("MISERY_TAB") {
            self.tab = match v.as_str() { "settings" | "launcher" => Tab::Settings, "worlds" => Tab::Worlds, "builds" => Tab::Builds, "diag" => Tab::Diag, _ => Tab::Mods };
            if v == "launcher" { self.cfg_mod = Some("__launcher".into()); }
            if let Some(m) = v.strip_prefix("mod:") { self.tab = Tab::Settings; self.open_cfg(m); }
            if v == "pack" { self.pack = Some(HashSet::new()); }
            if v == "select" { self.eg.memory_mut(|m| m.open_popup(Id::new(("gsel", "bsel")))); }
        }
    }

    fn post(&self, url: &str, body: Value, then: Option<Then>) { let _ = self.jobs.send(Job::Post(url.into(), body, then)); }
    fn act(&self, url: &str, body: Value, ok: &'static str, ok_en: &'static str) {
        self.post(url, body, Some(Box::new(move |app: &mut App, _| app.toast(if i18n::en() { ok_en } else { ok }))));
    }
    fn toast(&mut self, m: impl Into<String>) { self.toast = Some((m.into(), Instant::now())); }
    fn ask(&mut self, text: String, f: impl FnOnce(&mut App) + 'static) {
        self.ask2(text, t("Да", "Yes"), t("Отмена", "Cancel"), move |a, ok| if ok { f(a) });
    }
    fn ask2(&mut self, text: String, yes: &str, no: &str, f: impl FnOnce(&mut App, bool) + 'static) {
        self.ask = Some((text, yes.into(), no.into(), Box::new(f)));
        self.ask_c = None;
    }
    fn running(&self) -> bool { b(&self.st, "running") }
    /// the page's closed(): most changes wait until the game is closed
    fn closed(&mut self) -> bool {
        if self.running() { self.toast(t("Сначала закрой игру", "Close the game first")); false } else { true }
    }
    fn go(&mut self, tab: Tab) { self.tab = tab; }

    fn on_msg(&mut self, m: Msg) {
        match m {
            Msg::Toast(x) => self.toast(x),
            Msg::State(v) => {
                if v.get("error").is_some() && v.get("mods").is_none() { if self.st.is_null() { self.st = Rc::new(json!({"noGame": true})); } return self.toast(format!("{}{}", t("Ошибка: ", "Error: "), s(&v, "error"))); }
                if self.seen.is_none() && v.get("mods").is_some() {
                    match v.get("seen").and_then(|x| x.as_array()) {
                        Some(l) => self.seen = Some(l.iter().filter_map(|x| x.as_str().map(String::from)).collect()),
                        None => self.save_seen(arr(&v, "mods").iter().map(mkey).collect()),
                    }
                }
                let lang = s(&v, "lang").to_string();
                if !self.lang.is_empty() && lang != self.lang {
                    self.cat.clear();
                    if let Some(m) = self.cfg_mod.clone() { if m != "__launcher" { self.load_cfg(m); } }
                }
                self.lang = lang;
                if self.gp2.is_none() && v.get("paths").is_some() { self.gp2 = Some(s(g(&v, "paths"), "game").to_string()); }
                self.st = Rc::new(v);
            }
            Msg::Done(url, code, v, then) => {
                if code != 200 {
                    self.toast(format!("{}{}", t("Ошибка: ", "Error: "), v.get("error").and_then(|e| e.as_str()).map(String::from).unwrap_or_else(|| code.to_string())));
                    if !g(&self.st, "bisect").is_null() && !url.starts_with("/api/bisect") { self.go(Tab::Diag); }
                } else if let Some(f) = then {
                    f(self, v);
                }
            }
        }
    }

    fn save_seen(&mut self, l: Vec<String>) {
        self.post("/api/seen", json!({"list": l}), None);
        self.seen = Some(l);
    }
    fn is_new(&self, m: &Value) -> bool { self.seen.as_ref().map_or(false, |l| !l.contains(&mkey(m))) }

    // ---------- settings plumbing ----------
    fn load_cfg(&mut self, name: String) {
        self.post("/api/config/get", json!({"name": name}), Some(Box::new(|app: &mut App, v| { app.cf = Some(v); app.edits.clear(); })));
    }
    fn open_cfg(&mut self, name: &str) {
        self.cfg_mod = Some(name.to_string());
        self.cq.clear();
        self.cf = None;
        if name != "__launcher" { self.load_cfg(name.to_string()); }
        self.go(Tab::Settings);
    }
    fn set_cfg(&mut self, key: &str, value: Value) {
        let Some(m) = self.cfg_mod.clone() else { return };
        let (k, sv) = (key.to_string(), match &value { Value::String(x) => x.clone(), x => x.to_string() });
        self.post("/api/config/set", json!({"name": m, "values": {key: value}}), Some(Box::new(move |app: &mut App, _| {
            if let Some(f) = app.cf.as_mut().and_then(|c| c.get_mut("fields")).and_then(|f| f.as_array_mut()).and_then(|a| a.iter_mut().find(|f| f["key"] == k.as_str())) {
                f["value"] = json!(sv);
            }
            app.edits.remove(&k);
            app.toast(t("Сохранено", "Saved"));
        })));
    }

    fn install(&mut self, files: Vec<PathBuf>) {
        if files.is_empty() || !self.closed() { return; }
        let arch = files.iter().any(|f| f.extension().map_or(false, |e| e.eq_ignore_ascii_case("zip") || e.eq_ignore_ascii_case("7z")));
        if !arch { let _ = self.jobs.send(Job::Install(files, true)); return; }
        // an archive may bring its own config: ask whose settings win
        self.ask2(t("Если мод уже стоит: оставить твои настройки или взять настройки из архива?", "If the mod is already installed: keep your settings or take the ones from the archive?").into(),
            t("Взять из архива", "From the archive"), t("Оставить мои", "Keep mine"), move |app, fresh| { let _ = app.jobs.send(Job::Install(files, !fresh)); });
        self.ask_c = Some(t("Отмена", "Cancel").into());
    }

    // ---------- mods ----------
    fn mod_state(&self, m: &Value) -> (&'static str, String, Color32, Option<String>) {
        let sv = &self.st;
        let log = g(sv, "log");
        let lg = g(g(log, "mods"), s(m, "name"));
        if !b(m, "on") { return ("off", String::new(), DIM, None); }
        if s(m, "kind") == "pak" { return ("", t("пак", "pak").into(), DIM, None); }
        if !b(m, "script") { return ("", t("без скрипта", "no script").into(), DIM, None); }
        if lg.is_null() {
            // on in mods.txt before the last run began and the run started other mods: this one never started
            let ran = !b(log, "stale") && b(log, "logStart") && g(log, "mods").as_object().map_or(false, |o| o.values().any(|x| b(x, "started")));
            if ran && b(m, "lua") && b(m, "listed") && !b(m, "byEnabledTxt") { return ("warn", t("не загрузился", "did not load").into(), AMBER, None); }
            return ("", t("ещё не запускался", "not run yet").into(), DIM, None);
        }
        if b(lg, "offAtRun") { return ("", t("включён после запуска", "enabled after the last run").into(), DIM, None); }
        let errs = strs(lg, "errors");
        if b(m, "system") && errs.is_empty() { return ("", t("библиотека", "library").into(), DIM, None); }
        if !errs.is_empty() { return ("err", format!("{}{}", errs.len(), t(" ошиб.", " err.")), RED, errs.first().cloned()); }
        if !b(lg, "started") { return ("warn", t("не загрузился", "did not load").into(), AMBER, None); }
        let w = strs(lg, "warnings");
        if !w.is_empty() { return ("warn", t("предупр.", "warning").into(), AMBER, w.first().cloned()); }
        ("ok", t("работает", "works").into(), GREEN, None)
    }

}

fn banner(a: &Art, ui: &mut Ui, color: Color32, title: &str, desc: &str, buttons: impl FnOnce(&mut Ui)) {
        let lc = match color { RED => Color32::from_rgb(0xf0, 0x8a, 0x7a), GREEN => Color32::from_rgb(0xa6, 0xd4, 0x7a), AMBER => Color32::from_rgb(0xe2, 0xb4, 0x5a), _ => INK };
        a.panel(ui, Bx::Banner, egui::Margin { left: 30.0, right: 30.0, top: 10.0, bottom: 10.0 }, Some(color), |ui| {
            ui.allocate_ui_with_layout(vec2(ui.available_width(), 34.0), Layout::right_to_left(Align::Center), |ui| {
                buttons(ui);
                ui.allocate_ui_with_layout(vec2(ui.available_width(), 34.0), Layout::left_to_right(Align::Center), |ui| {
                    ui.vertical(|ui| {
                        ui.add(egui::Label::new(st(title, 17.0, lc)).wrap());
                        if !desc.is_empty() { ui.add(egui::Label::new(tx(desc, 13.0, DIM)).wrap()); }
                    });
                });
            });
        });
        ui.add_space(8.0);
}

impl App {
    fn top_banners(&mut self, ui: &mut Ui) {
        let sv = self.st.clone();
        let a = self.art.clone();
        if b(&sv, "vanilla") {
            banner(&a, ui, AMBER, t("Чистая игра: все моды выключены", "Clean game: all mods are off"), "", |ui| {
                if a.btn(ui, t("Вернуть моды", "Bring mods back")).clicked() && self.closed() { self.act("/api/vanilla", json!({"on": false}), "Моды возвращены", "Mods restored"); }
            });
        }
        let bi = g(&sv, "bisect");
        if !bi.is_null() && self.tab != Tab::Diag {
            let done = s(bi, "done");
            let title = if !done.is_empty() {
                format!("{}{}{}", if b(bi, "none") { "" } else { t("Виновник найден: ", "Culprit found: ") }, done, t(". Нажми «Готово», чтобы вернуть лаунчер в обычный режим", ". Press Done to get the launcher back to normal"))
            } else { t("Идёт поиск сломанного мода: пока он не закончен, моды и сборки менять нельзя", "The broken mod search is running: mods and builds cannot be changed until it ends").into() };
            banner(&a, ui, AMBER, &title, "", |ui| {
                if a.mini(ui, if done.is_empty() { t("Отменить и вернуть моды", "Cancel and restore mods") } else { t("Готово", "Done") }).clicked() {
                    self.act("/api/bisect/stop", json!({}), "Поиск закончен, моды возвращены", "Search ended, mods restored");
                }
                if a.btn(ui, if done.is_empty() { t("Продолжить поиск", "Continue the search") } else { t("К кнопке «Готово»", "Go to Done") }).clicked() { self.go(Tab::Diag); }
            });
        }
        let fresh: Vec<String> = arr(&sv, "mods").iter().filter(|m| self.is_new(m)).map(|m| format!("{} ({})", s(m, "name"), if s(m, "src") == "workshop" { t("из Мастерской", "from the Workshop") } else { t("вручную", "by hand") })).collect();
        if !fresh.is_empty() {
            banner(&a, ui, GREEN, t("Новые моды", "New mods"), &fresh.join(", "), |ui| {
                if a.btn(ui, t("Понятно", "Got it")).clicked() { let l = arr(&sv, "mods").iter().map(mkey).collect(); self.save_seen(l); }
            });
        }
        let up = s(g(&sv, "update"), "latest");
        if !up.is_empty() {
            banner(&a, ui, GREEN, &format!("{} {}", t("Доступна версия", "Version available"), up), &format!("{} {}", t("сейчас", "current"), s(g(&sv, "update"), "current")), |ui| {
                if a.btn(ui, t("Обновить", "Update")).clicked() { self.do_update(); }
            });
        }
        if !b(&sv, "ue4ss") && !b(&sv, "vanilla") {
            banner(&a, ui, RED, t("UE4SS не установлен: моды не загрузятся", "UE4SS is not installed: mods will not load"), "", |ui| {
                if a.btn(ui, t("Установить UE4SS", "Install UE4SS")).clicked() && self.closed() { self.act("/api/ue4ss", json!({}), "UE4SS установлен", "UE4SS installed"); }
            });
        }
        if b(&sv, "fork") && !b(&sv, "vanilla") {
            banner(&a, ui, RED, t("Стоит UE4SS от Diyagi из Мастерской: с ним моды из этого лаунчера не загрузятся", "Diyagi's Workshop UE4SS is installed: mods from this launcher will not load with it"), "", |ui| {
                if a.btn(ui, t("Вернуть обычный UE4SS", "Restore regular UE4SS")).clicked() && self.closed() { self.act("/api/ue4ss/unfork", json!({}), "Вернули обычный UE4SS", "Regular UE4SS restored"); }
            });
        }
    }

    fn health(&mut self, ui: &mut Ui) {
        let sv = self.st.clone();
        let a = self.art.clone();
        let log = g(&sv, "log");
        if b(log, "stale") {
            banner(&a, ui, INK, t("Список модов менялся после последнего запуска", "The mod list changed after the last run"), t("статусы ниже относятся к прошлому набору; запусти игру, чтобы обновить", "statuses below describe the previous set; start the game to refresh"), |_| {});
        }
        let bad: Vec<String> = arr(&sv, "mods").iter().filter(|m| self.mod_state(m).0 == "err").map(|m| s(m, "name").to_string()).collect();
        let bi = g(&sv, "bisect");
        let au = g(&sv, "auto");
        if b(au, "running") {
            return banner(&a, ui, AMBER, &format!("{}: {}", t("Автопроверка", "Auto search"), s(au, "status")), "", |ui| { if a.btn(ui, t("Открыть", "Open")).clicked() { self.go(Tab::Diag); } });
        }
        let since = if b(log, "logStart") { n(log, "logStart") } else { n(log, "logTime") - 120.0 };
        let crash = n(log, "logTime") > 0.0 && arr(&sv, "crashes").iter().any(|c| n(c, "time") >= since);
        if !bi.is_null() && s(bi, "done").is_empty() {
            return banner(&a, ui, AMBER, &tr!("Идёт поиск виновника: шаг {}, подозреваемых {}", "Search in progress: step {}, {} suspects", n(bi, "step"), arr(bi, "suspects").len()), "", |ui| { if a.btn(ui, t("Продолжить", "Continue")).clicked() { self.go(Tab::Diag); } });
        }
        if !bi.is_null() {
            let title = format!("{}{}", if b(bi, "none") { String::new() } else { format!("{}: ", t("Виновник найден", "Culprit found")) }, s(bi, "done"));
            return banner(&a, ui, RED, &title, "", |ui| { if a.btn(ui, t("Подробнее", "Details")).clicked() { self.go(Tab::Diag); } });
        }
        if !bad.is_empty() || crash {
            let mut title = String::new();
            if crash { title.push_str(t("Игра вылетела в последнем запуске", "The game crashed in the last run")); }
            if crash && !bad.is_empty() { title.push_str(" · "); }
            if !bad.is_empty() { title.push_str(&format!("{}{}", bad.len(), t(" мод(а) с ошибками", " mod(s) with errors"))); }
            let desc = if bad.is_empty() { t("В логе ошибок нет: виновника покажет поиск.", "No errors in the log: run a search to find the culprit.").to_string() } else { bad.join(", ") };
            let has_bad = !bad.is_empty();
            return banner(&a, ui, RED, &title, &desc, |ui| {
                if a.btn(ui, t("Найти виновника", "Find the culprit")).clicked() { self.go(Tab::Diag); }
                if has_bad && a.mini(ui, t("Показать", "Show")).clicked() { self.show = "err"; }
            });
        }
        if n(log, "logTime") > 0.0 {
            banner(&a, ui, GREEN, t("Последний запуск без ошибок", "Last run had no errors"), &when(n(log, "logTime")), |ui| {
                if a.mini(ui, t("Что-то не так? Найти виновника", "Something wrong? Find the culprit")).clicked() { self.go(Tab::Diag); }
            });
        }
    }

    fn mods_tab(&mut self, ui: &mut Ui) {
        let sv = self.st.clone();
        let a = self.art.clone();
        self.health(ui);
        let mods = arr(&sv, "mods");
        let mut cats: Vec<String> = vec![];
        for m in mods { let c = s(m, "cat").to_string(); if !cats.contains(&c) { cats.push(c); } }
        let ql = self.q.trim().to_lowercase();
        let vis: Vec<&Value> = mods.iter().filter(|m| (self.cat.is_empty() || s(m, "cat") == self.cat)
            && match self.show { "on" => b(m, "on"), "off" => !b(m, "on"), "err" => matches!(self.mod_state(m).0, "err" | "warn"), _ => true }
            && (ql.is_empty() || format!("{} {}", s(m, "name"), s(m, "desc")).to_lowercase().contains(&ql))).collect();
        ui.horizontal(|ui| {
            let mut opts = vec![(String::new(), t("Все категории", "All categories").to_string())];
            opts.extend(cats.iter().map(|c| (c.clone(), c.clone())));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if a.btn(ui, t("Установить мод", "Install mod")).clicked() { let f = pick_files(); self.install(f); }
                if let Some(v) = a.select(ui, "cat", &self.cat, &opts, 200.0) { self.cat = v; }
                let w = ui.available_width();
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| { a.input(ui, &mut self.q, t("Поиск мода…", "Search mods…"), w); });
            });
        });
        ui.horizontal(|ui| {
            for (k, l) in [("all", t("Все", "All")), ("on", t("Включённые", "Enabled")), ("off", t("Выключенные", "Disabled")), ("err", t("С ошибками", "With errors"))] {
                if a.chip(ui, l, self.show == k).clicked() { self.show = k; }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(tx(&format!("{}{}{}", vis.len(), t(" из ", " of "), mods.len()), 14.0, DIM));
            });
        });
        ui.add_space(6.0);
        if self.pack.is_some() { self.pack_box(ui); }
        let (on, off): (Vec<&Value>, Vec<&Value>) = vis.iter().partition(|m| b(m, "on"));
        if vis.is_empty() { ui.label(tx(t("Ничего не найдено.", "Nothing found."), 15.0, DIM).italics()); }
        for (title, list) in [(t("Включены", "Enabled"), on), (t("Выключены", "Disabled"), off)] {
            if list.is_empty() { continue; }
            a.grp(ui, title, list.len());
            // arrows swap with the nearest neighbour shown in this same list
            let lua: Vec<String> = list.iter().filter(|m| s(m, "kind") != "pak").map(|m| s(m, "name").to_string()).collect();
            for m in list {
                let i = lua.iter().position(|n| n == s(m, "name"));
                let nb = (i.and_then(|i| i.checked_sub(1)).map(|i| lua[i].clone()), i.and_then(|i| lua.get(i + 1).cloned()));
                self.mod_row(ui, m, nb);
            }
        }
        ui.add_space(14.0);
        ui.horizontal_wrapped(|ui| {
            if a.mini(ui, t("Папка модов", "Mods folder")).clicked() { self.post("/api/open", json!({"what": "mods"}), None); }
            if a.mini(ui, t("Папка паков", "Paks folder")).clicked() { self.post("/api/open", json!({"what": "paks"}), None); }
            if a.mini(ui, t("Упаковать в архив", "Pack into a zip")).on_hover_text(t("Собрать моды в zip для друга: он ставит его кнопкой «Установить мод»", "Put mods into a zip for a friend: they install it with Install mod")).clicked() {
                self.pack = Some(mods.iter().filter(|m| b(m, "on") && !b(m, "system")).map(mkey).collect());
            }
            if a.mini(ui, t("Починить", "Repair")).on_hover_text(t("Ставит UE4SS, если его нет, и заново синхронизирует моды из Мастерской", "Installs UE4SS if it is missing and syncs Workshop mods again")).clicked() && self.closed() {
                if !b(&sv, "ue4ss") && !b(&sv, "fork") && !b(&sv, "vanilla") { self.post("/api/ue4ss", json!({}), None); }
                self.act("/api/workshop/sync", json!({}), "Готово: UE4SS на месте, Мастерская синхронизирована", "Done: UE4SS in place, Workshop synced");
            }
            if !b(&sv, "vanilla") {
                {
                    if a.mini(ui, t("Чистая игра", "Clean game")).on_hover_text(t("Выключить всё. Ничего не удаляется: UE4SS и паки модов переименовываются в .off", "Everything off. Nothing is deleted: UE4SS and mod paks are renamed to .off")).clicked() && self.closed() {
                        self.act("/api/vanilla", json!({"on": true}), "Чистая игра, моды не удалены", "Clean game, no mods were deleted");
                    }
                }
            }
        });
    }

    fn mod_row(&mut self, ui: &mut Ui, m: &Value, nb: (Option<String>, Option<String>)) {
        let a = self.art.clone();
        let (cls, tag, tc, err) = self.mod_state(m);
        let left = match cls { "ok" => Some(Color32::from_rgb(0x7f, 0xb3, 0x5a)), "err" => Some(Color32::from_rgb(0xb8, 0x28, 0x1c)), "warn" => Some(Color32::from_rgb(0xc9, 0x95, 0x2f)), _ => None };
        let name = s(m, "name").to_string();
        let on = b(m, "on");
        a.panel(ui, Bx::Row, egui::Margin::symmetric(14.0, 4.0), None, |ui| { let _ = left;
            ui.horizontal(|ui| {
                ui.set_min_height(58.0);
                if a.switch(ui, on, 58.0).on_hover_text(&name).clicked() { self.toggle(m, !on); }
                ui.allocate_ui_with_layout(vec2(ui.available_width(), 58.0), Layout::right_to_left(Align::Center), |ui| {
                    self.mod_buttons(ui, m, &nb);
                    ui.add_space(10.0);
                ui.allocate_ui_with_layout(vec2(ui.available_width(), 58.0), Layout::left_to_right(Align::Center), |ui| {
                ui.vertical(|ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal_wrapped(|ui| {
                        let nc = if cls == "err" { Color32::from_rgb(0xf0, 0x8a, 0x7a) } else { INK };
                        ui.add(egui::Label::new(st(&name, 16.0, if cls == "off" { DIM } else { nc })).truncate());
                        if b(m, "system") { ui.label(tx(&t("система", "system").to_uppercase(), 12.0, AMBER)); }
                        if s(m, "src") == "workshop" {
                            ui.label(tx(&t("Мастерская", "Workshop").to_uppercase(), 12.0, DIM)).on_hover_text(format!("{}{}", t("Установлен из Мастерской Steam, предмет ", "Installed from the Steam Workshop, item "), s(m, "wsid")));
                        }
                        if self.is_new(m) { ui.label(tx(&t("новый", "new").to_uppercase(), 12.0, GREEN)); }
                        if !tag.is_empty() { ui.label(tx(&format!("· {}", tag.to_uppercase()), 12.0, tc)); }
                    });
                    let d = if s(m, "desc").is_empty() { t("Сторонний мод", "Third-party mod") } else { s(m, "desc") };
                    ui.add(egui::Label::new(tx(d, 13.0, DIM)).truncate());
                    if let Some(e) = &err { ui.add(egui::Label::new(RichText::new(e.chars().take(200).collect::<String>()).font(FontId::monospace(12.0)).color(RED)).wrap()); }
                });
                });
                });
            });
        });
        ui.add_space(2.0);
    }

    fn mod_buttons(&mut self, ui: &mut Ui, m: &Value, nb: &(Option<String>, Option<String>)) {
        let a = self.art.clone();
        let name = s(m, "name").to_string();
                    if s(m, "kind") != "pak" {
                        if arrow(&a, ui, false).on_hover_text(t("Ниже в порядке загрузки", "Later in load order")).clicked() { if let Some(o) = &nb.1 { self.post("/api/move", json!({"name": name, "with": o}), None); } }
                        if arrow(&a, ui, true).on_hover_text(t("Выше в порядке загрузки", "Earlier in load order")).clicked() { if let Some(o) = &nb.0 { self.post("/api/move", json!({"name": name, "with": o}), None); } }
                    }
                    if s(m, "kind") != "pak" && a.mini(ui, t("Папка", "Folder")).on_hover_text(t("Открыть папку мода", "Open the mod folder")).clicked() { self.post("/api/open", json!({"what": "moddir", "name": name}), None); }
                    if b(m, "config") && a.mini(ui, t("Настройки", "Settings")).on_hover_text(t("Настройки мода", "Mod settings")).clicked() { self.open_cfg(&name); }
                    if !b(m, "system") && cross(&a, ui).on_hover_text(t("Удалить мод (в корзину)", "Delete the mod (to the trash)")).clicked() { self.del_mod(m); }
    }

    fn toggle(&mut self, m: &Value, on: bool) {
        if self.running() { return self.toast(t("Сначала закрой игру: изменения применяются при запуске", "Close the game first: changes apply on start")); }
        let (name, pak, dir) = (s(m, "name").to_string(), s(m, "kind") == "pak", s(m, "dir").to_string());
        let go = move |app: &mut App| if pak { app.post("/api/pak", json!({"dir": dir, "name": name, "on": on}), None) } else { app.post("/api/toggle", json!({"name": name, "on": on}), None) };
        if !on && b(m, "system") {
            return self.ask(format!("{}{}", s(m, "name"), t(" — системный мод, от него зависят другие. Всё равно выключить?", " is a system mod other mods depend on. Switch it off anyway?")), go);
        }
        go(self);
    }

    fn del_mod(&mut self, m: &Value) {
        if s(m, "src") == "workshop" { return self.toast(t("Это мод из Мастерской: отпишись от него в Steam, лаунчер уберёт его сам", "This is a Workshop mod: unsubscribe in Steam and the launcher removes it")); }
        let (name, kind, dir) = (s(m, "name").to_string(), s(m, "kind").to_string(), s(m, "dir").to_string());
        self.ask(tr!("Удалить {}? Он уйдёт в корзину MiseryBuilds\\_trash, вернуть можно оттуда.", "Delete {}? It goes to MiseryBuilds\\_trash, you can bring it back from there.", name), move |app| {
            if app.closed() { app.post("/api/mod/delete", json!({"name": name, "kind": kind, "dir": dir}), None); }
        });
    }

    fn do_update(&mut self) {
        self.toast(t("Скачиваю обновление…", "Downloading the update…"));
        self.act("/api/update/apply", json!({}), "Перезапуск…", "Restarting…");
    }

    // ---------- settings ----------
    fn settings_tab(&mut self, ui: &mut Ui) {
        if self.cfg_mod.is_none() { self.open_cfg("__game"); }
        let sv = self.st.clone();
        let a = self.art.clone();
        let cur = self.cfg_mod.clone().unwrap_or_default();
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.set_width(200.0);
                let item = |app: &mut App, ui: &mut Ui, k: &str, label: &str, off: bool| {
                    let text = if off { format!("{}  ({})", label, t("выкл", "off")) } else { label.to_string() };
                    if a.button(ui, &text.to_uppercase(), Bx::Mini, old(12.0), 200.0, 34.0, true, cur == k, true).clicked() { app.open_cfg(k); }
                };
                side_lbl(ui, t("Лаунчер", "Launcher"));
                item(self, ui, "__launcher", t("Язык и папки", "Language and folders"), false);
                side_lbl(ui, t("Игра", "Game"));
                item(self, ui, "__game", t("Экран и графика", "Display and graphics"), false);
                item(self, ui, "__engine", t("Эффекты картинки", "Image effects"), false);
                item(self, ui, "__ue4ss", t("UE4SS (загрузчик)", "UE4SS (loader)"), false);
                side_lbl(ui, t("Профили", "Profiles"));
                for p in strs(&sv, "profiles") {
                    ui.horizontal(|ui| {
                        if a.button(ui, &p.to_uppercase(), Bx::Mini, old(12.0), 160.0, 30.0, true, false, true).clicked() { self.load_prof(p.clone()); }
                        if cross(&a, ui).clicked() { self.del_prof(p.clone()); }
                    });
                }
                ui.horizontal(|ui| {
                    let bw = ui.painter().layout_no_wrap(t("Сохранить", "Save").to_uppercase(), old(12.0), INK).size().x + 28.0;
                    a.input(ui, &mut self.prof, t("Имя", "Name"), 200.0 - bw - 8.0);
                    if a.button(ui, &t("Сохранить", "Save").to_uppercase(), Bx::Mini, old(12.0), bw, 40.0, false, false, true).clicked() { self.save_prof(); }
                });
                side_lbl(ui, t("Моды", "Mods"));
                for m in arr(&sv, "mods").iter().filter(|m| b(m, "config")) { item(self, ui, s(m, "name"), s(m, "name"), !b(m, "on")); }
            });
            ui.add_space(14.0);
            ui.vertical(|ui| {
                a.panel(ui, Bx::Plate, egui::Margin::same(26.0), None, |ui| {
                    if cur == "__launcher" { self.launcher_page(ui) } else { self.cfg_page(ui) }
                });
            });
        });
    }

    fn cfg_page(&mut self, ui: &mut Ui) {
        let a = self.art.clone();
        let Some(cf) = self.cf.clone() else { ui.label(tx("…", 15.0, DIM)); return; };
        ui.add(egui::Label::new(st(s(&cf, "title"), 28.0, Color32::WHITE)).wrap());
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            a.input(ui, &mut self.cq, t("Поиск настройки…", "Search settings…"), 240.0);
            if b(&cf, "defaults") && a.mini(ui, t("Сбросить к заводским", "Reset to defaults")).clicked() { self.reset_cfg(s(&cf, "title").to_string()); }
        });
        ui.add_space(4.0);
        let ql = self.cq.trim().to_lowercase();
        let mut cat = String::new();
        let mut any = false;
        for f in arr(&cf, "fields").iter().filter(|f| ql.is_empty() || format!("{} {}", s(f, "label"), s(f, "key")).to_lowercase().contains(&ql)) {
            if s(f, "cat") != cat {
                cat = s(f, "cat").to_string();
                if !cat.is_empty() { ui.add_space(14.0); ui.label(st(cat_name(&cat), 20.0, Color32::from_rgb(0xcf, 0xc8, 0xba))); }
            }
            if any {
                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
                ui.painter().hline(r.x_range(), r.center().y, (1.0, Color32::from_black_alpha(140)));
            }
            any = true;
            self.field(ui, f);
        }
        if !any { ui.label(tx(if ql.is_empty() { t("Настроек нет.", "No settings.") } else { t("Ничего не найдено.", "Nothing found.") }, 15.0, DIM).italics()); }
        ui.add_space(12.0);
        let mut note = if s(&cf, "note").is_empty() { t("Сохраняется сразу. Моды, которые следят за своим файлом, подхватят изменения прямо в игре.", "Saved at once. Mods that watch their config file pick the change up in game.").to_string() } else { s(&cf, "note").to_string() };
        if !s(&cf, "file").is_empty() { note.push_str(&format!("{}{}", t(" Файл: ", " File: "), s(&cf, "file"))); }
        ui.add(egui::Label::new(tx(&note, 15.0, DIM)).wrap());
        if self.cfg_mod.as_deref() == Some("__ue4ss") && a.mini(ui, t("Открыть UE4SS-settings.ini целиком", "Open the whole UE4SS-settings.ini")).clicked() { self.post("/api/open", json!({"what": "ue4ss_ini"}), None); }
    }

    fn field(&mut self, ui: &mut Ui, f: &Value) {
        let a = self.art.clone();
        let key = s(f, "key").to_string();
        let help = s(f, "help").to_string();
        let lab = |ui: &mut Ui, w: f32| {
            let r = cell(ui, w, |ui| ui.add(egui::Label::new(tx(s(f, "label"), 15.0, INK)).wrap()));
            if !help.is_empty() { r.on_hover_text(&help); }
        };
        ui.horizontal(|ui| {
            ui.set_min_height(44.0);
            match s(f, "type") {
                "bool" => {
                    let on = s(f, "value") == "true";
                    if a.switch(ui, on, 48.0).clicked() { self.set_cfg(&key, json!(!on)); }
                    lab(ui, ui.available_width());
                }
                "number" => {
                    let lw = (ui.available_width() * 0.45).max(160.0);
                    lab(ui, lw);
                    let sw = (ui.available_width() - 78.0).clamp(120.0, 360.0);
                    let mut v: f64 = self.edits.get(&key).map(String::as_str).unwrap_or(s(f, "value")).parse().unwrap_or(n(f, "min"));
                    if a.slider(ui, &mut v, n(f, "min"), n(f, "max"), n(f, "step"), sw) {
                        self.set_cfg(&key, json!(crate::util::trim_float(v)));
                    } else if v.to_string() != s(f, "value") && ui.ctx().is_using_pointer() {
                        self.edits.insert(key.clone(), crate::util::trim_float(v));
                    }
                    let shown = self.edits.get(&key).cloned().unwrap_or_else(|| s(f, "value").to_string());
                    ui.label(st(if shown.is_empty() { "—" } else { &shown }, 17.0, Color32::WHITE));
                }
                _ => {
                    let lw = (ui.available_width() * 0.45).max(160.0);
                    lab(ui, lw);
                    let iw = (ui.available_width() - 8.0).clamp(140.0, 360.0);
                    let mut v = self.edits.get(&key).cloned().unwrap_or_else(|| s(f, "value").to_string());
                    let r = a.input(ui, &mut v, "", iw);
                    if r.changed() { self.edits.insert(key.clone(), v.clone()); }
                    if r.lost_focus() && v != s(f, "value") { self.set_cfg(&key, json!(v)); }
                }
            }
        });
    }

    fn reset_cfg(&mut self, title: String) {
        self.ask(tr!("Вернуть все настройки «{}» к заводским?", "Reset all settings of \"{}\" to defaults?", title), |app| {
            let m = app.cfg_mod.clone().unwrap_or_default();
            app.post("/api/config/reset", json!({"name": m}), Some(Box::new(move |app: &mut App, _| { app.open_cfg(&m); app.toast(t("Настройки сброшены", "Settings reset")); })));
        });
    }

    fn launcher_page(&mut self, ui: &mut Ui) {
        let sv = self.st.clone();
        let a = self.art.clone();
        ui.label(st(t("Лаунчер", "Launcher"), 28.0, Color32::WHITE));
        let row = |ui: &mut Ui, label: &str, add: &mut dyn FnMut(&mut Ui)| {
            ui.add_space(6.0);
            let lw = (ui.available_width() * 0.34).clamp(170.0, 260.0);
            ui.horizontal(|ui| {
                ui.set_min_height(40.0);
                cell(ui, lw, |ui| ui.add(egui::Label::new(tx(label, 15.0, INK)).wrap()));
                ui.horizontal_wrapped(|ui| add(ui));
            });
        };
        let langs = [("auto".to_string(), t("Как в системе", "System").to_string()), ("ru".into(), "\u{420}\u{443}\u{441}\u{441}\u{43a}\u{438}\u{439}".into()) /* the language name stays native */, ("en".into(), "English".into())];
        let lset = s(&sv, "langSet").to_string();
        row(ui, t("Язык интерфейса", "Interface language"), &mut |ui| { if let Some(v) = a.select(ui, "lang", &lset, &langs, 200.0) { self.post("/api/lang", json!({"lang": v}), None); } });
        let keys: Vec<(String, String)> = ["F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F11", "F12", "INS", "HOME", "END", "PAGE_UP", "PAGE_DOWN", "M", "O", "P", "U", "Y", "NUM_ZERO"].iter().map(|k| (k.to_string(), k.to_string())).collect();
        let mk = if s(&sv, "menuKey").is_empty() { "F9".to_string() } else { s(&sv, "menuKey").to_string() };
        row(ui, t("Клавиша мод-меню в игре (после перезапуска игры)", "In-game mod menu key (after a game restart)"), &mut |ui| {
            if let Some(v) = a.select(ui, "mkey", &mk, &keys, 200.0) {
                let k = v.clone();
                self.post("/api/menukey", json!({"key": v}), Some(Box::new(move |app: &mut App, _| app.toast(format!("{}{}", t("Клавиша меню: ", "Menu key: "), k)))));
            }
        });
        let game = s(g(&sv, "paths"), "game").to_string();
        row(ui, t("Папка игры", "Game folder"), &mut |ui| {
            let gp = self.gp2.get_or_insert_with(|| game.clone());
            a.input(ui, gp, "", ui.available_width().clamp(160.0, 420.0));
            let path = gp.clone();
            if a.mini(ui, t("Сохранить", "Save")).clicked() { self.act("/api/game", json!({"path": path}), "Сохранено", "Saved"); }
            if !game.is_empty() && a.mini(ui, t("Открыть", "Open")).clicked() { self.post("/api/open", json!({"what": "game"}), None); }
        });
        let auto = b(&sv, "autoCheckUpdates");
        row(ui, &format!("{} {}", t("Версия", "Version"), s(g(&sv, "update"), "current")), &mut |ui| {
            if a.switch(ui, auto, 48.0).clicked() { self.post("/api/update/auto", json!({"on": !auto}), None); }
            ui.label(tx(t("Проверять обновления при запуске", "Check for updates on start"), 15.0, INK));
            if a.mini(ui, t("Проверить обновления", "Check for updates")).clicked() {
                self.post("/api/update/check", json!({}), Some(Box::new(|app: &mut App, v| {
                    let l = s(&v, "latest").to_string();
                    app.toast(if l.is_empty() { t("Установлена последняя версия", "You have the latest version").to_string() } else { format!("{}{}", t("Доступна версия ", "Version available: "), l) });
                })));
            }
        });
        if let Some(mc) = arr(&sv, "mods").iter().find(|m| s(m, "name") == "ModConfig" && s(m, "kind") == "lua").cloned() {
            let on = b(&mc, "on");
            row(ui, t("Старое меню настроек в игре", "Old settings menu in game"), &mut |ui| {
                if a.switch(ui, on, 48.0).clicked() { self.toggle(&mc, !on); }
                ui.label(tx(t("Отдельная страница настроек в меню паузы (Esc)", "A separate settings page in the pause menu (Esc)"), 15.0, INK));
            });
        }
        let nt = b(&sv, "notify");
        row(ui, t("Уведомления Windows", "Windows notifications"), &mut |ui| {
            if a.switch(ui, nt, 48.0).clicked() { self.post("/api/notify", json!({"on": !nt}), None); }
            ui.label(tx(t("Обновления модов и лаунчера, пока окно в фоне", "Mod and launcher updates while in the background"), 15.0, INK));
        });
        row(ui, t("Настройки лаунчера", "Launcher settings"), &mut |ui| {
            ui.label(tx("%APPDATA%\\MiseryLauncher\\settings.json", 12.0, DIM));
            if a.mini(ui, t("Открыть папку", "Open folder")).clicked() { self.post("/api/open", json!({"what": "launcher"}), None); }
        });
        ui.add_space(8.0);
        ui.label(tx(t("Профили, сборки и журнал хранятся в этом же файле.", "Profiles, builds and the journal live in the same file."), 15.0, DIM));
        row(ui, t("О лаунчере", "About"), &mut |ui| {
            ui.label(tx(&format!("{}: dramaforever, loisov, agonia, chevhuichik", t("Авторы", "Authors")), 12.0, DIM));
            if a.mini(ui, t("Сервер Discord", "Discord server")).on_hover_text("discord.gg/XB27nrbFeJ").clicked() { self.post("/api/open", json!({"what": "discord"}), None); }
        });
    }

    fn save_prof(&mut self) {
        let nm = self.prof.trim().to_string();
        if nm.is_empty() { return self.toast(t("Впиши имя профиля", "Enter a profile name")); }
        let go = move |app: &mut App| {
            let n2 = nm.clone();
            app.post("/api/profile/save", json!({"name": nm}), Some(Box::new(move |app: &mut App, _| { app.prof.clear(); app.toast(tr!("Профиль «{}» сохранён", "Profile \"{}\" saved", n2)); })));
        };
        if strs(&self.st, "profiles").contains(&self.prof.trim().to_string()) {
            let q = tr!("Перезаписать профиль «{}»?", "Overwrite profile \"{}\"?", self.prof.trim());
            return self.ask(q, go);
        }
        go(self);
    }
    fn load_prof(&mut self, nm: String) {
        self.ask(tr!("Включить профиль «{}»? Моды и их настройки станут как в нём.", "Load profile \"{}\"? Mods and their settings will match it.", nm), move |app| {
            if !app.closed() { return; }
            let n2 = nm.clone();
            app.post("/api/profile/load", json!({"name": nm}), Some(Box::new(move |app: &mut App, _| {
                if let Some(m) = app.cfg_mod.clone() { app.open_cfg(&m); }
                app.toast(tr!("Профиль «{}» включён", "Profile \"{}\" loaded", n2));
            })));
        });
    }
    fn del_prof(&mut self, nm: String) {
        self.ask(tr!("Удалить профиль «{}»? Моды не трогаются.", "Delete profile \"{}\"? Mods are not touched.", nm), move |app| app.post("/api/profile/delete", json!({"name": nm}), None));
    }

    // ---------- worlds ----------
    fn worlds_tab(&mut self, ui: &mut Ui) {
        let sv = self.st.clone();
        let a = self.art.clone();
        h1(ui, t("Миры", "Worlds"));
        lead(ui, t("Мир можно упаковать в zip для друга. Перед восстановлением и импортом лаунчер сам делает свежую копию. Меняй сохранения только при закрытой игре.", "Pack a world into a zip for a friend. The launcher makes a fresh copy before every restore and import. Change saves only with the game closed."));
        ui.horizontal_wrapped(|ui| {
            if a.btn(ui, t("Импорт мира", "Import a world")).on_hover_text(t("Zip, который сделал «Экспорт» у тебя или у друга", "A zip made by Export, yours or a friend's")).clicked() && self.closed() {
                if let Some(f) = pick("Zip\0*.zip\0\0", false).into_iter().next() { self.import_world(crate::util::path_str(&f), false); }
            }
            if a.btn(ui, t("Копия сейчас", "Back up now")).clicked() { self.act("/api/saves/backup", json!({}), "Сохранения скопированы", "Saves backed up"); }
            let tall = |ui: &mut Ui, l: &str| a.button(ui, &l.to_uppercase(), Bx::Mini, old(13.0), 0.0, 42.0, false, false, true);
            if tall(ui, t("Папка сохранений", "Saves folder")).clicked() { self.post("/api/open", json!({"what": "savegames"}), None); }
            if tall(ui, t("Папка копий", "Backups folder")).clicked() { self.post("/api/open", json!({"what": "saves"}), None); }
        });
        ui.add_space(8.0);
        let ws = arr(&sv, "worlds");
        a.grp(ui, t("Миры", "Worlds"), ws.len());
        if ws.is_empty() { ui.label(tx(t("Сохранений пока нет: начни игру, и мир появится здесь.", "No saves yet: start a game and the world shows up here."), 15.0, DIM).italics()); }
        for w in ws {
            let name = s(w, "name").to_string();
            let listed = b(w, "listed");
            a.panel(ui, Bx::Row, egui::Margin::symmetric(20.0, 6.0), None, |ui| {
                ui.horizontal(|ui| {
                    ui.set_min_height(46.0);
                    ui.vertical(|ui| {
                        ui.set_width((ui.available_width() - 200.0).max(160.0));
                        ui.label(st(&name, 16.0, INK));
                        let mut d = format!("{} · {}", when(n(w, "time")), size_str(n(w, "size")));
                        if b(w, "auto") { d.push_str(t(" · есть автосохранение", " · has an autosave")); }
                        if !listed { d.push_str(t(" · нет в списке игры", " · not in the game's list")); }
                        ui.label(tx(&d, 13.0, DIM));
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if a.mini(ui, t("Экспорт в zip", "Export to zip")).on_hover_text(t("Мир и его автосохранение в один архив, чтобы передать другу", "The world and its autosave in one archive, to give to a friend")).clicked() {
                            if let Some(dest) = save_zip(&name) {
                                let n2 = name.clone();
                                self.post("/api/world/export", json!({"name": n2, "dest": dest}), Some(Box::new(|app: &mut App, v| app.toast(format!("{}{}", t("Готово: ", "Done: "), s(&v, "file"))))));
                            }
                        }
                    });
                });
            });
            ui.add_space(2.0);
        }
        ui.add_space(14.0);
        let bk = arr(&sv, "backups");
        a.grp(ui, t("Копии сохранений", "Save backups"), bk.len());
        ui.label(tx(t("Хранятся 20 последних (копии, сделанные кнопкой вручную, не удаляются сами). Восстановление заменяет папку SaveGames целиком: все миры станут как в копии.", "The 20 newest are kept (backups made with the button are never removed automatically). Restoring replaces the whole SaveGames folder: every world becomes as in the backup."), 13.0, DIM));
        ui.add_space(4.0);
        if bk.is_empty() { ui.label(tx(t("Копий пока нет.", "No backups yet."), 15.0, DIM).italics()); }
        for x in bk {
            let name = s(x, "name").to_string();
            a.panel(ui, Bx::Row, egui::Margin::symmetric(20.0, 4.0), None, |ui| {
                ui.horizontal(|ui| {
                    ui.set_min_height(40.0);
                    cell(ui, (ui.available_width() - 260.0).max(160.0), |ui| {
                        ui.label(st(&name.replacen('_', "  ", 1).replace('-', ":").replacen(':', "-", 2), 15.0, INK));
                        ui.label(tx(&format!("{} {} · {}", n(x, "worlds"), t("мир.", "worlds"), size_str(n(x, "size"))), 13.0, DIM));
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if cross(&a, ui).on_hover_text(t("Удалить копию", "Delete the backup")).clicked() {
                            let n2 = name.clone();
                            self.ask(tr!("Удалить копию {}? Это нельзя отменить.", "Delete backup {}? This cannot be undone.", name), move |app| app.post("/api/saves/delete", json!({"name": n2}), None));
                        }
                        if a.mini(ui, t("Восстановить", "Restore")).clicked() {
                            let n2 = name.clone();
                            self.ask(tr!("Вернуть все сохранения из копии {}? Текущие сначала скопируются, так что это можно откатить.", "Bring back all saves from backup {}? The current ones are copied first, so this can be undone.", name), move |app| {
                                if app.closed() { app.act("/api/saves/restore", json!({"name": n2}), "Сохранения восстановлены", "Saves restored"); }
                            });
                        }
                    });
                });
            });
            ui.add_space(2.0);
        }
    }

    fn import_world(&mut self, file: String, replace: bool) {
        let f2 = file.clone();
        self.post("/api/world/import", json!({"file": file, "replace": replace}), Some(Box::new(move |app: &mut App, v| {
            if let Some(w) = v.get("exists").and_then(|x| x.as_str()) {
                let f3 = f2.clone();
                return app.ask2(tr!("Мир «{}» уже есть. Заменить его миром из архива? Текущие сохранения сначала скопируются.", "World \"{}\" already exists. Replace it with the one from the archive? Your saves are copied first.", w), t("Заменить", "Replace"), t("Отмена", "Cancel"), move |app, ok| if ok { app.import_world(f3, true) });
            }
            app.toast(format!("{}{}", t("Мир добавлен: ", "World added: "), s(&v, "world")));
        })));
    }

    fn pack_box(&mut self, ui: &mut Ui) {
        let a = self.art.clone();
        let sv = self.st.clone();
        let mods: Vec<&Value> = arr(&sv, "mods").iter().filter(|m| !b(m, "system")).collect();
        let (mut close, mut go) = (false, None);
        a.panel(ui, Bx::Plate, egui::Margin::same(30.0), None, |ui| {
            ui.horizontal(|ui| {
                ui.label(st(t("Упаковать моды в архив", "Pack mods into a zip"), 20.0, Color32::from_rgb(0xcf, 0xc8, 0xba)));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| { if cross(&a, ui).clicked() { close = true; } });
            });
            ui.add(egui::Label::new(tx(t("Отметь моды. Получится zip, который друг ставит кнопкой «Установить мод»: Lua-моды с настройками, общие библиотеки Mods/shared и паки.", "Tick the mods. You get a zip your friend installs with Install mod: Lua mods with their settings, the shared libraries in Mods/shared, and paks."), 13.0, DIM)).wrap());
            ui.add_space(6.0);
            let sel = self.pack.get_or_insert_with(HashSet::new);
            ui.horizontal_wrapped(|ui| {
                for m in &mods {
                    let k = mkey(m);
                    let on = sel.contains(&k);
                    let r = a.chip(ui, s(m, "name"), on);
                    if on { ui.painter().rect_stroke(r.rect.shrink(2.0), 0.0, (1.5, Color32::from_rgb(0x8f, 0xc4, 0x5f))); }
                    if r.clicked() { if on { sel.remove(&k); } else { sel.insert(k); } }
                }
            });
            ui.add_space(8.0);
            let n = sel.len();
            ui.horizontal(|ui| {
                if a.mini(ui, t("Все включённые", "All enabled")).clicked() { *sel = mods.iter().filter(|m| b(m, "on")).map(|m| mkey(m)).collect(); }
                if a.mini(ui, t("Снять всё", "Clear")).clicked() { sel.clear(); }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if a.btn(ui, &format!("{} ({})", t("Сохранить zip", "Save zip"), n)).clicked() && n > 0 {
                        go = Some(mods.iter().filter(|m| sel.contains(&mkey(m))).map(|m| json!({"kind": s(m, "kind"), "dir": s(m, "dir"), "name": s(m, "name")})).collect::<Vec<Value>>());
                    }
                });
            });
        });
        ui.add_space(8.0);
        if close { self.pack = None; }
        if let Some(list) = go {
            if let Some(dest) = save_zip("MISERY_mods") {
                self.post("/api/mods/pack", json!({"mods": list, "dest": dest}), Some(Box::new(|app: &mut App, v| { app.pack = None; app.toast(format!("{}{}", t("Архив готов: ", "Zip ready: "), s(&v, "file"))); })));
            }
        }
    }

    // ---------- builds ----------
    fn switch_build(&mut self, nm: String) {
        if !self.closed() { return; }
        let n2 = nm.clone();
        self.post("/api/build/switch", json!({"name": nm}), Some(Box::new(move |app: &mut App, _| app.toast(format!("{}{}", t("Включена сборка ", "Switched to build "), n2)))));
    }

    fn builds_tab(&mut self, ui: &mut Ui) {
        let sv = self.st.clone();
        let a = self.art.clone();
        let bl = g(&sv, "builds");
        h1(ui, t("Сборки", "Builds"));
        lead(ui, t("Отдельные наборы модов для тестов. У каждой сборки свои моды (с настройками) и свои паки, переключение ничего не удаляет и при ошибке всё возвращает. Сохранения общие (Steam Cloud), перед каждым переключением делается их копия в MiseryBuilds\\_saves.", "Separate mod sets for testing. Each build has its own mods (with settings) and paks. Switching deletes nothing and rolls back on any error. Saves are shared (Steam Cloud); a copy goes to MiseryBuilds\\_saves before every switch."));
        a.panel(ui, Bx::Plate, egui::Margin::same(34.0), None, |ui| {
            ui.label(st(t("Обмен с другом", "Share with a friend"), 20.0, Color32::from_rgb(0xcf, 0xc8, 0xba)));
            lead(ui, t("Один код переносит, какие моды и паки включены, и все настройки модов. Другу: «Скопировать мой код», отправь ему, он вставляет у себя. Чего у него нет, лаунчер покажет списком.", "One code carries which mods and paks are on plus every mod's settings. Copy your code, send it, your friend pastes it. The launcher lists whatever is missing on their side."));
            ui.horizontal_wrapped(|ui| {
                if a.btn(ui, t("Скопировать мой код", "Copy my code")).clicked() {
                    self.post("/api/share/export", json!({}), Some(Box::new(|app: &mut App, v| {
                        let code = s(&v, "code").to_string();
                        app.eg.output_mut(|o| o.copied_text = code.clone());
                        app.share = Share::Copy(code);
                        app.toast(t("Код скопирован, отправь его другу", "Code copied, send it to your friend"));
                    })));
                }
                if a.btn(ui, t("Вставить код из буфера", "Paste code from clipboard")).clicked() {
                    let code = crate::notify::clipboard_text();
                    if code.trim().starts_with("MISERY1:") { self.share_check(code); } else { self.share = Share::Manual; }
                }
            });
            ui.add_space(6.0);
            self.share_box(ui);
        });
        ui.add_space(10.0);
        a.panel(ui, Bx::Plate, egui::Margin::same(34.0), None, |ui| {
            ui.horizontal_wrapped(|ui| {
                a.input(ui, &mut self.bname, t("Название новой сборки", "New build name"), 260.0);
                let opts = [("copy".to_string(), t("копия текущей", "copy of the current one").to_string()), ("clean".into(), t("чистая (только системные моды)", "clean (system mods only)").into())];
                if let Some(v) = a.select(ui, "bbase", &self.bbase, &opts, 280.0) { self.bbase = v; }
                if a.btn(ui, t("Создать", "Create")).clicked() {
                    let nm = self.bname.trim().to_string();
                    if !nm.is_empty() && self.closed() {
                        self.post("/api/build/create", json!({"name": nm, "base": self.bbase}), Some(Box::new(|app: &mut App, _| { app.bname.clear(); app.toast(t("Сборка создана", "Build created")); })));
                    }
                }
            });
        });
        ui.add_space(10.0);
        let active = s(bl, "active").to_string();
        for nm in strs(bl, "list") {
            let is = nm == active;
            a.panel(ui, Bx::Row, egui::Margin::symmetric(20.0, 8.0), None, |ui| {
                ui.horizontal(|ui| {
                    ui.set_min_height(48.0);
                    ui.vertical(|ui| {
                        ui.set_width(ui.available_width() - 300.0);
                        ui.label(st(&nm, 16.0, INK));
                        ui.label(tx(if is { t("Включена сейчас: игра запустится с ней", "Active: the game starts with it") } else { t("Отложена, в ней ничего не меняется", "Put aside, nothing in it changes") }, 13.0, DIM));
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if is { ui.label(tx(&t("активна", "active").to_uppercase(), 13.0, GREEN)); return; }
                        if a.mini(ui, t("Удалить", "Delete")).clicked() {
                            let n2 = nm.clone();
                            self.ask(tr!("Удалить сборку {} вместе с её модами? Это нельзя отменить.", "Delete build {} with its mods? This cannot be undone.", nm), move |app| {
                                if app.closed() { app.post("/api/build/delete", json!({"name": n2}), None); }
                            });
                        }
                        if a.btn(ui, t("Включить", "Switch")).clicked() { self.switch_build(nm.clone()); }
                    });
                });
            });
            let take = strs(g(bl, "take"), &nm);
            if !take.is_empty() {
                ui.horizontal(|ui| {
                    ui.add_space(40.0);
                    ui.vertical(|ui| {
                        a.panel(ui, Bx::Plate, egui::Margin::same(26.0), None, |ui| {
                            ui.label(tx(t("Моды, которых нет в текущей сборке:", "Mods the current build lacks:"), 13.0, DIM));
                            for m in take {
                                ui.horizontal(|ui| {
                                    ui.label(tx(&m, 15.0, INK));
                                    if a.mini(ui, t("Взять в текущую", "Take into current")).clicked() {
                                        let m2 = m.clone();
                                        self.post("/api/build/take", json!({"build": nm, "name": m}), Some(Box::new(move |app: &mut App, _| app.toast(format!("{}{}", t("Мод взят и включён: ", "Mod taken and on: "), m2)))));
                                    }
                                });
                            }
                        });
                    });
                });
            }
            ui.add_space(4.0);
        }
    }

    fn share_check(&mut self, code: String) {
        let c2 = code.clone();
        self.post("/api/share/import", json!({"code": code}), Some(Box::new(move |app: &mut App, v| { app.share_code = c2; app.share = Share::Result(v); })));
    }

    fn share_box(&mut self, ui: &mut Ui) {
        let a = self.art.clone();
        match &self.share {
            Share::None => {}
            Share::Applied => { ui.label(tx(t("Применено. Ничего не удалено: лишнее только выключено.", "Applied. Nothing was deleted: extras are only switched off."), 15.0, DIM).italics()); }
            Share::Copy(code) => {
                let mut c = code.clone();
                ui.add(egui::TextEdit::multiline(&mut c).desired_width(f32::INFINITY).desired_rows(3).font(FontId::monospace(12.0)));
            }
            Share::Manual => {
                lead(ui, t("В буфере нет кода. Вставь его сюда:", "No code in the clipboard. Paste it here:"));
                ui.add(egui::TextEdit::multiline(&mut self.share_in).desired_width(f32::INFINITY).desired_rows(3).font(FontId::monospace(12.0)));
                if a.btn(ui, t("Проверить", "Check")).clicked() { let c = self.share_in.clone(); self.share_check(c); }
            }
            Share::Result(v) => {
                let v = v.clone();
                for (title, key, c) in [(t("Не хватает (поставь их, иначе будет не как у друга)", "Missing (install them or the setup will differ)"), "missing", RED),
                    (t("Включатся", "Will be switched on"), "on", INK), (t("Выключатся", "Will be switched off"), "off", AMBER), (t("Поменяются настройки", "Settings will change"), "settings", INK)] {
                    let l = strs(&v, key);
                    if !l.is_empty() { issue(&a, ui, c, |ui| { ui.add(egui::Label::new(tx(&format!("{}: {}", title, l.join(", ")), 15.0, INK)).wrap()); }); }
                }
                let nothing = arr(&v, "on").is_empty() && arr(&v, "off").is_empty() && arr(&v, "settings").is_empty();
                if nothing {
                    ui.label(tx(if arr(&v, "missing").is_empty() { t("Всё уже как в коде.", "Everything already matches the code.") } else { t("Остальное уже совпадает.", "Everything else already matches.") }, 15.0, DIM).italics());
                } else {
                    ui.horizontal(|ui| {
                        if a.btn(ui, t("Применить", "Apply")).clicked() && self.closed() {
                            self.post("/api/share/import", json!({"code": self.share_code, "apply": true}), Some(Box::new(|app: &mut App, _| { app.share = Share::Applied; app.toast(t("Код применён", "Code applied")); })));
                        }
                        if a.mini(ui, t("Отмена", "Cancel")).clicked() { self.share = Share::None; }
                    });
                }
            }
        }
    }

    // ---------- diagnostics ----------
    fn diag_tab(&mut self, ui: &mut Ui) {
        let sv = self.st.clone();
        let a = self.art.clone();
        let log = g(&sv, "log");
        h1(ui, t("Диагностика", "Diagnostics"));
        lead(ui, &format!("{} {} · {}", t("Лог от", "Log from"), when(n(log, "logTime")), s(log, "version")));
        let au = g(&sv, "auto");
        let h2c = Color32::from_rgb(0xcf, 0xc8, 0xba);
        a.panel(ui, Bx::Plate, egui::Margin::same(34.0), None, |ui| {
            ui.label(st(t("Автопоиск виновника", "Auto search"), 20.0, h2c));
            if b(au, "running") {
                ui.label(st(s(au, "status"), 28.0, Color32::WHITE));
                ui.add(egui::Label::new(tx(t("Лаунчер сам запускает игру, ждёт, закрывает её и выключает половину подозреваемых. Не трогай игру, пока идёт проверка. Сохранения не загружаются.", "The launcher starts the game, waits, closes it and switches off half of the suspects. Leave the game alone while this runs. No save is loaded."), 13.0, DIM)).wrap());
                if a.mini(ui, t("Остановить и вернуть моды", "Stop and restore mods")).clicked() { self.post("/api/auto/stop", json!({}), None); }
            } else {
                if !s(au, "status").is_empty() { ui.label(st(s(au, "status"), 28.0, Color32::WHITE)); }
                ui.horizontal(|ui| {
                    cell(ui, 230.0, |ui| ui.label(tx(t("Что происходит:", "What happens:"), 15.0, INK)));
                    let syms = [("crash".to_string(), t("игра вылетает", "the game crashes").to_string()), ("hang".into(), t("игра зависает", "the game hangs").into()), ("errors".into(), t("моды пишут ошибки", "mods log errors").into()), ("any".into(), t("любое из этого", "any of these").into())];
                    if let Some(v) = a.select(ui, "sym", &self.sym, &syms, 220.0) { self.sym = v; }
                });
                ui.horizontal_wrapped(|ui| {
                    cell(ui, 230.0, |ui| ui.label(tx(t("Наблюдать после запуска:", "Watch after start:"), 15.0, INK)));
                    let sets: Vec<(String, String)> = ["45", "90", "180", "300"].iter().map(|x| (x.to_string(), x.to_string())).collect();
                    if let Some(v) = a.select(ui, "settle", &self.settle, &sets, 80.0) { self.settle = v; }
                    ui.label(tx(t("с", "s"), 15.0, INK));
                    if a.btn(ui, t("Найти автоматически", "Find automatically")).clicked() && self.closed() {
                        self.post("/api/auto/start", json!({"symptom": self.sym, "settle": self.settle.parse::<u64>().unwrap_or(90)}), None);
                    }
                });
                ui.add(egui::Label::new(tx(t("Лаунчер сам будет запускать и закрывать игру, пока не найдёт виновника (для 16 модов это 6 запусков). Если проблема видна только глазами, например кнопки меню не нажимаются, используй ручной поиск ниже.", "The launcher will start and close the game until it finds the culprit (6 runs for 16 mods). If the problem can only be seen by eye, like menu buttons that do not click, use the manual search below."), 13.0, DIM)).wrap());
            }
            let hist = arr(au, "history");
            if !hist.is_empty() {
                ui.label(st(t("Запуски этой проверки", "Runs of this search"), 20.0, h2c));
                for (i, r) in hist.iter().enumerate() {
                    let off: Vec<String> = strs(r, "off").iter().map(|x| pak_name(x)).collect();
                    let what = if off.is_empty() { t("все моды включены", "all mods on").to_string() } else { format!("{}{}", t("выключены: ", "off: "), off.join(", ")) };
                    let res = if b(r, "problem") { t("проблема есть", "problem") } else { t("проблемы нет", "no problem") };
                    issue(&a, ui, if b(r, "problem") { RED } else { DIM }, |ui| { ui.add(egui::Label::new(tx(&format!("{}. {} → {}", i + 1, what, res), 15.0, INK)).wrap()); });
                }
            }
        });
        let sus = arr(&sv, "suspects");
        if !sus.is_empty() {
            a.panel(ui, Bx::Plate, egui::Margin::same(34.0), None, |ui| {
                ui.label(st(t("Подозреваемые по истории запусков", "Suspects from run history"), 20.0, h2c));
                ui.add(egui::Label::new(tx(t("Были включены во всех запусках с вылетом или зависанием. Чем чаще мод был и в чистых запусках, тем ниже он в списке.", "On in every run that crashed or hung. The more clean runs a mod was also in, the lower it ranks."), 13.0, DIM)).wrap());
                for x in sus {
                    issue(&a, ui, RED, |ui| { ui.label(tx(&format!("{} — {}", s(x, "name"), tr!("в {} из {} плохих запусков, в чистых: {}", "in {} of {} bad runs, clean runs: {}", n(x, "bad"), n(x, "of"), n(x, "good"))), 15.0, INK)); });
                }
            });
        }
        let cf = arr(&sv, "conflicts");
        if !cf.is_empty() {
            a.panel(ui, Bx::Plate, egui::Margin::same(34.0), None, |ui| {
                ui.label(st(t("Возможные конфликты модов", "Possible mod conflicts"), 20.0, h2c));
                ui.add(egui::Label::new(tx(t("Найдено по файлам, без запуска игры. Две версии одного пака почти наверняка мешают друг другу, лишнюю лучше выключить. Общий хук не всегда ошибка, но если что-то сломалось, начни с этих модов.", "Found from the files, without starting the game. Two versions of one pak almost surely clash: switch the extra one off. A shared hook is not always a bug, but if something broke, start with these mods."), 13.0, DIM)).wrap());
                ui.add_space(6.0);
                for x in cf {
                    let mods = strs(x, "mods").iter().map(|m| pak_name(m)).collect::<Vec<_>>().join(", ");
                    let pak = s(x, "kind") == "pak";
                    issue(&a, ui, if pak { RED } else { AMBER }, |ui| {
                        ui.label(tx(&mods, 15.0, INK));
                        ui.add(egui::Label::new(tx(&if pak { t("две версии одного пака", "two versions of one pak").to_string() } else { format!("{} {}", t("хук на одну функцию:", "hook on the same function:"), s(x, "what")) }, 13.0, DIM)).truncate());
                    });
                }
            });
        }
        a.panel(ui, Bx::Plate, egui::Margin::same(34.0), None, |ui| {
            ui.label(st(t("Журнал действий", "Action journal"), 20.0, h2c));
            let jr = arr(&sv, "journal");
            if jr.is_empty() { ui.label(tx(t("Пока пусто: тут будут установки модов, профили, сборки и другие изменения.", "Nothing yet: mod installs, profiles, builds and other changes show up here."), 15.0, DIM).italics()); }
            scroll(&a, ui, "jr", 320.0, |ui| {
                for e in jr.iter().take(40) {
                    issue(&a, ui, if b(e, "error") { RED } else { DIM }, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(tx(&when(n(e, "t")), 15.0, Color32::WHITE).strong());
                            let mut text = s(e, "text").to_string();
                            if b(e, "error") { text.push_str(&format!(" — {}", s(e, "error"))); }
                            ui.label(tx(&text, 15.0, INK));
                            if !s(e, "undo").is_empty() {
                                if b(e, "undone") { ui.label(tx(t("откачено", "undone"), 11.0, DIM)); } else if a.mini(ui, t("Откатить", "Undo")).clicked() { self.undo_inst(s(e, "undo").to_string()); }
                            }
                        });
                    });
                }
            });
        });
        a.panel(ui, Bx::Plate, egui::Margin::same(34.0), None, |ui| {
            ui.label(st(t("История запусков", "Run history"), 20.0, h2c));
            let runs = arr(&sv, "runs");
            if runs.is_empty() { ui.label(tx(t("Пока пусто. Лаунчер записывает каждый запуск игры сам, когда открыт.", "Nothing yet. The launcher records every game run while it is open."), 15.0, DIM).italics()); }
            for r in runs {
                issue(&a, ui, DIM, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(tx(&when(n(r, "t")), 15.0, Color32::WHITE).strong());
                        let errs = strs(r, "errors");
                        let (o, c) = if b(r, "crash") { (t("вылет", "crash").to_string(), RED) } else if b(r, "hung") { (t("зависла", "hung").to_string(), RED) } else if !errs.is_empty() { (format!("{}: {}", t("ошибки", "errors"), errs.join(", ")), AMBER) } else { (t("чисто", "clean").to_string(), GREEN) };
                        ui.label(tx(&o.to_uppercase(), 13.0, c));
                        ui.label(tx(&format!("{} · {}: {}", s(r, "build"), t("модов", "mods"), arr(r, "mods").len()), 13.0, DIM));
                    });
                });
            }
            if !runs.is_empty() && a.mini(ui, t("Очистить историю", "Clear history")).clicked() {
                self.ask(t("Очистить историю запусков?", "Clear the run history?").into(), |app| app.post("/api/runs/clear", json!({}), None));
            }
        });
        a.panel(ui, Bx::Plate, egui::Margin::same(34.0), None, |ui| {
            ui.label(st(t("Ручной поиск", "Manual search"), 20.0, h2c));
            self.bisect_box(ui);
        });
        a.panel(ui, Bx::Plate, egui::Margin::same(34.0), None, |ui| {
            ui.label(st(t("Что не так в последнем запуске", "Problems in the last run"), 20.0, h2c));
            let iss = arr(log, "issues");
            if iss.is_empty() { ui.label(tx(t("Ошибок в последнем логе нет.", "No errors in the last log."), 15.0, DIM).italics()); }
            for i in iss {
                let c = match s(i, "level") { "error" => RED, "info" => DIM, _ => AMBER };
                issue(&a, ui, c, |ui| { ui.add(egui::Label::new(tx(s(i, "text"), 15.0, INK)).wrap()); });
            }
        });
        a.panel(ui, Bx::Plate, egui::Margin::same(34.0), None, |ui| {
            ui.label(st(t("Вылеты", "Crashes"), 20.0, h2c));
            let cr = arr(&sv, "crashes");
            if cr.is_empty() { ui.label(tx(t("Отчётов о вылетах нет.", "No crash reports."), 15.0, DIM).italics()); }
            for (i, c) in cr.iter().enumerate() { issue(&a, ui, RED, |ui| crash(&a, ui, i, c)); }
            ui.horizontal(|ui| {
                if a.mini(ui, t("Папка вылетов", "Crashes folder")).clicked() { self.post("/api/open", json!({"what": "crashes"}), None); }
                if a.mini(ui, t("Открыть UE4SS.log", "Open UE4SS.log")).clicked() { self.post("/api/open", json!({"what": "log"}), None); }
            });
        });
        a.panel(ui, Bx::Plate, egui::Margin::same(34.0), None, |ui| {
            ui.label(st(t("Конец лога", "End of the log"), 20.0, h2c));
            pre(&a, ui, "logend", &strs(log, "last").join("\n"));
        });
    }

    fn bisect_box(&mut self, ui: &mut Ui) {
        let a = self.art.clone();
        let bi = g(&self.st, "bisect").clone();
        if bi.is_null() {
            ui.add(egui::Label::new(tx(t("Если что-то сломалось (меню не нажимается, вылеты, странное поведение), а лог молчит, лаунчер найдёт виновника сам: выключит половину подозреваемых модов и паков, а ты после каждого запуска скажешь, есть ли проблема. Для 16 модов хватит 5 запусков (последний проверяет найденный мод).", "If something is broken (menu does not click, crashes, odd behaviour) and the log says nothing, the launcher can find the culprit: it switches off half of the suspect mods and paks, and after each run you say whether the problem is still there. 16 mods take 5 runs (the last one confirms the mod found)."), 15.0, INK)).wrap());
            if a.btn(ui, t("Найти сломанный мод", "Find the broken mod")).clicked() && self.closed() { self.post("/api/bisect/start", json!({}), None); }
            return;
        }
        if !s(&bi, "done").is_empty() {
            let none = b(&bi, "none");
            ui.label(st(&format!("{}{}", if none { String::new() } else { format!("{}: ", t("Виновник", "Culprit")) }, s(&bi, "done")), 28.0, Color32::WHITE));
            ui.add(egui::Label::new(tx(if none { t("Твой набор модов восстановлен. Проверка одним подозреваемым не повторила проблему.", "Your mod set is restored. The check with only that one suspect on did not bring the problem back.") } else { t("Твой набор модов восстановлен. Выключи этот мод на вкладке «Моды».", "Your mod set is restored. Switch this mod off on the Mods tab.") }, 15.0, INK)).wrap());
            if a.btn(ui, t("Готово", "Done")).clicked() { self.post("/api/bisect/stop", json!({}), None); }
            return;
        }
        let testing: Vec<String> = strs(&bi, "testing").iter().map(|x| pak_name(x)).collect();
        let head = if !s(&bi, "confirm").is_empty() {
            tr!("Шаг {}: проверка. Включён только {}, остальные подозреваемые выключены", "Step {}: confirmation. Only {} is on, the other suspects are off", n(&bi, "step"), pak_name(s(&bi, "confirm")))
        } else {
            tr!("Шаг {}. Подозреваемых: {}. Сейчас выключены", "Step {}. Suspects: {}. Now off", n(&bi, "step"), arr(&bi, "suspects").len())
        };
        ui.add(egui::Label::new(tx(&format!("{}: {}.", head, testing.join(", ")), 15.0, INK)).wrap());
        ui.label(tx(t("Нажми «Играть», проверь проблему, закрой игру и ответь:", "Press Play, check for the problem, close the game and answer:"), 15.0, INK));
        ui.horizontal(|ui| {
            if a.btn(ui, t("Проблемы нет", "No problem")).clicked() && self.closed() { self.post("/api/bisect/answer", json!({"works": true}), None); }
            if a.btn(ui, t("Проблема осталась", "Still broken")).clicked() && self.closed() { self.post("/api/bisect/answer", json!({"works": false}), None); }
            if a.mini(ui, t("Отменить и вернуть моды", "Cancel and restore mods")).clicked() { self.post("/api/bisect/stop", json!({}), None); }
        });
    }

    fn undo_inst(&mut self, stamp: String) {
        self.ask(t("Откатить эту установку? Вернутся прежние версии, новые файлы уйдут в резервные копии.", "Undo this install? Previous versions come back, the new files go to backups.").into(), move |app| {
            if app.closed() { app.act("/api/install/undo", json!({"stamp": stamp}), "Откачено", "Undone"); }
        });
    }

    // ---------- frame ----------
    fn no_game(&mut self, ui: &mut Ui) {
        let a = self.art.clone();
        h1(ui, t("Игра не найдена", "Game not found"));
        lead(ui, t("Укажи папку игры (steamapps\\common\\MISERY).", "Enter the game folder (steamapps\\common\\MISERY)."));
        ui.horizontal(|ui| {
            a.input(ui, &mut self.gp, "C:\\Program Files (x86)\\Steam\\steamapps\\common\\MISERY", 520.0);
            if a.btn(ui, t("Сохранить", "Save")).clicked() { self.post("/api/game", json!({"path": self.gp}), None); }
        });
    }

    fn sidebar(&mut self, ui: &mut Ui) {
        let sv = self.st.clone();
        let a = self.art.clone();
        ui.painter().add(a.shape(Bx::Side, ui.max_rect(), Color32::WHITE));
        egui::Frame::none().inner_margin(egui::Margin { left: 22.0, right: 22.0, top: 28.0, bottom: 22.0 }).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            ui.label(RichText::new("MISERY").font(stencil(46.0)).color(WHITE));
            ui.label(tx(t("МЕНЕДЖЕР МОДОВ", "MOD MANAGER"), 13.0, DIM));
            ui.add_space(20.0);
            let mods = arr(&sv, "mods");
            let bad = mods.iter().filter(|m| self.mod_state(m).0 == "err").count();
            let w = ui.available_width();
            for (tab, label, cnt) in [(Tab::Mods, t("Моды", "Mods"), if mods.is_empty() { String::new() } else { format!("{}/{}", mods.iter().filter(|m| b(m, "on")).count(), mods.len()) }),
                (Tab::Settings, t("Настройки", "Settings"), String::new()), (Tab::Worlds, t("Миры", "Worlds"), { let w = arr(&sv, "worlds").len(); if w > 0 { w.to_string() } else { String::new() } }), (Tab::Builds, t("Сборки", "Builds"), String::new()), (Tab::Diag, t("Диагностика", "Diagnostics"), if bad > 0 { bad.to_string() } else { String::new() })] {
                let r = a.button(ui, &label.to_uppercase(), Bx::Btn, stencil(17.0), w, 42.0, true, self.tab == tab, true);
                if !cnt.is_empty() { ui.painter().text(pos2(r.rect.right() - 14.0, r.rect.center().y), Align2::RIGHT_CENTER, cnt, old(13.0), DIM); }
                if r.clicked() { self.go(tab); }
            }
            if !arr(g(&sv, "builds"), "list").is_empty() {
                side_lbl(ui, t("Сборка", "Build"));
                let bl = g(&sv, "builds");
                let opts: Vec<(String, String)> = strs(bl, "list").into_iter().map(|x| (x.clone(), x)).collect();
                if let Some(nm) = a.select(ui, "bsel", s(bl, "active"), &opts, w) {
                    self.ask(tr!("Включить сборку «{}»? Текущая будет отложена целиком, сейвы сначала скопируются.", "Switch to build \"{}\"? The current one is put aside as a whole; saves are copied first.", nm), move |app| app.switch_build(nm));
                }
            }
            ui.with_layout(Layout::bottom_up(Align::Center), |ui| {
                ui.add_space(12.0);
                let status = if !s(g(&sv, "log"), "version").is_empty() { format!("UE4SS {}", s(g(&sv, "log"), "version")) } else if sv.get("mods").is_none() { String::new() } else if b(&sv, "ue4ss") { t("UE4SS установлен", "UE4SS installed").into() } else { t("UE4SS не установлен", "UE4SS not installed").into() };
                ui.label(tx(&status, 13.0, DIM));
                let run = self.running();
                let label = if run { t("ИГРА ЗАПУЩЕНА", "GAME RUNNING") } else { t("ИГРАТЬ", "PLAY") };
                let fs = [30.0, 26.0, 22.0, 19.0].into_iter().find(|&f| ui.painter().layout_no_wrap(label.into(), stencil(f), INK).size().x <= w - 36.0).unwrap_or(17.0);
                if a.button(ui, label, Bx::Play, stencil(fs), w, 70.0, false, false, !run).clicked() {
                    self.act("/api/launch", json!({}), "Запускаю через Steam…", "Starting through Steam…");
                }
                let up = s(g(&sv, "update"), "latest");
                if !up.is_empty() && a.button(ui, &format!("{}{}", t("Обновить до ", "Update to "), up).to_uppercase(), Bx::Btn, stencil(17.0), w, 42.0, false, false, true).clicked() { self.do_update(); }
            });
        });
    }

    fn title_bar(&mut self, ui: &mut Ui) {
        let r = ui.max_rect();
        ui.painter().rect_filled(r, 0.0, Color32::from_rgb(0x0a, 0x09, 0x08));
        ui.painter().hline(r.x_range(), r.bottom() - 0.5, (1.0, Color32::from_rgb(0x2a, 0x26, 0x20)));
        let drag = ui.interact(Rect::from_min_max(r.min, pos2(r.right() - 138.0, r.bottom())), Id::new("tbar"), Sense::click_and_drag());
        if drag.drag_started_by(egui::PointerButton::Primary) { ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag); }
        let maxed = ui.ctx().input(|i| i.viewport().maximized.unwrap_or(false));
        if drag.double_clicked() { ui.ctx().send_viewport_cmd(ViewportCommand::Maximized(!maxed)); }
        ui.painter().text(pos2(r.left() + 12.0, r.center().y), Align2::LEFT_CENTER, t("MISERY — МЕНЕДЖЕР МОДОВ", "MISERY MOD MANAGER"), old(13.0), Color32::from_rgb(0x8d, 0x84, 0x6f));
        for (i, what) in ["min", "max", "x"].iter().enumerate() {
            let br = Rect::from_min_size(pos2(r.right() - 46.0 * (3 - i) as f32, r.top()), vec2(46.0, r.height()));
            let resp = ui.interact(br, Id::new(("tb", i)), Sense::click());
            if resp.hovered() { ui.painter().rect_filled(br, 0.0, if *what == "x" { Color32::from_rgb(0x7a, 0x1e, 0x14) } else { Color32::from_rgb(0x2a, 0x26, 0x20) }); }
            let c = if resp.hovered() { Color32::from_rgb(0xe6, 0xd9, 0xb8) } else { Color32::from_rgb(0xa8, 0x9c, 0x80) };
            let m = br.center();
            let p = ui.painter();
            match *what {
                "min" => { p.hline((m.x - 5.0)..=(m.x + 5.0), m.y, (1.0, c)); }
                "max" => { p.rect_stroke(Rect::from_center_size(m, vec2(10.0, 10.0)), 0.0, (1.0, c)); }
                _ => { p.line_segment([m + vec2(-5.0, -5.0), m + vec2(5.0, 5.0)], (1.0, c)); p.line_segment([m + vec2(-5.0, 5.0), m + vec2(5.0, -5.0)], (1.0, c)); }
            }
            if resp.clicked() {
                ui.ctx().send_viewport_cmd(match *what { "min" => ViewportCommand::Minimized(true), "max" => ViewportCommand::Maximized(!maxed), _ => ViewportCommand::Close });
            }
        }
    }

    fn overlays(&mut self, ctx: &egui::Context) {
        let screen = ctx.screen_rect();
        if let Some((m, at)) = &self.toast {
            let ttl = if m.starts_with(t("Ошибка", "Error")) { 9000 } else { 2600 }; // an error stays long enough to read
            if at.elapsed() > Duration::from_millis(ttl) { self.toast = None; } else {
                let m = m.clone();
                let a = self.art.clone();
                egui::Area::new(Id::new("toast")).order(egui::Order::Tooltip).anchor(Align2::RIGHT_BOTTOM, vec2(-24.0, -24.0)).interactable(false).show(ctx, |ui| {
                    ui.set_max_width(520.0);
                    a.panel(ui, Bx::Btn, egui::Margin::symmetric(22.0, 12.0), None, |ui| { ui.add(egui::Label::new(st(&m, 15.0, INK)).wrap()); });
                });
                ctx.request_repaint_after(Duration::from_millis(300));
            }
        }
        if ctx.input(|i| !i.raw.hovered_files.is_empty()) {
            egui::Area::new(Id::new("drop")).order(egui::Order::Foreground).fixed_pos(screen.min).interactable(false).show(ctx, |ui| {
                ui.painter().rect_filled(screen, 0.0, Color32::from_black_alpha(180));
                ui.painter().text(screen.center(), Align2::CENTER_CENTER, t("Отпусти, чтобы установить мод", "Drop to install the mod").to_uppercase(), old(28.0), Color32::from_rgb(0xe6, 0xd9, 0xb8));
            });
        }
        if self.ask.is_some() {
            let a = self.art.clone();
            let mut answer = None;
            let mut cancel = false;
            let has_c = self.ask_c.clone();
            // Enter must not confirm a delete by accident
            let danger = self.ask.as_ref().map_or(false, |a| a.0.starts_with(t("Удалить", "Delete")));
            ctx.input(|i| { if i.key_pressed(Key::Escape) { if has_c.is_some() { cancel = true } else { answer = Some(false) } } if i.key_pressed(Key::Enter) && !danger { answer = Some(true); } });
            egui::Area::new(Id::new("ask")).order(egui::Order::Foreground).fixed_pos(screen.min).show(ctx, |ui| {
                let bg = ui.allocate_rect(screen, Sense::click());
                ui.painter().rect_filled(screen, 0.0, Color32::from_black_alpha(215));
                if bg.clicked() { if has_c.is_some() { cancel = true } else { answer = Some(false) } }
            });
            // the box is its own area anchored to the centre, sized to its content
            let (text, yes, no, _) = self.ask.as_ref().unwrap();
            let w = 460.0_f32.min(screen.width() * 0.9);
            egui::Area::new(Id::new("ask_box")).order(egui::Order::Tooltip).anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0)).show(ctx, |ui| {
                ui.set_width(w);
                a.panel(ui, Bx::Plate, egui::Margin::same(34.0), None, |ui| {
                    ui.set_width(w - 68.0);
                    ui.add(egui::Label::new(tx(text, 17.0, INK)).wrap());
                    ui.add_space(18.0);
                    ui.allocate_ui_with_layout(vec2(w - 68.0, 44.0), Layout::right_to_left(Align::Center), |ui| {
                        if a.btn(ui, yes).clicked() { answer = Some(true); }
                        if a.btn(ui, no).clicked() { answer = Some(false); }
                        if let Some(c) = &has_c { if a.btn(ui, c).clicked() { cancel = true; } }
                    });
                });
            });
            if cancel { self.ask = None; self.ask_c = None; }
            else if let Some(ok) = answer {
                self.ask_c = None;
                let (_, _, _, f) = self.ask.take().unwrap();
                f(self, ok);
            }
        }
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        while let Ok(m) = self.msgs.try_recv() { self.on_msg(m); }
        self.sh.focused.store(ctx.input(|i| i.focused), Ordering::SeqCst);
        if ctx.input(|i| i.viewport().close_requested()) && lk(&self.ctx.auto).running {
            // an auto search keeps going even if the window was closed
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(ViewportCommand::Visible(false));
            self.sh.closing.store(true, Ordering::SeqCst);
        }
        let dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().filter_map(|f| f.path.clone()).collect());
        if !dropped.is_empty() { self.install(dropped); }
        resize_edges(ctx);
        egui::TopBottomPanel::top("tbar").exact_height(30.0).frame(egui::Frame::none()).show(ctx, |ui| self.title_bar(ui));
        if self.st.get("mods").is_some() || self.st.is_null() {
            egui::SidePanel::left("side").exact_width(250.0).resizable(false).frame(egui::Frame::none()).show(ctx, |ui| self.sidebar(ui));
        }
        egui::CentralPanel::default().frame(egui::Frame::none()).show(ctx, |ui| {
            ui.painter().add(self.art.tiled(ui.max_rect()));
            let art = self.art.clone();
            scroll(&art, ui, ("main", self.tab as u8), f32::INFINITY, |ui| {
                egui::Frame::none().inner_margin(egui::Margin { left: 26.0, right: 26.0, top: 22.0, bottom: 22.0 }).show(ui, |ui| {
                    if self.st.is_null() { return; }
                    if b(&self.st, "noGame") { return self.no_game(ui); }
                    self.top_banners(ui);
                    match self.tab {
                        Tab::Mods => self.mods_tab(ui),
                        Tab::Settings => self.settings_tab(ui),
                        Tab::Worlds => self.worlds_tab(ui),
                        Tab::Builds => self.builds_tab(ui),
                        Tab::Diag => self.diag_tab(ui),
                    }
                });
            });
        });
        self.overlays(ctx);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        crate::notify::remove(self.sh.hwnd.load(Ordering::SeqCst)); // no ghost icon in the tray
    }
}

/// the window has no system frame, so its edges are made draggable here
fn resize_edges(ctx: &egui::Context) {
    use egui::viewport::ResizeDirection as D;
    if ctx.input(|i| i.viewport().maximized.unwrap_or(false)) { return; }
    let Some(p) = ctx.input(|i| i.pointer.hover_pos()) else { return };
    let r = ctx.screen_rect();
    let e = 6.0;
    let (l, rt, t, b) = (p.x < r.left() + e, p.x > r.right() - e, p.y < r.top() + e, p.y > r.bottom() - e);
    let dir = match (l, rt, t, b) {
        (true, _, true, _) => D::NorthWest, (_, true, true, _) => D::NorthEast,
        (true, _, _, true) => D::SouthWest, (_, true, _, true) => D::SouthEast,
        (true, ..) => D::West, (_, true, ..) => D::East, (_, _, true, _) => D::North, (_, _, _, true) => D::South,
        _ => return,
    };
    let icon = match dir {
        D::North | D::South => egui::CursorIcon::ResizeVertical, D::East | D::West => egui::CursorIcon::ResizeHorizontal,
        D::NorthWest | D::SouthEast => egui::CursorIcon::ResizeNwSe, _ => egui::CursorIcon::ResizeNeSw,
    };
    ctx.set_cursor_icon(icon);
    if ctx.input(|i| i.pointer.primary_pressed()) { ctx.send_viewport_cmd(ViewportCommand::BeginResize(dir)); }
}

fn cat_name(c: &str) -> &str {
    match c {
        "GameUserSettings" => t("Экран", "Display"),
        "ScalabilityGroups" => t("Качество графики", "Graphics quality"),
        "SystemSettings" => t("Эффекты", "Effects"),
        "Debug" => t("Консоль", "Console"),
        "General" => t("Общее", "General"),
        "Memory" => t("Память", "Memory"),
        "Threads" => t("Потоки", "Threads"),
        "ObjectDumper" => t("Дамп объектов", "Object dumper"),
        "CXXHeaderGenerator" => t("Генератор заголовков", "Header generator"),
        _ => c,
    }
}

/// ▲/▼ drawn by hand: the game font has no arrows
fn arrow(a: &Art, ui: &mut Ui, up: bool) -> Response {
    let r = a.button(ui, "", Bx::Mini, old(12.0), 30.0, 30.0, false, false, true);
    let (c, d) = (r.rect.center(), if up { -1.0 } else { 1.0 });
    ui.painter().add(Shape::convex_polygon(vec![c + vec2(-5.0, -3.0 * d), c + vec2(5.0, -3.0 * d), c + vec2(0.0, 4.0 * d)], if r.hovered() { Color32::WHITE } else { INK }, egui::Stroke::NONE));
    r
}

fn cross(a: &Art, ui: &mut Ui) -> Response {
    let r = a.button(ui, "", Bx::Mini, old(12.0), 30.0, 30.0, false, false, true);
    let (c, col) = (r.rect.center(), if r.hovered() { Color32::WHITE } else { INK });
    ui.painter().line_segment([c + vec2(-4.0, -4.0), c + vec2(4.0, 4.0)], (1.5, col));
    ui.painter().line_segment([c + vec2(-4.0, 4.0), c + vec2(4.0, -4.0)], (1.5, col));
    r
}

/// a scroll area with the game's bar: dark track, rebar thumb (T_ItemTooltip_6), like the page's ::-webkit-scrollbar
fn scroll<R>(a: &Art, ui: &mut Ui, id: impl std::hash::Hash, max_h: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
    let out = egui::ScrollArea::vertical().id_salt(id).max_height(max_h).auto_shrink([false, max_h.is_finite()])
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
        .show(ui, |ui| { ui.set_width(ui.available_width() - 16.0); add(ui) });
    let r = out.inner_rect;
    let (ch, vh) = (out.content_size.y, r.height());
    if ch > vh + 1.0 {
        let track = Rect::from_min_max(pos2(r.right() - 14.0, r.top()), r.right_bottom());
        ui.painter().rect_filled(track, 0.0, Color32::from_rgba_unmultiplied(0x05, 0x04, 0x03, 200));
        ui.painter().vline(track.left(), track.y_range(), (1.0, Color32::from_rgb(0x3a, 0x34, 0x2c)));
        let th = (vh / ch * vh).clamp(60.0_f32.min(vh), vh);
        let maxo = ch - vh;
        let thumb = Rect::from_min_size(pos2(track.left(), track.top() + (out.state.offset.y / maxo).clamp(0.0, 1.0) * (vh - th)), vec2(14.0, th));
        let resp = ui.interact(track, out.id.with("bar"), Sense::click_and_drag());
        if let Some(p) = resp.interact_pointer_pos() {
            let mut st = out.state;
            st.offset.y = ((p.y - track.top() - th / 2.0) / (vh - th).max(1.0)).clamp(0.0, 1.0) * maxo;
            st.store(ui.ctx(), out.id);
            ui.ctx().request_repaint();
        }
        let hot = resp.hovered() || resp.dragged();
        let thumb = thumb.shrink2(vec2(1.0, 2.0));
        match a.t.get("T_ItemTooltip_6") {
            Some(t) => { ui.painter().image(t.id(), thumb, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), if hot { Color32::WHITE } else { Color32::from_gray(235) }); }
            None => { ui.painter().rect_filled(thumb, 0.0, Color32::from_rgb(0x5a, 0x54, 0x4a)); }
        }
        // a dark edge so the bar reads on the dark tile
        ui.painter().rect_stroke(thumb, 0.0, (1.0, Color32::from_black_alpha(if hot { 120 } else { 200 })));
    }
    out.inner
}

/// a fixed-width, left-aligned cell (add_sized would centre its content)
fn cell<R>(ui: &mut Ui, w: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.allocate_ui_with_layout(vec2(w, 30.0), Layout::left_to_right(Align::Center), |ui| { ui.set_width(w); add(ui) }).inner
}

fn size_str(b: f64) -> String { if b >= 1048576.0 { format!("{:.1} MB", b / 1048576.0) } else { format!("{:.0} KB", (b / 1024.0).max(1.0)) } }

fn h1(ui: &mut Ui, text: &str) { ui.label(st(text, 34.0, WHITE)); }
fn lead(ui: &mut Ui, text: &str) {
    // a short measure: the caps-only font is hard to read across a full-width line
    ui.scope(|ui| { ui.set_max_width(ui.available_width().min(760.0)); ui.add(egui::Label::new(tx(text, 13.0, DIM)).wrap()); });
    ui.add_space(12.0);
}
fn side_lbl(ui: &mut Ui, text: &str) { ui.add_space(10.0); ui.label(tx(&text.to_uppercase(), 12.0, DIM)); }

fn issue(a: &Art, ui: &mut Ui, c: Color32, add: impl FnOnce(&mut Ui)) {
    a.panel(ui, Bx::Row, egui::Margin::symmetric(18.0, 8.0), Some(c), add);
    ui.add_space(2.0);
}

fn pre(a: &Art, ui: &mut Ui, id: impl std::hash::Hash, text: &str) {
    egui::Frame::none().fill(Color32::from_rgb(0x0a, 0x09, 0x08)).stroke((1.0, Color32::from_rgb(0x3a, 0x36, 0x31))).inner_margin(10.0).show(ui, |ui| {
        scroll(a, ui, id, 260.0, |ui| {
            ui.add(egui::Label::new(RichText::new(text).font(FontId::monospace(12.0)).color(Color32::from_rgb(0xb9, 0xb2, 0xa6))).wrap());
        });
    });
}

fn crash(a: &Art, ui: &mut Ui, i: usize, c: &Value) {
    ui.horizontal_wrapped(|ui| {
        ui.label(tx(&when(n(c, "time")), 15.0, Color32::WHITE).strong());
        if n(c, "count") > 1.0 { ui.label(tx(&format!("×{}", n(c, "count")), 13.0, RED)); ui.label(tx(&format!("{} {}", t("с", "since"), when(n(c, "first"))), 11.0, DIM)); }
        ui.label(tx(if s(c, "summary").is_empty() { s(c, "name") } else { s(c, "summary") }, 15.0, INK));
    });
    ui.add(egui::Label::new(tx(&format!("{} {}", t("Вероятная причина:", "Likely cause:"), s(c, "cause")), 15.0, INK)).wrap());
    if b(c, "logStale") { ui.add(egui::Label::new(tx(t("Лог UE4SS этого запуска не сохранился: игру запустили снова раньше, чем лаунчер его скопировал. Какие моды ставили хуки, по нему не узнать.", "The UE4SS log of that run was not kept: the game was started again before the launcher copied it, so the hooks of that run are unknown."), 11.0, DIM)).wrap()); }
    if c.get("hooks").map_or(false, |h| !h.is_null()) {
        ui.label(tx(&format!("{} {}", t("Моды с хуками в этом запуске", "Mods with hooks in this run"), t("(по логу и коду модов):", "(from the log and mod code):")), 15.0, INK));
        for (j, h) in arr(c, "hooks").iter().enumerate() {
            ui.label(tx(&format!("{}: {}", s(h, "mod"), strs(h, "names").join(", ")), 15.0, INK));
            if !arr(h, "last").is_empty() { pre(a, ui, ("hk", i, j), &strs(h, "last").join("\n")); }
        }
    }
    if !arr(c, "hooksUnknown").is_empty() { ui.label(tx(&format!("{}: {}", t("Хуки, чей мод не определён", "Hooks with no known mod"), strs(c, "hooksUnknown").join(", ")), 11.0, DIM)); }
    if !s(c, "lastMod").is_empty() { ui.label(tx(&format!("{} {}", t("Последний мод в логе:", "Last mod in the log:"), s(c, "lastMod")), 15.0, INK)); }
    if !arr(c, "luaErrors").is_empty() { pre(a, ui, ("lua", i), &strs(c, "luaErrors").join("\n")); }
    if !arr(c, "stack").is_empty() { egui::CollapsingHeader::new(tx(t("Стек вызовов", "Call stack"), 15.0, INK)).id_salt(("st", i)).show(ui, |ui| pre(a, ui, ("stk", i), &strs(c, "stack").join("\n"))); }
    if !arr(c, "tail").is_empty() { egui::CollapsingHeader::new(tx(t("Конец лога UE4SS перед вылетом", "End of the UE4SS log before the crash"), 15.0, INK)).id_salt(("tl", i)).show(ui, |ui| pre(a, ui, ("tal", i), &strs(c, "tail").join("\n"))); }
}

/// Windows file picker for mod archives (several files at once)
fn pick_files() -> Vec<PathBuf> { pick("Mods (zip, 7z, pak, utoc, ucas)\0*.zip;*.7z;*.pak;*.utoc;*.ucas\0\0", true) }

/// Windows "save as" dialog for a zip; None when cancelled
fn save_zip(name: &str) -> Option<String> {
    use windows_sys::Win32::UI::Controls::Dialogs::{GetSaveFileNameW, OFN_EXPLORER, OFN_OVERWRITEPROMPT, OFN_PATHMUSTEXIST, OPENFILENAMEW};
    let filter: Vec<u16> = "Zip\0*.zip\0\0".encode_utf16().collect();
    let ext: Vec<u16> = "zip\0".encode_utf16().collect();
    let mut buf = vec![0u16; 32768];
    for (i, c) in name.encode_utf16().take(200).enumerate() { buf[i] = c; }
    let mut o: OPENFILENAMEW = unsafe { std::mem::zeroed() };
    o.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
    o.lpstrFilter = filter.as_ptr();
    o.lpstrDefExt = ext.as_ptr();
    o.lpstrFile = buf.as_mut_ptr();
    o.nMaxFile = buf.len() as u32;
    o.Flags = OFN_EXPLORER | OFN_OVERWRITEPROMPT | OFN_PATHMUSTEXIST;
    if unsafe { GetSaveFileNameW(&mut o) } == 0 { return None; }
    Some(String::from_utf16_lossy(&buf[..buf.iter().position(|&c| c == 0).unwrap_or(0)]))
}

fn pick(filter: &str, multi: bool) -> Vec<PathBuf> {
    use windows_sys::Win32::UI::Controls::Dialogs::{GetOpenFileNameW, OFN_ALLOWMULTISELECT, OFN_EXPLORER, OFN_FILEMUSTEXIST, OPENFILENAMEW};
    let filter: Vec<u16> = filter.encode_utf16().collect();
    let mut buf = vec![0u16; 32768];
    let mut o: OPENFILENAMEW = unsafe { std::mem::zeroed() };
    o.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
    o.lpstrFilter = filter.as_ptr();
    o.lpstrFile = buf.as_mut_ptr();
    o.nMaxFile = buf.len() as u32;
    o.Flags = if multi { OFN_ALLOWMULTISELECT } else { 0 } | OFN_EXPLORER | OFN_FILEMUSTEXIST;
    if unsafe { GetOpenFileNameW(&mut o) } == 0 { return vec![]; }
    let parts: Vec<String> = buf.split(|&c| c == 0).take_while(|p| !p.is_empty()).map(String::from_utf16_lossy).collect();
    match parts.as_slice() {
        [] => vec![],
        [one] => vec![PathBuf::from(one)],
        [dir, files @ ..] => files.iter().map(|f| PathBuf::from(dir).join(f)).collect(),
    }
}

fn fonts(eg: &egui::Context, ctx: &Ctx) {
    let mut f = egui::FontDefinitions::default();
    let base = f.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    if let Some(bytes) = asset(ctx, "fonts/Oldtimer-GOPpg.ttf") {
        f.font_data.insert("old".into(), egui::FontData::from_owned(bytes));
        f.families.entry(FontFamily::Proportional).or_default().insert(0, "old".into());
    }
    let mut sten = base;
    if let Some(bytes) = asset(ctx, "fonts/Capture_it.ttf") {
        f.font_data.insert("stencil".into(), egui::FontData::from_owned(bytes));
        sten.insert(0, "stencil".into());
    }
    f.families.insert(FontFamily::Name("stencil".into()), sten);
    eg.set_fonts(f);
}

fn style(eg: &egui::Context) {
    let mut v = egui::Visuals::dark();
    v.override_text_color = None;
    v.panel_fill = Color32::from_rgb(0x0d, 0x0c, 0x0b);
    v.window_fill = Color32::from_rgb(0x1a, 0x17, 0x13);
    // tooltips use the window look: square, dark brown, a thin plate-coloured edge, no soft shadow
    v.window_stroke = egui::Stroke::new(1.0_f32, Color32::from_rgb(0x5a, 0x50, 0x42));
    v.window_rounding = egui::Rounding::ZERO;
    v.menu_rounding = egui::Rounding::ZERO;
    v.popup_shadow = egui::epaint::Shadow { offset: vec2(2.0, 3.0), blur: 0.0, spread: 0.0, color: Color32::from_black_alpha(160) };
    v.extreme_bg_color = Color32::from_rgb(0x0b, 0x0a, 0x09);
    v.selection.bg_fill = Color32::from_rgb(0xb8, 0x28, 0x1c);
    v.widgets.noninteractive.fg_stroke.color = INK;
    v.hyperlink_color = AMBER;
    eg.set_visuals(v);
    eg.style_mut(|s| { s.spacing.item_spacing = vec2(8.0, 6.0); s.spacing.scroll.bar_width = 12.0; });
}

/// the window: frameless, the old page's size, our icon
pub fn run(ctx: Arc<Ctx>) -> eframe::Result<()> {
    let icon = egui::IconData { rgba: include_bytes!("../assets/icon_64.rgba").to_vec(), width: 64, height: 64 };
    let vp = egui::ViewportBuilder::default().with_title(tr!("MISERY — моды", "MISERY mods")).with_decorations(false).with_inner_size([1280.0, 820.0]).with_min_inner_size([960.0, 600.0]).with_icon(icon).with_drag_and_drop(true);
    eframe::run_native("MiseryLauncher", eframe::NativeOptions { viewport: vp, ..Default::default() }, Box::new(move |cc| Ok(Box::new(App::new(cc, ctx)))))
}
