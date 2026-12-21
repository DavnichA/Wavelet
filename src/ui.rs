use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use eframe::egui::{
    self, epaint::Mesh, vec2, Align2, Color32, CornerRadius, FontData, FontDefinitions, FontFamily,
    FontId, Margin, Pos2, Rect, Sense, Shape, Stroke, StrokeKind, TextureHandle, TextureOptions,
    Ui,
};

use crate::audio::{EQ_BANDS, EQ_FREQS};
use crate::i18n::{tracks_count, tr, Lang, K};
use crate::settings::SeekStyle;
use crate::{App, Repeat, View, BARS, PRESETS};

pub const DEFAULT_ACCENT: Color32 = Color32::from_rgb(139, 123, 255);
const BG: Color32 = Color32::from_rgb(14, 16, 20);
const SURFACE: Color32 = Color32::from_rgb(24, 27, 34);
const SURFACE_HI: Color32 = Color32::from_rgb(34, 38, 48);
const TEXT: Color32 = Color32::from_rgb(236, 238, 243);
const DIM: Color32 = Color32::from_rgb(137, 144, 160);

// ───────────────────────────── setup ─────────────────────────────

pub fn setup_style(ctx: &egui::Context) {
    load_fallback_fonts(ctx);

    let mut v = egui::Visuals::dark();
    v.panel_fill = BG;
    v.window_fill = SURFACE;
    v.extreme_bg_color = SURFACE;
    v.override_text_color = Some(TEXT);
    v.widgets.noninteractive.bg_fill = SURFACE;
    v.widgets.inactive.bg_fill = SURFACE_HI;
    v.widgets.inactive.weak_bg_fill = SURFACE_HI;
    v.widgets.hovered.bg_fill = Color32::from_rgb(46, 51, 64);
    v.widgets.hovered.weak_bg_fill = Color32::from_rgb(46, 51, 64);
    v.widgets.active.bg_fill = Color32::from_rgb(56, 62, 78);
    v.widgets.active.weak_bg_fill = Color32::from_rgb(56, 62, 78);
    v.selection.bg_fill = DEFAULT_ACCENT.gamma_multiply(0.5);
    ctx.set_visuals(v);
    ctx.global_style_mut(|s| {
        s.spacing.item_spacing = vec2(8.0, 8.0);
    });
}

fn load_fallback_fonts(ctx: &egui::Context) {
    let candidates = [
        "/System/Library/Fonts/PingFang.ttc",
        "C:\\Windows\\Fonts\\msyh.ttc",
        "/System/Library/Fonts/Hiragino Sans GB.ttc",
        "/System/Library/Fonts/ヒラギノ角ゴシック W3.ttc",
        "/Library/Fonts/Arial Unicode.ttf",
        "C:\\Windows\\Fonts\\msyh.ttc",
        "C:\\Windows\\Fonts\\YuGothR.ttc",
        "C:\\Windows\\Fonts\\malgun.ttf",
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/truetype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/truetype/wqy/wqy-microhei.ttc",
    ];
    for path in candidates {
        if let Ok(bytes) = std::fs::read(path) {
            let mut fonts = FontDefinitions::default();
            fonts
                .font_data
                .insert("fallback".into(), Arc::new(FontData::from_owned(bytes)));
            for fam in [FontFamily::Proportional, FontFamily::Monospace] {
                fonts.families.entry(fam).or_default().push("fallback".into());
            }
            ctx.set_fonts(fonts);
            return;
        }
    }
}

/// Decode the cover art into a texture and derive an accent colour from it.
pub fn load_cover(ctx: &egui::Context, path: &Path) -> (Option<TextureHandle>, Color32) {
    let Some(bytes) = crate::meta::read_cover(path) else {
        return (None, DEFAULT_ACCENT);
    };
    let Ok(img) = image::load_from_memory(&bytes) else {
        return (None, DEFAULT_ACCENT);
    };
    let (w, h) = (img.width(), img.height());
    let s = w.min(h);
    let square = img.crop_imm((w - s) / 2, (h - s) / 2, s, s);
    let big = square.thumbnail(640, 640).to_rgba8();
    let size = [big.width() as usize, big.height() as usize];
    let color_img = egui::ColorImage::from_rgba_unmultiplied(size, big.as_raw());
    let tex = ctx.load_texture("cover", color_img, TextureOptions::LINEAR);

    // Dominant colour: average of saturated pixels in a tiny thumbnail.
    let small = square.thumbnail(24, 24).to_rgb8();
    let (mut r, mut g, mut b, mut wsum) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
    for p in small.pixels() {
        let hsva = egui::ecolor::Hsva::from(Color32::from_rgb(p[0], p[1], p[2]));
        let weight = 0.05 + hsva.s * hsva.v;
        r += p[0] as f32 * weight;
        g += p[1] as f32 * weight;
        b += p[2] as f32 * weight;
        wsum += weight;
    }
    let avg = Color32::from_rgb((r / wsum) as u8, (g / wsum) as u8, (b / wsum) as u8);
    let mut hsva = egui::ecolor::Hsva::from(avg);
    hsva.s = hsva.s.max(0.45);
    hsva.v = hsva.v.clamp(0.8, 1.0);
    (Some(tex), Color32::from(hsva))
}

pub fn handle_keys(app: &mut App, ctx: &egui::Context) {
    use egui::Key;
    let (space, left, right, up, down, n, p, v, f, esc) = ctx.input(|i| {
        (
            i.key_pressed(Key::Space),
            i.key_pressed(Key::ArrowLeft),
            i.key_pressed(Key::ArrowRight),
            i.key_pressed(Key::ArrowUp),
            i.key_pressed(Key::ArrowDown),
            i.key_pressed(Key::N),
            i.key_pressed(Key::P),
            i.key_pressed(Key::V),
            i.key_pressed(Key::F),
            i.key_pressed(Key::Escape),
        )
    });
    let (slower, faster) = ctx.input(|i| (i.key_pressed(Key::OpenBracket), i.key_pressed(Key::CloseBracket)));
    if slower || faster {
        let cur = SPEEDS.iter().position(|s| (s - app.speed).abs() < 0.001).unwrap_or(2);
        let next = if faster { (cur + 1).min(SPEEDS.len() - 1) } else { cur.saturating_sub(1) };
        app.set_speed(SPEEDS[next]);
    }
    if space {
        app.toggle_play(ctx);
    }
    if v {
        app.viz = !app.viz;
        if !app.viz && app.fullscreen {
            app.fullscreen = false;
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(false));
        }
    }
    if f {
        app.fullscreen = !app.fullscreen;
        ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(app.fullscreen));
    }
    if esc {
        if app.fullscreen {
            app.fullscreen = false;
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(false));
        } else if app.viz {
            app.viz = false;
        }
    }
    if n {
        app.next(ctx, false);
    }
    if p {
        app.prev(ctx);
    }
    if let Some(e) = &app.engine {
        let dur = app
            .current
            .and_then(|i| app.tracks.get(i))
            .map_or(Duration::ZERO, |t| t.duration);
        if right {
            e.seek((e.position() + Duration::from_secs(5)).min(dur));
        }
        if left {
            e.seek(e.position().saturating_sub(Duration::from_secs(5)));
        }
    }
    if up || down {
        app.volume = (app.volume + if up { 0.05 } else { -0.05 }).clamp(0.0, 1.0);
        let v = app.volume;
        if let Some(e) = app.engine.as_mut() {
            e.set_volume(v);
        }
    }
}

// ───────────────────────────── icons ─────────────────────────────

#[derive(Clone, Copy, PartialEq)]
enum Icon {
    Play,
    Pause,
    Prev,
    Next,
    Shuffle,
    Repeat,
    RepeatOne,
    Volume,
    Muted,
    Close,
    Viz,
    List,
    Library,
    Eq,
    Gear,
}

fn tri(p: &egui::Painter, pts: [Pos2; 3], c: Color32) {
    p.add(Shape::convex_polygon(pts.to_vec(), c, Stroke::NONE));
}

fn paint_icon(p: &egui::Painter, ic: Icon, c: Pos2, r: f32, col: Color32) {
    let st = Stroke::new((r * 0.16).max(1.5), col);
    let pt = |x: f32, y: f32| Pos2::new(c.x + x * r, c.y + y * r);
    match ic {
        Icon::Play => tri(p, [pt(-0.6, -0.9), pt(-0.6, 0.9), pt(0.95, 0.0)], col),
        Icon::Pause => {
            for x in [-0.55, 0.2] {
                p.rect_filled(
                    Rect::from_min_max(pt(x, -0.85), pt(x + 0.4, 0.85)),
                    CornerRadius::same(2),
                    col,
                );
            }
        }
        Icon::Next => {
            tri(p, [pt(-0.9, -0.8), pt(-0.9, 0.8), pt(0.5, 0.0)], col);
            p.rect_filled(Rect::from_min_max(pt(0.6, -0.8), pt(0.95, 0.8)), 1.0, col);
        }
        Icon::Prev => {
            tri(p, [pt(0.9, -0.8), pt(0.9, 0.8), pt(-0.5, 0.0)], col);
            p.rect_filled(Rect::from_min_max(pt(-0.95, -0.8), pt(-0.6, 0.8)), 1.0, col);
        }
        Icon::Shuffle => {
            p.add(Shape::line(
                vec![pt(-1.0, -0.55), pt(-0.2, -0.55), pt(0.4, 0.55), pt(0.65, 0.55)],
                st,
            ));
            p.add(Shape::line(
                vec![pt(-1.0, 0.55), pt(-0.2, 0.55), pt(0.4, -0.55), pt(0.65, -0.55)],
                st,
            ));
            tri(p, [pt(0.6, -0.95), pt(1.0, -0.55), pt(0.6, -0.15)], col);
            tri(p, [pt(0.6, 0.15), pt(1.0, 0.55), pt(0.6, 0.95)], col);
        }
        Icon::Repeat | Icon::RepeatOne => {
            p.rect_stroke(
                Rect::from_min_max(pt(-1.0, -0.55), pt(0.85, 0.55)),
                CornerRadius::same((r * 0.45) as u8),
                st,
                StrokeKind::Middle,
            );
            tri(p, [pt(0.55, -0.95), pt(1.0, -0.55), pt(0.55, -0.15)], col);
            if ic == Icon::RepeatOne {
                p.text(c, Align2::CENTER_CENTER, "1", FontId::proportional(r * 0.9), col);
            }
        }
        Icon::Volume | Icon::Muted => {
            p.add(Shape::convex_polygon(
                vec![
                    pt(-1.0, -0.35),
                    pt(-0.5, -0.35),
                    pt(0.05, -0.85),
                    pt(0.05, 0.85),
                    pt(-0.5, 0.35),
                    pt(-1.0, 0.35),
                ],
                col,
                Stroke::NONE,
            ));
            if ic == Icon::Volume {
                for rad in [0.55f32, 0.95] {
                    let pts: Vec<Pos2> = (-4..=4)
                        .map(|k| {
                            let a = k as f32 * 0.1 * std::f32::consts::PI;
                            pt(0.1 + rad * a.cos() * 0.8, rad * a.sin())
                        })
                        .collect();
                    p.add(Shape::line(pts, st));
                }
            } else {
                p.line_segment([pt(0.35, -0.45), pt(1.0, 0.45)], st);
                p.line_segment([pt(0.35, 0.45), pt(1.0, -0.45)], st);
            }
        }
        Icon::Viz => {
            let hs = [0.5f32, 1.0, 0.7, 0.9];
            for (k, hh) in hs.iter().enumerate() {
                let x = -0.95 + k as f32 * 0.5;
                p.rect_filled(Rect::from_min_max(pt(x, 0.95 - hh * 1.9), pt(x + 0.32, 0.95)), 1.0, col);
            }
        }
        Icon::List => {
            for k in [-0.7f32, 0.0, 0.7] {
                p.circle_filled(pt(-0.85, k), r * 0.15, col);
                p.line_segment([pt(-0.3, k), pt(0.95, k)], st);
            }
        }
        Icon::Library => {
            // a stack of playlist cards
            for (k, w) in [(-0.8f32, 0.6f32), (-0.3, 0.8), (0.3, 1.0)] {
                let r_ = Rect::from_min_max(pt(-w, k - 0.08), pt(w, k + 0.5));
                p.rect_stroke(r_, 2.0, st, StrokeKind::Inside);
            }
        }
        Icon::Eq => {
            for (x, knob) in [(-0.7f32, 0.35f32), (0.0, -0.45), (0.7, 0.55)] {
                p.line_segment([pt(x, -0.9), pt(x, 0.9)], st);
                p.circle_filled(pt(x, knob), r * 0.3, col);
            }
        }
        Icon::Gear => {
            p.circle_stroke(c, r * 0.5, st);
            for k in 0..8 {
                let a = k as f32 * std::f32::consts::TAU / 8.0;
                let d = vec2(a.cos(), a.sin());
                p.line_segment([c + d * r * 0.72, c + d * r * 1.0], Stroke::new(st.width * 1.7, col));
            }
        }
        Icon::Close => {
            p.line_segment([pt(-0.6, -0.6), pt(0.6, 0.6)], st);
            p.line_segment([pt(-0.6, 0.6), pt(0.6, -0.6)], st);
        }
    }
}

fn icon_button(ui: &mut Ui, id: &str, center: Pos2, size: f32, ic: Icon, col: Color32) -> egui::Response {
    let rect = Rect::from_center_size(center, vec2(size, size));
    let resp = ui.interact(rect, ui.scope_id().with(id), Sense::click());
    let col = if resp.hovered() { lighten(col) } else { col };
    if resp.hovered() {
        ui.painter()
            .circle_filled(center, size * 0.5, Color32::from_white_alpha(10));
    }
    paint_icon(ui.painter(), ic, center, size * 0.27, col);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Header icon: highlighted while its panel is open.
fn toggle_icon(ui: &mut Ui, id: &str, center: Pos2, size: f32, ic: Icon, active: bool, accent: Color32, tip: &str) -> egui::Response {
    let rect = Rect::from_center_size(center, vec2(size, size));
    let resp = ui.interact(rect, ui.scope_id().with(id), Sense::click());
    if active {
        ui.painter().circle_filled(center, size * 0.5, accent.gamma_multiply(0.24));
    } else if resp.hovered() {
        ui.painter().circle_filled(center, size * 0.5, Color32::from_white_alpha(12));
    }
    let col = if active { accent } else if resp.hovered() { TEXT } else { Color32::from_rgb(168, 175, 190) };
    paint_icon(ui.painter(), ic, center, size * 0.27, col);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tip)
}

fn lighten(c: Color32) -> Color32 {
    let f = |v: u8| v.saturating_add(((255 - v as u16) * 35 / 100) as u8);
    Color32::from_rgb(f(c.r()), f(c.g()), f(c.b()))
}

// ───────────────────────────── widgets ─────────────────────────────

fn fmt_time(d: Duration) -> String {
    let s = d.as_secs();
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, (s / 60) % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

/// Horizontal slider drawn by hand. Returns the response and, while the user is
/// interacting, the value under the pointer (0..=1).
fn h_slider(ui: &mut Ui, id: &str, rect: Rect, value: f32, accent: Color32) -> (egui::Response, Option<f32>) {
    let resp = ui.interact(rect, ui.scope_id().with(id), Sense::click_and_drag());
    let active = resp.hovered() || resp.dragged();
    let cy = rect.center().y;
    let th = if active { 6.0 } else { 4.0 };
    let track = Rect::from_min_max(
        Pos2::new(rect.left(), cy - th / 2.0),
        Pos2::new(rect.right(), cy + th / 2.0),
    );
    let p = ui.painter();
    p.rect_filled(track, CornerRadius::same(3), Color32::from_white_alpha(22));
    let x = rect.left() + rect.width() * value.clamp(0.0, 1.0);
    p.rect_filled(
        Rect::from_min_max(track.min, Pos2::new(x, track.max.y)),
        CornerRadius::same(3),
        accent,
    );
    if active {
        p.circle_filled(Pos2::new(x, cy), 7.0, Color32::WHITE);
    }
    let new = if resp.dragged() || resp.clicked() || resp.drag_started() {
        resp.interact_pointer_pos()
            .map(|pos| ((pos.x - rect.left()) / rect.width()).clamp(0.0, 1.0))
    } else {
        None
    };
    (resp.on_hover_cursor(egui::CursorIcon::PointingHand), new)
}

/// SoundCloud-style progress bar: bars follow the track's loudness; played part is coloured.
fn wave_seek(
    ui: &mut Ui,
    id: &str,
    rect: Rect,
    frac: f32,
    peaks: Option<&[f32]>,
    accent: Color32,
    time: f64,
) -> (egui::Response, Option<f32>) {
    let resp = ui.interact(rect, ui.scope_id().with(id), Sense::click_and_drag());
    let hover_x = resp.hover_pos().map(|p| p.x);
    let (bar_w, step) = (2.0f32, 3.0f32);
    let n = (((rect.width() + 1.0) / step).floor() as usize).max(1);
    let base = rect.top() + rect.height() * 0.64;
    let up = base - rect.top();
    let down = rect.bottom() - base - 2.0;
    let p = ui.painter();
    for i in 0..n {
        let x = rect.left() + i as f32 * step;
        let v = match peaks {
            Some(pk) if !pk.is_empty() => {
                let a = i * pk.len() / n;
                let b = ((i + 1) * pk.len() / n).max(a + 1).min(pk.len());
                pk[a..b].iter().cloned().fold(0.0, f32::max)
            }
            // still analysing: a soft pulsing placeholder
            _ => 0.14 + 0.06 * ((i as f64 * 0.2 - time * 3.0).sin() as f32 + 1.0),
        };
        let h = (v * up).max(2.0);
        let t = (x + bar_w / 2.0 - rect.left()) / rect.width();
        let hov = hover_x.map_or(false, |hx| x <= hx);
        let (top_col, bot_col) = if t <= frac {
            (accent, accent.gamma_multiply(0.38))
        } else if hov {
            (Color32::from_white_alpha(190), Color32::from_white_alpha(60))
        } else {
            (Color32::from_white_alpha(120), Color32::from_white_alpha(36))
        };
        p.rect_filled(
            Rect::from_min_max(Pos2::new(x, base - h), Pos2::new(x + bar_w, base)),
            CornerRadius::ZERO,
            top_col,
        );
        let rh = (h * 0.55).min(down).max(0.0);
        if rh > 0.5 {
            p.rect_filled(
                Rect::from_min_max(Pos2::new(x, base + 1.0), Pos2::new(x + bar_w, base + 1.0 + rh)),
                CornerRadius::ZERO,
                bot_col,
            );
        }
    }
    // baseline and playhead
    p.hline(rect.x_range(), base, Stroke::new(1.0, Color32::from_white_alpha(170)));
    let px = rect.left() + rect.width() * frac;
    p.vline(px, rect.y_range(), Stroke::new(1.5, Color32::WHITE));
    let new = if resp.dragged() || resp.clicked() || resp.drag_started() {
        resp.interact_pointer_pos()
            .map(|pos| ((pos.x - rect.left()) / rect.width()).clamp(0.0, 1.0))
    } else {
        None
    };
    (resp.on_hover_cursor(egui::CursorIcon::PointingHand), new)
}

/// Vertical slider for the equaliser. Returns true if changed.
fn v_slider(ui: &mut Ui, id: &str, rect: Rect, value: &mut f32, accent: Color32) -> bool {
    const RANGE: f32 = 12.0;
    let resp = ui.interact(rect, ui.scope_id().with(id), Sense::click_and_drag());
    let mut changed = false;
    if resp.double_clicked() {
        *value = 0.0;
        changed = true;
    } else if resp.dragged() || resp.clicked() {
        if let Some(pos) = resp.interact_pointer_pos() {
            let t = ((pos.y - rect.top()) / rect.height()).clamp(0.0, 1.0);
            let mut v = (0.5 - t) * 2.0 * RANGE;
            if v.abs() < 0.6 {
                v = 0.0; // snap to centre
            }
            *value = (v * 2.0).round() / 2.0;
            changed = true;
        }
    }
    let cx = rect.center().x;
    let p = ui.painter();
    let track = Rect::from_min_max(Pos2::new(cx - 2.0, rect.top()), Pos2::new(cx + 2.0, rect.bottom()));
    p.rect_filled(track, CornerRadius::same(2), Color32::from_white_alpha(22));
    let mid = rect.center().y;
    p.line_segment(
        [Pos2::new(cx - 7.0, mid), Pos2::new(cx + 7.0, mid)],
        Stroke::new(1.0, Color32::from_white_alpha(50)),
    );
    let y = mid - (*value / RANGE) * rect.height() * 0.5;
    p.rect_filled(
        Rect::from_two_pos(Pos2::new(cx - 2.0, mid), Pos2::new(cx + 2.0, y)),
        CornerRadius::same(2),
        accent,
    );
    let hot = resp.hovered() || resp.dragged();
    p.circle_filled(Pos2::new(cx, y), if hot { 8.0 } else { 6.5 }, Color32::WHITE);
    p.circle_stroke(Pos2::new(cx, y), if hot { 8.0 } else { 6.5 }, Stroke::new(2.0, accent));
    resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    changed
}

fn pill_button(ui: &mut Ui, id: &str, rect: Rect, label: &str, selected: bool, accent: Color32) -> egui::Response {
    let resp = ui.interact(rect, ui.scope_id().with(id), Sense::click());
    let fill = if selected {
        accent.gamma_multiply(0.28)
    } else if resp.hovered() {
        SURFACE_HI
    } else {
        SURFACE
    };
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same((rect.height() / 2.0) as u8), fill);
    if selected {
        p.rect_stroke(
            rect,
            CornerRadius::same((rect.height() / 2.0) as u8),
            Stroke::new(1.0, accent.gamma_multiply(0.7)),
            StrokeKind::Inside,
        );
    }
    p.text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        FontId::proportional(13.5),
        if selected { TEXT } else { DIM },
    );
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn gradient_rect(painter: &egui::Painter, rect: Rect, top: Color32, bottom: Color32) {
    let mut m = Mesh::default();
    m.colored_vertex(rect.left_top(), top);
    m.colored_vertex(rect.right_top(), top);
    m.colored_vertex(rect.right_bottom(), bottom);
    m.colored_vertex(rect.left_bottom(), bottom);
    m.add_triangle(0, 1, 2);
    m.add_triangle(0, 2, 3);
    painter.add(Shape::mesh(m));
}

// ───────────────────────────── text helpers ─────────────────────────────

/// Draws `text` inside `area`. If it fits it is static; if it is too long it gets an
/// ellipsis, or – when `active` – scrolls back and forth so the whole title can be read.
fn scroll_text(ui: &Ui, area: Rect, text: &str, font: FontId, color: Color32, center: bool, active: bool) {
    let ctx = ui.ctx();
    let p = ui.painter().with_clip_rect(area.intersect(ui.clip_rect()));
    let galley = ui.painter().layout_no_wrap(text.to_owned(), font.clone(), color);
    let tw = galley.size().x;
    let y = area.center().y - galley.size().y / 2.0;
    if tw <= area.width() {
        let x = if center { area.center().x - tw / 2.0 } else { area.left() };
        p.galley(Pos2::new(x, y), galley, color);
        return;
    }
    if !active {
        let mut job = egui::text::LayoutJob::single_section(
            text.to_owned(),
            egui::TextFormat::simple(font, color),
        );
        job.wrap.max_width = area.width();
        job.wrap.max_rows = 1;
        job.wrap.break_anywhere = true;
        job.wrap.overflow_character = Some('…');
        let g = ui.painter().layout_job(job);
        p.galley(Pos2::new(area.left(), y), g, color);
        return;
    }

    const SPEED: f32 = 45.0; // px / s
    const PAUSE: f32 = 1.3; // s
    let overflow = tw - area.width();
    let travel = overflow / SPEED;
    let cycle = 2.0 * (PAUSE + travel);
    let id = egui::Id::NULL.with(("marquee", text));
    let now = ctx.input(|i| i.time);
    // (start, last seen): restart the animation if it was not drawn for a while.
    let start = ctx.data_mut(|d| {
        let e = d.get_temp_mut_or_insert_with(id, || (now, now));
        if now - e.1 > 0.4 {
            e.0 = now;
        }
        e.1 = now;
        e.0
    });
    let t = ((now - start) as f32) % cycle;
    let offset = if t < PAUSE {
        0.0
    } else if t < PAUSE + travel {
        (t - PAUSE) * SPEED
    } else if t < 2.0 * PAUSE + travel {
        overflow
    } else {
        overflow - (t - 2.0 * PAUSE - travel) * SPEED
    };
    p.galley(Pos2::new(area.left() - offset, y), galley, color);
    ctx.request_repaint_after(Duration::from_millis(16));
}

// ───────────────────────────── main layout ─────────────────────────────

pub fn draw(app: &mut App, root: &mut Ui) {
    let ctx = root.ctx().clone();
    let accent = app.accent;

    let full = root.max_rect();
    root.painter().rect_filled(full, 0.0, BG);
    if app.viz {
        draw_viz(app, root, full);
        return;
    }
    // Background tinted with the cover colour.
    gradient_rect(
        root.painter(),
        Rect::from_min_size(full.min, vec2(full.width(), full.height() * 0.6)),
        accent.gamma_multiply(0.22),
        Color32::TRANSPARENT,
    );

    egui::CentralPanel::default()
        .frame(egui::Frame::new().inner_margin(Margin::symmetric(22, 14)))
        .show(root, |ui| {
            let avail = ui.available_rect_before_wrap();
            if avail.width() >= 880.0 {
                // Wide window: player on the left, playlist / equaliser / settings on the right.
                let content_w = avail.width().min(1360.0);
                let lw = (content_w * 0.40).clamp(400.0, 520.0);
                let gap = 36.0;
                let x0 = avail.center().x - content_w / 2.0;
                let left = Rect::from_min_size(Pos2::new(x0, avail.top()), vec2(lw, avail.height()));
                ui.scope_builder(egui::UiBuilder::new().max_rect(left), |ui| {
                    draw_player(app, ui, &ctx, true);
                });
                let right = Rect::from_min_size(
                    Pos2::new(x0 + lw + gap, avail.top()),
                    vec2(content_w - lw - gap, avail.height()),
                );
                ui.scope_builder(egui::UiBuilder::new().max_rect(right), |ui| {
                    ui.add_space(40.0);
                    draw_lists(app, ui, &ctx);
                });
            } else {
                let content_w = avail.width().min(600.0);
                let r = Rect::from_min_size(
                    Pos2::new(avail.center().x - content_w / 2.0, avail.top()),
                    vec2(content_w, avail.height()),
                );
                ui.scope_builder(egui::UiBuilder::new().max_rect(r), |ui| {
                    draw_player(app, ui, &ctx, false);
                    draw_lists(app, ui, &ctx);
                });
            }
        });
}

fn track_texts(app: &App) -> (String, String) {
    match app.current.and_then(|i| app.tracks.get(i)) {
        Some(t) => {
            let sub = match (t.artist.is_empty(), t.album.is_empty()) {
                (false, false) => format!("{} · {}", t.artist, t.album),
                (false, true) => t.artist.clone(),
                (true, false) => t.album.clone(),
                _ => String::new(),
            };
            (t.title.clone(), sub)
        }
        None => (tr(app.lang, K::NothingPlaying).into(), tr(app.lang, K::AddMusicHint).into()),
    }
}

fn draw_player(app: &mut App, ui: &mut Ui, ctx: &egui::Context, wide: bool) {
    let accent = app.accent;
    let w = ui.available_width();
    let h = ui.available_height();

    // Header: brand on the left, panel toggles + visualizer on the right
    let (hdr, _) = ui.allocate_exact_size(vec2(w, 34.0), Sense::hover());
    ui.painter().text(
        hdr.left_center(),
        Align2::LEFT_CENTER,
        "W A V E L E T",
        FontId::proportional(12.0),
        accent,
    );
    {
        let l = app.lang;
        // right → left
        let items = [
            (Icon::Viz, None, K::VizTooltip),
            (Icon::Gear, Some(View::Settings), K::TabSettings),
            (Icon::Eq, Some(View::Equalizer), K::TabEqualizer),
            (Icon::List, Some(View::Playlist), K::PlaylistMenu),
            (Icon::Library, Some(View::Library), K::Library),
        ];
        let mut clicked: Option<Option<View>> = None;
        for (i, (ic, view, key)) in items.iter().enumerate() {
            let c = Pos2::new(hdr.right() - 17.0 - i as f32 * 38.0, hdr.center().y);
            let active = match view {
                Some(View::Playlist) => app.view == View::Playlist && app.pl_menu,
                Some(v) => *v == app.view,
                None => false,
            };
            if toggle_icon(ui, &format!("hdr{i}"), c, 34.0, *ic, active, accent, tr(l, *key)).clicked() {
                clicked = Some(*view);
            }
        }
        match clicked {
            Some(None) => app.viz = true,
            Some(Some(v)) => app.click_header_icon(v),
            None => {}
        }
    }
    if let Some(err) = app.error.clone() {
        let (r, _) = ui.allocate_exact_size(vec2(w, 16.0), Sense::hover());
        scroll_text(ui, r, &err, FontId::proportional(11.5), Color32::from_rgb(255, 120, 120), false, true);
    }

    // Cover
    // The cover has a fixed size and only shrinks when the window is too short;
    // any extra window height goes to the track list.
    let menu_open = app.view == View::Playlist && app.pl_menu;
    let wave_extra = if app.seek_style == SeekStyle::Waveform { -10.0 } else { 0.0 };
    let reserve = (if menu_open { 690.0 } else { 630.0 }) + wave_extra;
    let cover = if wide {
        w.min(h * 0.42).clamp(96.0, 340.0)
    } else {
        let base = (w * 0.5).min(220.0);
        base.min(h - reserve).clamp(80.0, base.max(80.0))
    };
    ui.add_space(4.0);
    let (cover_rect, _) = ui.allocate_exact_size(vec2(w, cover), Sense::hover());
    let cover_rect = Rect::from_center_size(cover_rect.center(), vec2(cover, cover));
    let radius = CornerRadius::same(22);
    ui.painter().add(
        egui::Shadow {
            offset: [0, 14],
            blur: 40,
            spread: 0,
            color: accent.gamma_multiply(0.45),
        }
        .as_shape(cover_rect, radius),
    );
    if let Some(tex) = &app.cover {
        ui.put(
            cover_rect,
            egui::Image::new(tex)
                .corner_radius(radius)
                .fit_to_exact_size(cover_rect.size()),
        );
    } else {
        paint_placeholder(ui.painter(), cover_rect, accent, app.is_playing(), ui.input(|i| i.time));
    }

    // Title / artist (scroll when they do not fit)
    ui.add_space(6.0);
    let (title, sub) = track_texts(app);
    let (r, _) = ui.allocate_exact_size(vec2(w, 28.0), Sense::hover());
    scroll_text(ui, r, &title, FontId::proportional(21.0), TEXT, true, true);
    let (r, _) = ui.allocate_exact_size(vec2(w, 20.0), Sense::hover());
    scroll_text(ui, r, &sub, FontId::proportional(13.5), DIM, true, true);

    // Mini spectrum: only with the line progress bar (the waveform style replaces it)
    if app.seek_style == SeekStyle::Line {
        ui.add_space(2.0);
        let (spec_rect, _) = ui.allocate_exact_size(vec2(w, 46.0), Sense::hover());
        paint_spectrum(ui.painter(), spec_rect, app, accent);
    }

    draw_seek(app, ui, w, accent);
    draw_transport(app, ui, ctx, w, accent);
    draw_volume(app, ui, w, accent);
}

fn draw_seek(app: &mut App, ui: &mut Ui, w: f32, accent: Color32) {
    let dur = app
        .current
        .and_then(|i| app.tracks.get(i))
        .map_or(Duration::ZERO, |t| t.duration);
    let pos = app.engine.as_ref().map_or(Duration::ZERO, |e| e.position());
    let frac = match app.seeking {
        Some(f) => f,
        None if dur.as_secs_f32() > 0.0 => (pos.as_secs_f32() / dur.as_secs_f32()).clamp(0.0, 1.0),
        None => 0.0,
    };
    let wave = app.seek_style == SeekStyle::Waveform;
    let peaks_arc = app.waveform.as_ref().map(|wf| wf.peaks.clone());
    let guard = peaks_arc.as_ref().and_then(|a| a.lock().ok());
    let peaks: Option<&[f32]> = guard.as_ref().and_then(|g| g.as_deref());
    let time = ui.input(|i| i.time);
    let (seek_rect, _) = ui.allocate_exact_size(vec2(w, if wave { 64.0 } else { 18.0 }), Sense::hover());
    let (resp, new) = if wave {
        wave_seek(ui, "seek", seek_rect, frac, peaks, accent, time)
    } else {
        h_slider(ui, "seek", seek_rect, frac, accent)
    };
    if let Some(v) = new {
        app.seeking = Some(v);
    }
    if resp.drag_stopped() || resp.clicked() {
        if let (Some(v), Some(e)) = (app.seeking.take(), &app.engine) {
            e.seek(Duration::from_secs_f32(v * dur.as_secs_f32()));
        }
    }
    let shown = app
        .seeking
        .map_or(pos, |f| Duration::from_secs_f32(f * dur.as_secs_f32()));
    let (trow, _) = ui.allocate_exact_size(vec2(w, 14.0), Sense::hover());
    let p = ui.painter();
    p.text(trow.left_center(), Align2::LEFT_CENTER, fmt_time(shown), FontId::monospace(12.0), DIM);
    p.text(
        trow.right_center(),
        Align2::RIGHT_CENTER,
        format!("-{}", fmt_time(dur.saturating_sub(shown))),
        FontId::monospace(12.0),
        DIM,
    );
}

fn draw_transport(app: &mut App, ui: &mut Ui, ctx: &egui::Context, w: f32, accent: Color32) {
    let (trect, _) = ui.allocate_exact_size(vec2(w, 64.0), Sense::hover());
    let cy = trect.center().y;
    let cx = trect.center().x;
    let off = Color32::from_rgb(120, 127, 145);
    if icon_button(ui, "shuf", Pos2::new(cx - 138.0, cy), 38.0, Icon::Shuffle, if app.shuffle { accent } else { off }).clicked() {
        app.shuffle = !app.shuffle;
    }
    if icon_button(ui, "prev", Pos2::new(cx - 72.0, cy), 46.0, Icon::Prev, TEXT).clicked() {
        app.prev(ctx);
    }
    let pc = Pos2::new(cx, cy);
    let presp = ui.interact(Rect::from_center_size(pc, vec2(60.0, 60.0)), ui.scope_id().with("play"), Sense::click());
    let pr = if presp.hovered() { 31.0 } else { 29.0 };
    ui.painter().circle_filled(pc, pr + 5.0, accent.gamma_multiply(0.2));
    ui.painter().circle_filled(pc, pr, accent);
    let ic = if app.is_playing() { Icon::Pause } else { Icon::Play };
    let on_accent = if luminance(accent) > 0.6 { Color32::from_rgb(18, 18, 24) } else { Color32::WHITE };
    paint_icon(ui.painter(), ic, pc, 11.5, on_accent);
    if presp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
        app.toggle_play(ctx);
    }
    if icon_button(ui, "next", Pos2::new(cx + 72.0, cy), 46.0, Icon::Next, TEXT).clicked() {
        app.next(ctx, false);
    }
    let rep_icon = if app.repeat == Repeat::One { Icon::RepeatOne } else { Icon::Repeat };
    if icon_button(ui, "rep", Pos2::new(cx + 138.0, cy), 38.0, rep_icon, if app.repeat != Repeat::Off { accent } else { off }).clicked() {
        app.repeat = match app.repeat {
            Repeat::Off => Repeat::All,
            Repeat::All => Repeat::One,
            Repeat::One => Repeat::Off,
        };
    }
}

fn draw_volume(app: &mut App, ui: &mut Ui, w: f32, accent: Color32) {
    let (vrect, _) = ui.allocate_exact_size(vec2(w, 26.0), Sense::hover());
    let vol_w = (w * 0.5).min(220.0);
    let vstart = vrect.center().x - vol_w / 2.0;
    let icon_c = Pos2::new(vstart - 18.0, vrect.center().y);
    if icon_button(ui, "mute", icon_c, 26.0, if app.volume <= 0.001 { Icon::Muted } else { Icon::Volume }, DIM).clicked() {
        app.volume = if app.volume <= 0.001 { 1.0 } else { 0.0 };
        let v = app.volume;
        if let Some(e) = app.engine.as_mut() {
            e.set_volume(v);
        }
    }
    // playback speed pill (click: choose from the list)
    {
        let l = app.lang;
        let label = fmt_speed(app.speed);
        let pw = 58.0;
        let pr = Rect::from_min_size(Pos2::new(vrect.left(), vrect.center().y - 12.0), vec2(pw, 24.0));
        let resp = ui.interact(pr, ui.scope_id().with("speed_pill"), Sense::click());
        let changed = (app.speed - 1.0).abs() > 0.001;
        let fill = if changed { accent.gamma_multiply(0.28) } else if resp.hovered() { Color32::from_white_alpha(20) } else { Color32::from_white_alpha(10) };
        ui.painter().rect_filled(pr, CornerRadius::same(12), fill);
        ui.painter().text(
            pr.center(),
            Align2::CENTER_CENTER,
            &label,
            FontId::monospace(12.0),
            if changed { accent } else { DIM },
        );
        let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tr(l, K::Speed));
        let mut pick: Option<f32> = None;
        egui::Popup::menu(&resp).show(|ui| {
            ui.set_min_width(90.0);
            for sp in SPEEDS {
                let text = fmt_speed(sp);
                if ui.selectable_label((app.speed - sp).abs() < 0.001, text).clicked() {
                    pick = Some(sp);
                    ui.close();
                }
            }
        });
        if let Some(sp) = pick {
            app.set_speed(sp);
        }
    }
    let srect = Rect::from_min_size(Pos2::new(vstart, vrect.top()), vec2(vol_w, vrect.height()));
    let (_, newv) = h_slider(ui, "vol", srect, app.volume, accent);
    if let Some(v) = newv {
        app.volume = v;
        if let Some(e) = app.engine.as_mut() {
            e.set_volume(v);
        }
    }
    ui.painter().text(
        Pos2::new(srect.right() + 12.0, vrect.center().y),
        Align2::LEFT_CENTER,
        format!("{:.0}%", app.volume * 100.0),
        FontId::monospace(11.5),
        DIM,
    );
}

fn text_width(ui: &Ui, s: &str, size: f32) -> f32 {
    ui.painter()
        .layout_no_wrap(s.to_owned(), FontId::proportional(size), TEXT)
        .size()
        .x
}

/// Rounded translucent panel that fills the remaining space; `add` draws inside it.
fn card(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    let rect = ui.available_rect_before_wrap();
    let r = CornerRadius::same(18);
    ui.painter().rect_filled(rect, r, Color32::from_white_alpha(8));
    ui.painter()
        .rect_stroke(rect, r, Stroke::new(1.0, Color32::from_white_alpha(14)), StrokeKind::Inside);
    ui.scope_builder(egui::UiBuilder::new().max_rect(rect.shrink2(vec2(14.0, 12.0))), add);
}

fn divider(ui: &mut Ui) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().rect_filled(r, 0.0, Color32::from_white_alpha(14));
}

/// A row of text buttons in one rounded container. Returns the clicked index.
fn segmented(ui: &mut Ui, id: &str, rect: Rect, labels: &[&str]) -> Option<usize> {
    let p = ui.painter().clone();
    p.rect_filled(rect, CornerRadius::same(12), Color32::from_white_alpha(10));
    let n = labels.len();
    let sw = rect.width() / n as f32;
    let mut clicked = None;
    for (i, label) in labels.iter().enumerate() {
        let r = Rect::from_min_size(Pos2::new(rect.left() + i as f32 * sw, rect.top()), vec2(sw, rect.height()));
        let resp = ui.interact(r, ui.scope_id().with((id, i)), Sense::click());
        if resp.hovered() {
            p.rect_filled(r.shrink(2.0), CornerRadius::same(10), Color32::from_white_alpha(16));
        }
        if i > 0 {
            p.line_segment(
                [Pos2::new(r.left(), r.top() + 8.0), Pos2::new(r.left(), r.bottom() - 8.0)],
                Stroke::new(1.0, Color32::from_white_alpha(18)),
            );
        }
        scroll_text(
            ui,
            r.shrink2(vec2(6.0, 0.0)),
            label,
            FontId::proportional(13.0),
            TEXT,
            true,
            false,
        );
        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            clicked = Some(i);
        }
    }
    clicked
}

fn primary_button(ui: &mut Ui, id: &str, rect: Rect, label: &str, accent: Color32) -> egui::Response {
    let resp = ui.interact(rect, ui.scope_id().with(id), Sense::click());
    let fill = if resp.hovered() { lighten(accent) } else { accent };
    ui.painter().rect_filled(rect, CornerRadius::same(12), fill);
    let fg = if luminance(accent) > 0.6 { Color32::from_rgb(18, 18, 24) } else { Color32::WHITE };
    scroll_text(ui, rect.shrink2(vec2(8.0, 0.0)), label, FontId::proportional(13.5), fg, true, false);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn ghost_button(ui: &mut Ui, id: &str, rect: Rect, label: &str) -> egui::Response {
    let resp = ui.interact(rect, ui.scope_id().with(id), Sense::click());
    let fill = if resp.hovered() { Color32::from_white_alpha(20) } else { Color32::from_white_alpha(10) };
    ui.painter().rect_filled(rect, CornerRadius::same(12), fill);
    scroll_text(ui, rect.shrink2(vec2(8.0, 0.0)), label, FontId::proportional(13.5), TEXT, true, false);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn draw_lists(app: &mut App, ui: &mut Ui, ctx: &egui::Context) {
    ui.add_space(4.0);
    match app.view {
        View::Playlist => draw_playlist(app, ui, ctx),
        View::Equalizer => draw_eq(app, ui),
        View::Settings => draw_settings(app, ui),
        View::Library => draw_library(app, ui, ctx),
        View::Info => draw_info(app, ui),
    }
}

// ───────────────────────────── settings ─────────────────────────────

fn section_title(ui: &mut Ui, text: &str, accent: Color32) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 20.0), Sense::hover());
    ui.painter().text(r.left_center(), Align2::LEFT_CENTER, text.to_uppercase(), FontId::proportional(11.5), accent);
}

fn draw_settings(app: &mut App, ui: &mut Ui) {
    let accent = app.accent;
    let l = app.lang;
    let mut new_pref: Option<Option<Lang>> = None;
    let mut new_seek: Option<SeekStyle> = None;
    card(ui, |ui| {
        let w = ui.available_width();
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            section_title(ui, tr(l, K::Language), accent);

            let sys = crate::i18n::system_lang();
            // (preference value, main label, secondary label)
            let mut rows: Vec<(Option<Lang>, &str, String)> =
                vec![(None, tr(l, K::LangAuto), sys.native_name().to_string())];
            rows.extend(crate::i18n::ALL.iter().map(|&x| (Some(x), x.native_name(), String::new())));
            for (i, (value, label, sub)) in rows.iter().enumerate() {
                let (rect, resp) = ui.allocate_exact_size(vec2(w, 40.0), Sense::click());
                let selected = app.lang_pref == *value;
                let p = ui.painter();
                if selected {
                    p.rect_filled(rect, CornerRadius::same(10), accent.gamma_multiply(0.18));
                } else if resp.hovered() {
                    p.rect_filled(rect, CornerRadius::same(10), Color32::from_white_alpha(9));
                }
                p.text(
                    Pos2::new(rect.left() + 14.0, rect.center().y),
                    Align2::LEFT_CENTER,
                    label,
                    FontId::proportional(14.5),
                    TEXT,
                );
                if !sub.is_empty() {
                    p.text(
                        Pos2::new(rect.right() - 40.0, rect.center().y),
                        Align2::RIGHT_CENTER,
                        sub,
                        FontId::proportional(12.5),
                        DIM,
                    );
                }
                // radio indicator
                let c = Pos2::new(rect.right() - 18.0, rect.center().y);
                p.circle_stroke(c, 7.0, Stroke::new(1.5, if selected { accent } else { Color32::from_white_alpha(60) }));
                if selected {
                    p.circle_filled(c, 3.6, accent);
                }
                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    new_pref = Some(*value);
                }
                let _ = i;
            }
            let (r, _) = ui.allocate_exact_size(vec2(w, 22.0), Sense::hover());
            ui.painter().text(
                Pos2::new(r.left() + 14.0, r.center().y),
                Align2::LEFT_CENTER,
                tr(l, K::LangHint),
                FontId::proportional(11.5),
                DIM,
            );

            ui.add_space(12.0);
            divider(ui);
            ui.add_space(12.0);
            section_title(ui, tr(l, K::SeekStyle), accent);
            for (style, key) in [(SeekStyle::Line, K::SeekLine), (SeekStyle::Waveform, K::SeekWave)] {
                let (rect, resp) = ui.allocate_exact_size(vec2(w, 46.0), Sense::click());
                let selected = app.seek_style == style;
                let p = ui.painter();
                if selected {
                    p.rect_filled(rect, CornerRadius::same(10), accent.gamma_multiply(0.18));
                } else if resp.hovered() {
                    p.rect_filled(rect, CornerRadius::same(10), Color32::from_white_alpha(9));
                }
                p.text(
                    Pos2::new(rect.left() + 14.0, rect.center().y),
                    Align2::LEFT_CENTER,
                    tr(l, key),
                    FontId::proportional(14.5),
                    TEXT,
                );
                // tiny preview of the style
                let pv = Rect::from_min_size(Pos2::new(rect.right() - 40.0 - 104.0, rect.center().y - 11.0), vec2(104.0, 22.0));
                match style {
                    SeekStyle::Line => {
                        let tr_ = Rect::from_center_size(pv.center(), vec2(pv.width(), 4.0));
                        p.rect_filled(tr_, CornerRadius::same(2), Color32::from_white_alpha(30));
                        p.rect_filled(
                            Rect::from_min_size(tr_.min, vec2(tr_.width() * 0.4, 4.0)),
                            CornerRadius::same(2),
                            accent,
                        );
                    }
                    SeekStyle::Waveform => {
                        for i in 0..20 {
                            let x = pv.left() + i as f32 * 5.3;
                            let hh = 3.0 + 17.0 * ((i as f32 * 0.9).sin() * (i as f32 * 0.37).cos()).abs();
                            let col = if (i as f32) < 8.0 { accent } else { Color32::from_white_alpha(80) };
                            p.rect_filled(
                                Rect::from_min_max(Pos2::new(x, pv.center().y + 4.0 - hh * 0.65), Pos2::new(x + 3.0, pv.center().y + 4.0)),
                                CornerRadius::same(1),
                                col,
                            );
                        }
                    }
                }
                let c = Pos2::new(rect.right() - 18.0, rect.center().y);
                p.circle_stroke(c, 7.0, Stroke::new(1.5, if selected { accent } else { Color32::from_white_alpha(60) }));
                if selected {
                    p.circle_filled(c, 3.6, accent);
                }
                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    new_seek = Some(style);
                }
            }

            ui.add_space(12.0);
            divider(ui);
            ui.add_space(12.0);
            section_title(ui, tr(l, K::Shortcuts), accent);
            let keys = [
                ("Space", K::DescPlay),
                ("← / →", K::DescSeek),
                ("↑ / ↓", K::DescVolume),
                ("N / P", K::DescNextPrev),
                ("V", K::DescViz),
                ("F", K::DescFullscreen),
                ("Esc", K::DescBack),
            ];
            for (key, desc) in keys {
                let (r, _) = ui.allocate_exact_size(vec2(w, 30.0), Sense::hover());
                let kw = (text_width(ui, key, 12.0) + 18.0).max(40.0);
                let chip = Rect::from_min_size(Pos2::new(r.left() + 14.0, r.center().y - 11.0), vec2(kw, 22.0));
                let p = ui.painter();
                p.rect_filled(chip, CornerRadius::same(6), Color32::from_white_alpha(14));
                p.text(chip.center(), Align2::CENTER_CENTER, key, FontId::monospace(11.5), TEXT);
                scroll_text(
                    ui,
                    Rect::from_min_max(Pos2::new(chip.right() + 12.0, r.top()), Pos2::new(r.right() - 6.0, r.bottom())),
                    tr(l, desc),
                    FontId::proportional(13.0),
                    DIM,
                    false,
                    false,
                );
            }
        });
    });
    if let Some(pref) = new_pref {
        app.set_language(pref);
    }
    if let Some(style) = new_seek {
        app.seek_style = style;
        app.save_settings();
        let ctx = ui.ctx().clone();
        app.start_waveform(&ctx);
    }
}

// ───────────────────────────── visualiser mode ─────────────────────────────

pub const SPEEDS: [f32; 9] = [0.5, 0.75, 1.0, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0];

pub fn fmt_speed(v: f32) -> String {
    if (v * 100.0).round() % 10.0 == 0.0 { format!("{:.1}×", v) } else { format!("{:.2}×", v) }
}

pub const VIZ_STYLES: usize = 7;

fn draw_viz(app: &mut App, root: &mut Ui, full: Rect) {
    let ctx = root.ctx().clone();
    let accent = app.accent;
    let p = root.painter().clone();

    // Background: dimmed cover + accent glow + dark vignette for the controls.
    if let Some(tex) = &app.cover {
        let side = full.width().max(full.height()) * 1.05;
        let r = Rect::from_center_size(full.center(), vec2(side, side));
        p.with_clip_rect(full).image(
            tex.id(),
            r,
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            Color32::WHITE.gamma_multiply(0.13),
        );
    }
    gradient_rect(&p, full, accent.gamma_multiply(0.20), Color32::TRANSPARENT);
    // The waveform progress bar is taller than the line, so the control block grows with it.
    let seek_extra: f32 = if app.seek_style == SeekStyle::Waveform { 50.0 } else { 0.0 };
    let ctrl_h = (210.0 + seek_extra).min(full.height() * 0.6);
    gradient_rect(
        &p,
        Rect::from_min_max(Pos2::new(full.left(), full.bottom() - ctrl_h - 40.0), full.max),
        Color32::TRANSPARENT,
        BG.gamma_multiply(0.92),
    );

    let vr = Rect::from_min_max(
        Pos2::new(full.left() + 28.0, full.top() + 64.0),
        Pos2::new(full.right() - 28.0, full.bottom() - ctrl_h),
    );
    let click = root.interact(vr, root.scope_id().with("viz_area"), Sense::click());
    if click.clicked() {
        app.viz_style = (app.viz_style + 1) % VIZ_STYLES;
    }

    let n = BARS;
    let bass = app.bars[..6].iter().sum::<f32>() / 6.0;
    let tnow = root.input(|i| i.time);
    match app.viz_style % VIZ_STYLES {
        // Classic bars with a reflection.
        0 => {
            let gap = (vr.width() / n as f32 * 0.28).max(2.0);
            let bw = ((vr.width() - gap * (n as f32 - 1.0)) / n as f32).max(1.0);
            let base = vr.top() + vr.height() * 0.8;
            let up = base - vr.top();
            let down = (vr.bottom() - base).max(0.0);
            for i in 0..n {
                let v = app.bars[i];
                let bh = (v * up).max(3.0);
                let x = vr.left() + i as f32 * (bw + gap);
                let col = mix(accent, Color32::WHITE, 0.15 + 0.55 * v);
                let rad = CornerRadius::same((bw / 2.0).min(255.0) as u8);
                p.rect_filled(Rect::from_min_max(Pos2::new(x, base - bh), Pos2::new(x + bw, base)), rad, col);
                let rh = (bh * 0.35).min(down - 6.0).max(0.0);
                if rh > 1.0 {
                    p.rect_filled(
                        Rect::from_min_max(Pos2::new(x, base + 5.0), Pos2::new(x + bw, base + 5.0 + rh)),
                        rad,
                        col.gamma_multiply(0.16),
                    );
                }
                let py = base - (app.peaks[i] * up).max(3.0) - 6.0;
                if app.peaks[i] > 0.04 {
                    p.rect_filled(
                        Rect::from_min_size(Pos2::new(x, py), vec2(bw, 3.0)),
                        1.5,
                        Color32::from_white_alpha(170),
                    );
                }
            }
        }
        // Symmetric "waveform" bars, lows in the centre.
        1 => {
            let step = vr.width() / (2 * n) as f32;
            let bw = (step * 0.68).max(1.0);
            let cy = vr.center().y;
            for k in 0..n {
                let v = app.bars[k];
                let hh = (v * vr.height() * 0.5).max(3.0);
                let col = mix(accent, Color32::WHITE, 0.15 + 0.55 * v);
                for sgn in [-1.0f32, 1.0] {
                    let x = vr.center().x + sgn * (k as f32 + 0.5) * step;
                    p.rect_filled(
                        Rect::from_min_max(Pos2::new(x - bw / 2.0, cy - hh), Pos2::new(x + bw / 2.0, cy + hh)),
                        CornerRadius::same((bw / 2.0).min(255.0) as u8),
                        col,
                    );
                }
            }
        }
        // Circular spectrum around the cover.
        2 => {
            let c = vr.center();
            let big = vr.width().min(vr.height()) * 0.5;
            let r0 = big * 0.40 * (1.0 + 0.06 * bass);
            let m = 2 * n;
            let inner = r0 + 12.0;
            for j in 0..m {
                let idx = if j < n { j } else { m - 1 - j };
                let v = app.bars[idx];
                let ang = -std::f32::consts::FRAC_PI_2 + j as f32 * std::f32::consts::TAU / m as f32;
                let len = 5.0 + v * (big - r0 - 12.0).max(10.0) * 0.95;
                let dir = vec2(ang.cos(), ang.sin());
                let width = (std::f32::consts::TAU * inner / m as f32 * 0.6).max(1.5);
                p.line_segment(
                    [c + dir * inner, c + dir * (inner + len)],
                    Stroke::new(width, mix(accent, Color32::WHITE, 0.15 + 0.6 * v)),
                );
            }
            p.circle_stroke(c, r0 + 5.0, Stroke::new(2.0, accent.gamma_multiply(0.6)));
            let disc = Rect::from_center_size(c, vec2(r0 * 2.0, r0 * 2.0));
            if let Some(tex) = &app.cover {
                root.put(
                    disc,
                    egui::Image::new(tex)
                        .corner_radius(CornerRadius::same(r0.min(255.0) as u8))
                        .fit_to_exact_size(disc.size()),
                );
            } else {
                p.circle_filled(c, r0, Color32::from_rgb(12, 13, 17));
                p.circle_filled(c, r0 * 0.38, accent);
                p.circle_filled(c, r0 * 0.07, Color32::from_rgb(12, 13, 17));
            }
        }
        // Smooth filled "mountain" with a reflection.
        3 => {
            let base = vr.top() + vr.height() * 0.82;
            let up = base - vr.top();
            let wd = vr.width();
            let cols = ((wd / 3.0) as usize).max(8);
            let sample = |x: f32| {
                let f = x * (n as f32 - 1.0);
                let i = f.floor() as usize;
                let j = (i + 1).min(n - 1);
                let t = f - i as f32;
                let t = t * t * (3.0 - 2.0 * t);
                app.bars[i] * (1.0 - t) + app.bars[j] * t
            };
            let mut pts = Vec::with_capacity(cols + 1);
            for c in 0..=cols {
                let x01 = c as f32 / cols as f32;
                let v = sample(x01);
                let x = vr.left() + x01 * wd;
                let y = base - v * up - 2.0;
                pts.push(Pos2::new(x, y));
                p.rect_filled(
                    Rect::from_min_max(Pos2::new(x - 1.0, y), Pos2::new(x + 1.0, base)),
                    0.0,
                    accent.gamma_multiply(0.10 + 0.32 * v),
                );
                let rh = ((base - y) * 0.28).min((vr.bottom() - base - 6.0).max(0.0));
                p.rect_filled(
                    Rect::from_min_max(Pos2::new(x - 1.0, base + 5.0), Pos2::new(x + 1.0, base + 5.0 + rh)),
                    0.0,
                    accent.gamma_multiply(0.07),
                );
            }
            p.add(Shape::line(pts.clone(), Stroke::new(6.0, accent.gamma_multiply(0.18))));
            p.add(Shape::line(pts, Stroke::new(2.5, mix(accent, Color32::WHITE, 0.55))));
        }
        // LED matrix.
        4 => {
            let cols = 32usize;
            let rows = 14usize;
            let cw = vr.width() / cols as f32;
            let ch = (vr.height() * 0.9) / rows as f32;
            let top = vr.bottom() - ch * rows as f32;
            for c in 0..cols {
                let v = app.bars[2 * c].max(app.bars[2 * c + 1]);
                let pk = app.peaks[2 * c].max(app.peaks[2 * c + 1]);
                let lit = (v * rows as f32).round() as usize;
                let pk_row = (pk * rows as f32).round() as usize;
                for r in 0..rows {
                    let rect = Rect::from_min_size(
                        Pos2::new(vr.left() + c as f32 * cw + cw * 0.12, top + (rows - 1 - r) as f32 * ch + ch * 0.12),
                        vec2(cw * 0.76, ch * 0.76),
                    );
                    let col = if r < lit {
                        mix(accent, Color32::WHITE, 0.1 + 0.6 * r as f32 / rows as f32)
                    } else if r + 1 == pk_row && pk_row > lit {
                        Color32::from_white_alpha(190)
                    } else {
                        Color32::from_white_alpha(10)
                    };
                    p.rect_filled(rect, CornerRadius::same(3), col);
                }
            }
        }
        // Pulsing rings: low / mid / high bands plus a spectrum ring.
        5 => {
            let c = vr.center();
            let big = vr.width().min(vr.height()) * 0.5;
            let avg = |a: usize, b: usize| app.bars[a..b].iter().sum::<f32>() / (b - a) as f32;
            for (k, (v, w0)) in [(avg(0, 6), 0.30f32), (avg(6, 24), 0.48), (avg(24, n), 0.66)].into_iter().enumerate() {
                let r = big * (w0 + 0.22 * v.sqrt());
                let col = mix(accent, Color32::WHITE, 0.2 * k as f32);
                p.circle_stroke(c, r, Stroke::new(2.0 + 8.0 * v, col.gamma_multiply(0.25 + 0.5 * v)));
            }
            let m = 2 * n;
            let mut pts = Vec::with_capacity(m);
            for j in 0..m {
                let idx = if j < n { j } else { m - 1 - j };
                let ang = -std::f32::consts::FRAC_PI_2 + j as f32 * std::f32::consts::TAU / m as f32;
                let r = big * (0.18 + 0.12 * bass) + big * 0.2 * app.bars[idx];
                pts.push(c + vec2(ang.cos(), ang.sin()) * r);
            }
            p.add(Shape::closed_line(pts.clone(), Stroke::new(6.0, accent.gamma_multiply(0.2))));
            p.add(Shape::closed_line(pts, Stroke::new(2.0, mix(accent, Color32::WHITE, 0.6))));
            p.circle_filled(c, big * 0.05 * (1.0 + 2.0 * bass), accent);
        }
        // Glowing wave line.
        _ => {
            let cy = vr.center().y;
            let amp = vr.height() * 0.42;
            let steps = ((vr.width() / 3.0) as usize).max(16);
            let mut pts = Vec::with_capacity(steps + 1);
            for s_ in 0..=steps {
                let x01 = s_ as f32 / steps as f32;
                let f = x01 * (n as f32 - 1.0);
                let i = f.floor() as usize;
                let j = (i + 1).min(n - 1);
                let v = app.bars[i] * (1.0 - (f - i as f32)) + app.bars[j] * (f - i as f32);
                // sin(PI) is slightly negative in f32 and powf of a negative is NaN, so clamp
                let edge = (x01 * std::f32::consts::PI).sin().max(0.0).powf(0.6);
                let y = cy + (x01 * 22.0 + tnow as f32 * 3.0).sin() * v * amp * edge;
                pts.push(Pos2::new(vr.left() + x01 * vr.width(), if y.is_finite() { y } else { cy }));
            }
            for (w, a) in [(14.0f32, 0.06f32), (8.0, 0.12), (4.0, 0.3)] {
                p.add(Shape::line(pts.clone(), Stroke::new(w, accent.gamma_multiply(a))));
            }
            p.add(Shape::line(pts, Stroke::new(1.8, mix(accent, Color32::WHITE, 0.7))));
        }
    }

    // Top-right buttons
    let bh = 34.0;
    let mut x = full.right() - 16.0;
    let top = full.top() + 14.0;
    let mut place = |wd: f32| {
        x -= wd;
        let r = Rect::from_min_size(Pos2::new(x, top), vec2(wd, bh));
        x -= 8.0;
        r
    };
    let l = app.lang;
    let exit_label = tr(l, K::Exit);
    let fs_label = if app.fullscreen { tr(l, K::ExitFullscreen) } else { tr(l, K::Fullscreen) };
    let st_label = format!("{} {}/{}", tr(l, K::VizStyle), app.viz_style % VIZ_STYLES + 1, VIZ_STYLES);
    let exit_r = place(text_width(root, exit_label, 13.5) + 40.0);
    let fs_r = place(text_width(root, fs_label, 13.5) + 40.0);
    let st_r = place(text_width(root, &st_label, 13.5) + 40.0);
    if pill_button(root, "viz_exit", exit_r, exit_label, false, accent).clicked() {
        app.viz = false;
        if app.fullscreen {
            app.fullscreen = false;
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(false));
        }
    }
    if pill_button(root, "viz_fs", fs_r, fs_label, app.fullscreen, accent).clicked() {
        app.fullscreen = !app.fullscreen;
        ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(app.fullscreen));
    }
    if pill_button(root, "viz_style", st_r, &st_label, false, accent).clicked() {
        app.viz_style = (app.viz_style + 1) % VIZ_STYLES;
    }

    // Bottom controls
    let cw = (full.width() - 48.0).min(720.0);
    let ctrl = Rect::from_min_size(
        Pos2::new(full.center().x - cw / 2.0, full.bottom() - ctrl_h + 8.0),
        vec2(cw, ctrl_h - 16.0),
    );
    root.scope_builder(egui::UiBuilder::new().max_rect(ctrl), |ui| {
        let w = ui.available_width();
        let (title, sub) = track_texts(app);
        let (r, _) = ui.allocate_exact_size(vec2(w, 30.0), Sense::hover());
        scroll_text(ui, r, &title, FontId::proportional(23.0), TEXT, true, true);
        let (r, _) = ui.allocate_exact_size(vec2(w, 20.0), Sense::hover());
        scroll_text(ui, r, &sub, FontId::proportional(14.0), DIM, true, true);
        draw_seek(app, ui, w, accent);
        draw_transport(app, ui, &ctx, w, accent);
    });
}

fn luminance(c: Color32) -> f32 {
    (0.299 * c.r() as f32 + 0.587 * c.g() as f32 + 0.114 * c.b() as f32) / 255.0
}

fn paint_placeholder(p: &egui::Painter, rect: Rect, accent: Color32, spinning: bool, time: f64) {
    let radius = CornerRadius::same(22);
    p.rect_filled(rect, radius, Color32::from_rgb(28, 31, 40));
    gradient_rect_rounded(p, rect, accent.gamma_multiply(0.35), Color32::from_rgb(20, 22, 29), radius);
    let c = rect.center();
    let r = rect.width() * 0.34;
    p.circle_filled(c, r, Color32::from_rgb(12, 13, 17));
    for k in 1..=5 {
        p.circle_stroke(c, r * (0.45 + k as f32 * 0.1), Stroke::new(1.0, Color32::from_white_alpha(14)));
    }
    p.circle_filled(c, r * 0.36, accent);
    p.circle_filled(c, r * 0.07, Color32::from_rgb(12, 13, 17));
    // a little marker so the spin is visible
    let a = if spinning { time as f32 * 2.0 } else { 0.0 };
    let m = c + vec2(a.cos(), a.sin()) * r * 0.22;
    p.circle_filled(m, r * 0.035, Color32::from_black_alpha(120));
}

fn gradient_rect_rounded(p: &egui::Painter, rect: Rect, top: Color32, bottom: Color32, radius: CornerRadius) {
    // Approximation: overlay a vertical gradient clipped inside the rounded rect.
    let clip = rect.shrink(radius.nw as f32 * 0.3);
    gradient_rect(&p.with_clip_rect(clip), clip, top, bottom);
}

fn paint_spectrum(p: &egui::Painter, rect: Rect, app: &App, accent: Color32) {
    let n = BARS as f32;
    let gap = 3.0;
    let bw = ((rect.width() - gap * (n - 1.0)) / n).max(1.0);
    for i in 0..BARS {
        let x = rect.left() + i as f32 * (bw + gap);
        let v = app.bars[i];
        let bh = (v * rect.height()).max(2.0);
        let t = i as f32 / n;
        let col = mix(accent, Color32::WHITE, 0.15 + 0.25 * (1.0 - t));
        let bar = Rect::from_min_max(Pos2::new(x, rect.bottom() - bh), Pos2::new(x + bw, rect.bottom()));
        p.rect_filled(bar, CornerRadius::same((bw / 2.0) as u8), col.gamma_multiply(0.55 + 0.45 * v));
        let py = rect.bottom() - (app.peaks[i] * rect.height()).max(2.0) - 3.0;
        if app.peaks[i] > 0.04 {
            p.rect_filled(
                Rect::from_min_size(Pos2::new(x, py), vec2(bw, 2.0)),
                1.0,
                Color32::from_white_alpha(130),
            );
        }
    }
}

fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t) as u8;
    Color32::from_rgb(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()))
}

// ───────────────────────────── playlist ─────────────────────────────

fn draw_playlist(app: &mut App, ui: &mut Ui, ctx: &egui::Context) {
    let accent = app.accent;
    let l = app.lang;
    if app.status.as_ref().map_or(false, |(_, t)| t.elapsed().as_secs_f32() > 3.0) {
        app.status = None;
    }
    if app.status.is_some() {
        ctx.request_repaint_after(Duration::from_millis(250));
    }

    card(ui, |ui| {
        let w = ui.available_width();

        // ── header: name + info
        let name = if app.playlist_name.is_empty() {
            tr(l, K::UntitledPlaylist).to_string()
        } else {
            app.playlist_name.clone()
        };
        let total: Duration = app.tracks.iter().map(|t| t.duration).sum();
        let (info, info_col) = match &app.status {
            Some((s, _)) => (s.clone(), accent),
            None => (format!("{} · {}", tracks_count(l, app.tracks.len()), fmt_time(total)), DIM),
        };
        let (hdr, _) = ui.allocate_exact_size(vec2(w, 30.0), Sense::hover());
        let info_w = text_width(ui, &info, 12.5).min(w * 0.55);
        scroll_text(
            ui,
            Rect::from_min_max(Pos2::new(hdr.right() - info_w, hdr.top() + 4.0), hdr.max),
            &info,
            FontId::proportional(12.5),
            info_col,
            false,
            false,
        );
        scroll_text(
            ui,
            Rect::from_min_max(hdr.min, Pos2::new(hdr.right() - info_w - 12.0, hdr.max.y)),
            &name,
            FontId::proportional(18.0),
            TEXT,
            false,
            true,
        );

        let show_menu = app.pl_menu;

        // ── toolbar
        if show_menu {
        let (bar, _) = ui.allocate_exact_size(vec2(w, 34.0), Sense::hover());
        let labels = [tr(l, K::New), tr(l, K::Open), tr(l, K::Save), tr(l, K::SaveAs)];
        match segmented(ui, "pl_ops", bar, &labels) {
            Some(0) => {
                app.new_playlist();
                app.status = Some((tr(l, K::StatusCreated).into(), std::time::Instant::now()));
            }
            Some(1) => {
                let mut dlg = rfd::FileDialog::new().add_filter(tr(l, K::DialogPlaylist), &["m3u8", "m3u"]);
                if let Some(d) = crate::library::dir().filter(|d| d.exists()) {
                    dlg = dlg.set_directory(d);
                }
                if let Some(path) = dlg.pick_file()
                {
                    app.open_playlist(ctx, path);
                }
            }
            Some(2) => app.save_to_library(),
            Some(3) => save_playlist_as(app),
            _ => {}
        }
        ui.add_space(10.0);
        }
        divider(ui);
        ui.add_space(4.0);

        // ── track list
        let footer_h = if show_menu { 34.0 + 8.0 + 1.0 + 8.0 + 3.0 * ui.spacing().item_spacing.y } else { 0.0 };
        let list_h = (ui.available_height() - footer_h).max(60.0);
        let row_h = 52.0;
        let mut to_play = None;
        let mut to_remove = None;
        let mut to_info: Option<usize> = None;
        let playing = app.is_playing();
        let t = ui.input(|i| i.time);
        let (mut want_files, mut want_dir) = (false, false);

        egui::ScrollArea::vertical()
            .max_height(list_h)
            .auto_shrink([false, false])
            .show_rows(ui, row_h, app.tracks.len(), |ui, range| {
                ui.spacing_mut().item_spacing.y = 0.0;
                let rw = ui.available_width();
                for i in range {
                    let tr_ = &app.tracks[i];
                    let (rect, resp) = ui.allocate_exact_size(vec2(rw, row_h), Sense::click());
                    let is_cur = app.current == Some(i);
                    let body = rect.shrink2(vec2(0.0, 2.0));
                    let p = ui.painter();
                    if is_cur {
                        p.rect_filled(body, CornerRadius::same(12), accent.gamma_multiply(0.16));
                        p.rect_filled(
                            Rect::from_min_size(Pos2::new(body.left() + 3.0, body.top() + 12.0), vec2(3.0, body.height() - 24.0)),
                            CornerRadius::same(2),
                            accent,
                        );
                    } else if resp.hovered() {
                        p.rect_filled(body, CornerRadius::same(12), Color32::from_white_alpha(9));
                    }
                    let ix = rect.left() + 26.0;
                    if is_cur {
                        for k in 0..3 {
                            let ph = if playing { ((t * 6.0 + k as f64 * 1.7).sin() * 0.5 + 0.5) as f32 } else { 0.4 };
                            let bh = 4.0 + ph * 10.0;
                            let bx = ix - 7.0 + k as f32 * 6.0;
                            p.rect_filled(
                                Rect::from_min_max(
                                    Pos2::new(bx, rect.center().y + 7.0 - bh),
                                    Pos2::new(bx + 3.5, rect.center().y + 7.0),
                                ),
                                1.5,
                                accent,
                            );
                        }
                    } else {
                        p.text(
                            Pos2::new(ix, rect.center().y),
                            Align2::CENTER_CENTER,
                            format!("{}", i + 1),
                            FontId::monospace(12.0),
                            DIM,
                        );
                    }
                    let left = rect.left() + 52.0;
                    let right = rect.right() - 82.0;
                    let has_artist = !tr_.artist.is_empty();
                    let ty = if has_artist { rect.center().y - 9.0 } else { rect.center().y };
                    let active = resp.hovered() || is_cur;
                    scroll_text(
                        ui,
                        Rect::from_min_max(Pos2::new(left, ty - 10.0), Pos2::new(right, ty + 10.0)),
                        &tr_.title,
                        FontId::proportional(14.5),
                        if is_cur { TEXT } else { Color32::from_rgb(214, 218, 228) },
                        false,
                        active,
                    );
                    if has_artist {
                        scroll_text(
                            ui,
                            Rect::from_min_max(
                                Pos2::new(left, rect.center().y + 10.0 - 8.0),
                                Pos2::new(right, rect.center().y + 10.0 + 8.0),
                            ),
                            &tr_.artist,
                            FontId::proportional(12.0),
                            DIM,
                            false,
                            active,
                        );
                    }
                    let p = ui.painter();
                    let x_rect = Rect::from_center_size(Pos2::new(rect.right() - 22.0, rect.center().y), vec2(28.0, 28.0));
                    let over_x = resp.hover_pos().map_or(false, |pos| x_rect.contains(pos));
                    let i_rect = Rect::from_center_size(Pos2::new(rect.right() - 54.0, rect.center().y), vec2(28.0, 28.0));
                    let over_i = resp.hover_pos().map_or(false, |pos| i_rect.contains(pos));
                    if resp.hovered() {
                        if over_i {
                            p.circle_filled(i_rect.center(), 14.0, Color32::from_white_alpha(20));
                        }
                        let ic = if over_i { TEXT } else { DIM };
                        p.circle_stroke(i_rect.center(), 8.0, Stroke::new(1.4, ic));
                        p.text(i_rect.center(), Align2::CENTER_CENTER, "i", FontId::proportional(11.5), ic);
                        if over_x {
                            p.circle_filled(x_rect.center(), 14.0, Color32::from_white_alpha(20));
                        }
                        paint_icon(p, Icon::Close, x_rect.center(), 6.0, if over_x { TEXT } else { DIM });
                    } else {
                        p.text(
                            Pos2::new(rect.right() - 12.0, rect.center().y),
                            Align2::RIGHT_CENTER,
                            fmt_time(tr_.duration),
                            FontId::monospace(12.0),
                            DIM,
                        );
                    }
                    if resp.clicked() {
                        match resp.interact_pointer_pos() {
                            Some(pos) if x_rect.contains(pos) => to_remove = Some(i),
                            Some(pos) if i_rect.contains(pos) => to_info = Some(i),
                            _ => to_play = Some(i),
                        }
                    }
                    resp.context_menu(|ui| {
                        if ui.button(tr(l, K::CtxPlay)).clicked() {
                            to_play = Some(i);
                            ui.close();
                        }
                        if ui.button(tr(l, K::Info)).clicked() {
                            to_info = Some(i);
                            ui.close();
                        }
                        if ui.button(tr(l, K::CtxRemove)).clicked() {
                            to_remove = Some(i);
                            ui.close();
                        }
                    });
                }
                if app.tracks.is_empty() {
                    ui.add_space(34.0);
                    ui.vertical_centered(|ui| {
                        ui.label(egui::RichText::new(tr(l, K::EmptyHint)).color(DIM).size(13.5));
                    });
                    ui.add_space(14.0);
                    let (br, _) = ui.allocate_exact_size(vec2(rw, 34.0), Sense::hover());
                    let bw = ((rw - 8.0) / 2.0).min(150.0);
                    let x0 = br.center().x - bw - 4.0;
                    let r1 = Rect::from_min_size(Pos2::new(x0, br.top()), vec2(bw, 34.0));
                    let r2 = Rect::from_min_size(Pos2::new(x0 + bw + 8.0, br.top()), vec2(bw, 34.0));
                    if primary_button(ui, "empty_files", r1, tr(l, K::AddFiles), accent).clicked() {
                        want_files = true;
                    }
                    if ghost_button(ui, "empty_dir", r2, tr(l, K::AddFolder)).clicked() {
                        want_dir = true;
                    }
                }
            });

        if want_files {
            pick_files_dialog(app, ctx);
        }
        if want_dir {
            pick_folder_dialog(app, ctx);
        }
        if let Some(i) = to_info {
            app.open_info(i);
        }
        if let Some(i) = to_remove {
            app.remove(i);
        }
        if let Some(i) = to_play {
            app.play_index(ctx, i);
        }

        // ── footer
        if show_menu {
        ui.add_space(8.0);
        divider(ui);
        ui.add_space(8.0);
        let (f, _) = ui.allocate_exact_size(vec2(w, 34.0), Sense::hover());
        let gap = 8.0;
        let w1 = (w - 2.0 * gap) * 0.38;
        let w2 = (w - 2.0 * gap) * 0.32;
        let w3 = w - 2.0 * gap - w1 - w2;
        let r1 = Rect::from_min_size(f.min, vec2(w1, 34.0));
        let r2 = Rect::from_min_size(Pos2::new(f.left() + w1 + gap, f.top()), vec2(w2, 34.0));
        let r3 = Rect::from_min_size(Pos2::new(f.left() + w1 + w2 + 2.0 * gap, f.top()), vec2(w3, 34.0));
        if primary_button(ui, "add_files", r1, tr(l, K::AddFiles), accent).clicked() {
            pick_files_dialog(app, ctx);
        }
        if ghost_button(ui, "add_dir", r2, tr(l, K::AddFolder)).clicked() {
            pick_folder_dialog(app, ctx);
        }
        if ghost_button(ui, "clear", r3, tr(l, K::Clear)).clicked() {
            app.clear();
        }
        }
    });
}

fn pick_files_dialog(app: &mut App, ctx: &egui::Context) {
    if let Some(files) = rfd::FileDialog::new()
        .add_filter(tr(app.lang, K::DialogAudio), crate::meta::EXTENSIONS)
        .pick_files()
    {
        let was_empty = app.tracks.is_empty();
        app.add_paths(&files);
        if was_empty && !app.tracks.is_empty() {
            app.play_index(ctx, 0);
        }
    }
}

fn pick_folder_dialog(app: &mut App, ctx: &egui::Context) {
    if let Some(dir) = rfd::FileDialog::new().pick_folder() {
        let was_empty = app.tracks.is_empty();
        app.add_paths(&[dir]);
        if was_empty && !app.tracks.is_empty() {
            app.play_index(ctx, 0);
        }
    }
}

fn save_playlist_as(app: &mut App) {
    let suggested = if app.playlist_name.is_empty() { "playlist".to_string() } else { app.playlist_name.clone() };
    let mut dlg = rfd::FileDialog::new()
        .add_filter("m3u8", &["m3u8", "m3u"])
        .set_file_name(format!("{suggested}.m3u8"));
    if let Some(d) = crate::library::ensure_dir() {
        dlg = dlg.set_directory(d);
    }
    if let Some(path) = dlg.save_file() {
        app.save_playlist_to(path);
    }
}

// ───────────────────────────── track information ─────────────────────────────

fn draw_info(app: &mut App, ui: &mut Ui) {
    let l = app.lang;
    let mut close = false;
    card(ui, |ui| {
        let w = ui.available_width();
        let (hdr, _) = ui.allocate_exact_size(vec2(w, 34.0), Sense::hover());
        let bw = 96.0;
        let nb = Rect::from_min_size(Pos2::new(hdr.right() - bw, hdr.top()), vec2(bw, 32.0));
        scroll_text(
            ui,
            Rect::from_min_max(hdr.min, Pos2::new(nb.left() - 10.0, hdr.max.y)),
            tr(l, K::Info),
            FontId::proportional(18.0),
            TEXT,
            false,
            true,
        );
        if ghost_button(ui, "info_close", nb, tr(l, K::Close)).clicked() {
            close = true;
        }
        ui.add_space(6.0);
        divider(ui);
        ui.add_space(6.0);
        if let Some((_, rows)) = &app.info {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                ui.set_width(ui.available_width());
                let full = ui.available_width();
                let lw = (full * 0.36).clamp(96.0, 150.0);
                for (k, v) in rows {
                    ui.add_space(9.0);
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        ui.allocate_ui(vec2(lw, 16.0), |ui| {
                            ui.set_width(lw);
                            ui.add(egui::Label::new(egui::RichText::new(tr(l, *k)).size(12.5).color(DIM)).wrap());
                        });
                        ui.allocate_ui(vec2(full - lw - 8.0, 16.0), |ui| {
                            ui.set_width(full - lw - 8.0);
                            ui.add(egui::Label::new(egui::RichText::new(v).size(13.5).color(TEXT)).wrap());
                        });
                    });
                }
                ui.add_space(8.0);
            });
        }
    });
    if close {
        app.view = View::Playlist;
    }
}

// ───────────────────────────── playlist library ─────────────────────────────

fn draw_library(app: &mut App, ui: &mut Ui, ctx: &egui::Context) {
    let accent = app.accent;
    let l = app.lang;
    let mut open: Option<PathBuf> = None;
    let mut ask_delete: Option<PathBuf> = None;
    let mut do_delete: Option<PathBuf> = None;
    let mut cancel = false;
    let mut create = false;

    card(ui, |ui| {
        let w = ui.available_width();
        let (hdr, _) = ui.allocate_exact_size(vec2(w, 34.0), Sense::hover());
        let bw = 96.0;
        ui.painter().text(
            hdr.left_center(),
            Align2::LEFT_CENTER,
            tr(l, K::Library),
            FontId::proportional(18.0),
            TEXT,
        );
        let nb = Rect::from_min_size(Pos2::new(hdr.right() - bw, hdr.top()), vec2(bw, 32.0));
        if ghost_button(ui, "lib_new", nb, &format!("＋ {}", tr(l, K::New))).clicked() {
            create = true;
        }
        ui.add_space(6.0);
        divider(ui);
        ui.add_space(4.0);

        if app.library.is_empty() {
            ui.add_space(40.0);
            ui.vertical_centered(|ui| {
                ui.label(egui::RichText::new(tr(l, K::LibraryEmpty)).color(DIM).size(13.5));
            });
            return;
        }
        let row_h = 58.0;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show_rows(
            ui,
            row_h,
            app.library.len(),
            |ui, range| {
                ui.spacing_mut().item_spacing.y = 0.0;
                let rw = ui.available_width();
                for i in range {
                    let e = &app.library[i];
                    let (rect, resp) = ui.allocate_exact_size(vec2(rw, row_h), Sense::click());
                    let body = rect.shrink2(vec2(0.0, 2.0));
                    let is_cur = app.playlist_path.as_deref() == Some(e.path.as_path());
                    let confirming = app.lib_confirm.as_deref() == Some(e.path.as_path());
                    let p = ui.painter();
                    if is_cur {
                        p.rect_filled(body, CornerRadius::same(12), accent.gamma_multiply(0.16));
                    } else if resp.hovered() {
                        p.rect_filled(body, CornerRadius::same(12), Color32::from_white_alpha(10));
                    }
                    // cover-like tile
                    let tile = Rect::from_min_size(Pos2::new(body.left() + 10.0, body.center().y - 18.0), vec2(36.0, 36.0));
                    p.rect_filled(tile, CornerRadius::same(9), accent.gamma_multiply(0.28));
                    paint_icon(p, Icon::List, tile.center(), 9.0, accent);

                    let tx = tile.right() + 12.0;
                    if confirming {
                        let (yes, no) = (
                            Rect::from_min_size(Pos2::new(body.right() - 8.0 - 84.0 - 6.0 - 84.0, body.center().y - 15.0), vec2(84.0, 30.0)),
                            Rect::from_min_size(Pos2::new(body.right() - 8.0 - 84.0, body.center().y - 15.0), vec2(84.0, 30.0)),
                        );
                        scroll_text(
                            ui,
                            Rect::from_min_max(Pos2::new(tx, body.top()), Pos2::new(yes.left() - 8.0, body.bottom())),
                            &format!("{} «{}»", tr(l, K::DeleteQ), e.name),
                            FontId::proportional(13.5),
                            TEXT,
                            false,
                            false,
                        );
                        if primary_button(ui, &format!("del_yes{i}"), yes, tr(l, K::Delete), Color32::from_rgb(220, 80, 80)).clicked() {
                            do_delete = Some(e.path.clone());
                        }
                        if ghost_button(ui, &format!("del_no{i}"), no, tr(l, K::Cancel)).clicked() {
                            cancel = true;
                        }
                        continue;
                    }
                    // trash button (only on hover / current)
                    let trash = Rect::from_center_size(Pos2::new(body.right() - 24.0, body.center().y), vec2(30.0, 30.0));
                    let tr_resp = ui.interact(trash, ui.scope_id().with(("trash", i)), Sense::click());
                    let name_right = body.right() - 44.0;
                    scroll_text(
                        ui,
                        Rect::from_min_max(Pos2::new(tx, body.top() + 8.0), Pos2::new(name_right, body.top() + 31.0)),
                        &e.name,
                        FontId::proportional(15.0),
                        TEXT,
                        false,
                        resp.hovered() || is_cur,
                    );
                    ui.painter().text(
                        Pos2::new(tx, body.top() + 41.0),
                        Align2::LEFT_CENTER,
                        tracks_count(l, e.count),
                        FontId::proportional(12.0),
                        DIM,
                    );
                    if resp.hovered() || tr_resp.hovered() {
                        let col = if tr_resp.hovered() { Color32::from_rgb(255, 120, 120) } else { DIM };
                        let c = trash.center();
                        let st = Stroke::new(1.6, col);
                        let pp = ui.painter();
                        pp.line_segment([c + vec2(-6.0, -4.0), c + vec2(6.0, -4.0)], st);
                        pp.line_segment([c + vec2(-2.5, -6.5), c + vec2(2.5, -6.5)], st);
                        pp.rect_stroke(Rect::from_min_max(c + vec2(-4.5, -3.0), c + vec2(4.5, 7.0)), 2.0, st, StrokeKind::Inside);
                    }
                    if tr_resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        ask_delete = Some(e.path.clone());
                    } else if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        open = Some(e.path.clone());
                    }
                }
            },
        );
    });

    if create {
        app.new_playlist();
        app.view = View::Playlist;
        app.status = Some((tr(l, K::StatusCreated).into(), std::time::Instant::now()));
    }
    if let Some(p) = ask_delete {
        app.lib_confirm = Some(p);
    }
    if cancel {
        app.lib_confirm = None;
    }
    if let Some(p) = do_delete {
        crate::library::delete(&p);
        if app.playlist_path.as_ref() == Some(&p) {
            app.playlist_path = None;
        }
        app.lib_confirm = None;
        app.refresh_library();
    }
    if let Some(p) = open {
        app.play_library(ctx, p);
    }
}

// ───────────────────────────── equaliser ─────────────────────────────

fn draw_eq(app: &mut App, ui: &mut Ui) {
    let accent = app.accent;
    let w = ui.available_width();
    let mut changed = false;

    ui.add_space(2.0);
    ui.horizontal(|ui| {
        let on_label = if app.eq_on { tr(app.lang, K::EqOn) } else { tr(app.lang, K::EqOff) };
        let (r, _) = ui.allocate_exact_size(vec2(text_width(ui, on_label, 13.5) + 36.0, 28.0), Sense::hover());
        if pill_button(ui, "eq_on", r, on_label, app.eq_on, accent).clicked() {
            app.eq_on = !app.eq_on;
            changed = true;
        }
        egui::ComboBox::from_id_salt("preset")
            .selected_text(format!("{}: {}", tr(app.lang, K::Preset), PRESETS[app.eq_preset].0))
            .width(180.0)
            .show_ui(ui, |ui| {
                for (i, (name, gains)) in PRESETS.iter().enumerate() {
                    if ui.selectable_label(app.eq_preset == i, *name).clicked() {
                        app.eq_preset = i;
                        app.eq_gains = *gains;
                        changed = true;
                    }
                }
            });
    });

    let cols = EQ_BANDS + 1;
    let col_w = w / cols as f32;
    let avail = ui.available_height();
    let slider_h = (avail - 56.0).clamp(90.0, 230.0);
    let (area, _) = ui.allocate_exact_size(vec2(w, slider_h + 40.0), Sense::hover());
    let top = area.top() + 18.0;

    let col_x = |i: usize| area.left() + col_w * (i as f32 + 0.5);
    let mut knob_pts = Vec::with_capacity(EQ_BANDS);

    // dB scale lines
    for db in [-12.0f32, 0.0, 12.0] {
        let y = top + slider_h * (0.5 - db / 24.0);
        ui.painter().line_segment(
            [Pos2::new(area.left(), y), Pos2::new(area.right(), y)],
            Stroke::new(1.0, Color32::from_white_alpha(if db == 0.0 { 20 } else { 9 })),
        );
    }

    // preamp (column 0) + 10 bands
    {
        let rect = Rect::from_min_size(Pos2::new(col_x(0) - 12.0, top), vec2(24.0, slider_h));
        let mut v = app.preamp;
        if v_slider(ui, "pre", rect, &mut v, accent) {
            app.preamp = v;
            changed = true;
        }
        let p = ui.painter();
        p.text(Pos2::new(col_x(0), area.top() + 6.0), Align2::CENTER_CENTER, format!("{:+.0}", app.preamp), FontId::monospace(10.5), DIM);
        p.text(Pos2::new(col_x(0), top + slider_h + 14.0), Align2::CENTER_CENTER, "PRE", FontId::proportional(11.0), DIM);
    }
    for b in 0..EQ_BANDS {
        let rect = Rect::from_min_size(Pos2::new(col_x(b + 1) - 12.0, top), vec2(24.0, slider_h));
        let mut v = app.eq_gains[b];
        if v_slider(ui, &format!("eq{b}"), rect, &mut v, accent) {
            app.eq_gains[b] = v;
            app.eq_preset = PRESETS
                .iter()
                .position(|(_, g)| *g == app.eq_gains)
                .unwrap_or(0);
            changed = true;
        }
        let y = top + slider_h * (0.5 - app.eq_gains[b] / 24.0);
        knob_pts.push(Pos2::new(col_x(b + 1), y));
        let f = EQ_FREQS[b];
        let lbl = if f >= 1000.0 { format!("{}k", (f / 1000.0) as u32) } else { format!("{}", f as u32) };
        let p = ui.painter();
        p.text(Pos2::new(col_x(b + 1), area.top() + 6.0), Align2::CENTER_CENTER, format!("{:+.0}", app.eq_gains[b]), FontId::monospace(10.5), DIM);
        p.text(Pos2::new(col_x(b + 1), top + slider_h + 14.0), Align2::CENTER_CENTER, lbl, FontId::proportional(11.0), DIM);
    }
    ui.painter()
        .add(Shape::line(knob_pts, Stroke::new(1.5, accent.gamma_multiply(0.55))));

    if changed {
        app.apply_eq();
    }
}
