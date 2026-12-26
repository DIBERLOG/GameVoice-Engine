//! Native GameVoice workspace. Only presentation preferences live in ui.local.json.
use super::{audio, dialog, installed, tts, Activity, App, Game, DEFAULT, MTA};
use eframe::egui::{self, Color32 as C, RichText, Stroke};
use serde::{Deserialize, Serialize};
use std::{io::Write, path::Path, sync::atomic::Ordering};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum Page {
    #[default]
    Session,
    Games,
    Voices,
    History,
    Settings,
    Diagnostics,
}
impl Page {
    const ALL: [Self; 6] = [
        Self::Session,
        Self::Games,
        Self::Voices,
        Self::History,
        Self::Settings,
        Self::Diagnostics,
    ];
    fn name(self) -> &'static str {
        match self {
            Self::Session => "Сеанс",
            Self::Games => "Игры",
            Self::Voices => "Голоса",
            Self::History => "История",
            Self::Settings => "Настройки",
            Self::Diagnostics => "Диагностика",
        }
    }
    fn intro(self) -> &'static str {
        match self {
            Self::Session => "Игра, звук и последний распознанный диалог.",
            Self::Games => "Выбери игру и настрой область субтитров.",
            Self::Voices => "Закрепи голос за персонажем в выбранной игре.",
            Self::History => "Последние 120 событий с момента запуска. Новые записи наверху.",
            Self::Settings => "Устройство воспроизведения и внешний вид приложения.",
            Self::Diagnostics => "Время обработки реплик и состояние движка.",
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct UiPrefs {
    light: bool,
    pub(crate) reduced_motion: bool,
    #[serde(skip)]
    pub(super) page: Page,
    #[serde(skip)]
    exe_draft: String,
    #[serde(skip)]
    exe_source: String,
    #[serde(skip)]
    log_query: String,
    #[serde(skip)]
    confirm_clear: bool,
}
impl Default for UiPrefs {
    fn default() -> Self {
        Self {
            light: true,
            reduced_motion: false,
            page: Page::Session,
            exe_draft: String::new(),
            exe_source: String::new(),
            log_query: String::new(),
            confirm_clear: false,
        }
    }
}
impl UiPrefs {
    pub(super) fn load(root: &Path) -> Self {
        std::fs::read(root.join("ui.local.json"))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }
    pub(super) fn save(&self, root: &Path) -> Result<(), String> {
        let mut f = tempfile::NamedTempFile::new_in(root).map_err(|e| e.to_string())?;
        let data = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        f.write_all(&data).map_err(|e| e.to_string())?;
        f.flush().map_err(|e| e.to_string())?;
        f.persist(root.join("ui.local.json"))
            .map_err(|e| e.to_string())?;
        Ok(())
    }
}
#[derive(Clone, Copy)]
struct Ink {
    bg: C,
    rail: C,
    card: C,
    raised: C,
    line: C,
    text: C,
    dim: C,
    accent: C,
    tint: C,
    good: C,
    error: C,
}
impl Ink {
    fn new(light: bool) -> Self {
        let c = |v: u32| C::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8);
        let [bg, rail, card, raised, line, text, dim, accent, tint, good, error] = if light {
            [
                0xf3f4f7, 0xfdfdfe, 0xffffff, 0xf0f2f6, 0xdde1e8, 0x191d27, 0x596275, 0xa64015,
                0xffe9dc, 0x147456, 0xb12e36,
            ]
        } else {
            [
                0x101217, 0x161920, 0x1c2029, 0x262b36, 0x333a47, 0xf4f5f8, 0xadb6c6, 0xffa474,
                0x422c26, 0x72ddbe, 0xff9296,
            ]
        };
        Self {
            bg: c(bg),
            rail: c(rail),
            card: c(card),
            raised: c(raised),
            line: c(line),
            text: c(text),
            dim: c(dim),
            accent: c(accent),
            tint: c(tint),
            good: c(good),
            error: c(error),
        }
    }
}
const CORAL: C = C::from_rgb(255, 150, 94);
const STAGE: C = C::from_rgb(27, 31, 42);
const CLOUD: C = C::from_rgb(192, 200, 216);

fn semibold(size: f32) -> egui::FontId {
    egui::FontId::new(size, egui::FontFamily::Name("semibold".into()))
}

fn title(text: impl Into<String>, size: f32, color: C) -> RichText {
    RichText::new(text).font(semibold(size)).color(color)
}

// Use the Windows UI fonts when available. Keep egui's fallback glyphs in both families.
fn install_fonts(ctx: &egui::Context) {
    let mut defs = egui::FontDefinitions::default();
    let path =
        std::path::PathBuf::from(std::env::var_os("WINDIR").unwrap_or_default()).join("Fonts");
    let family = egui::FontFamily::Proportional;
    for (name, file, key) in [
        ("regular", "segoeui.ttf", family.clone()),
        ("semibold", "seguisb.ttf", semibold(14.).family),
    ] {
        let mut list = defs.families[&family].clone();
        if let Ok(bytes) = std::fs::read(path.join(file)) {
            defs.font_data
                .insert(name.into(), egui::FontData::from_owned(bytes).into());
            list.insert(0, name.into());
        }
        defs.families.insert(key, list);
    }
    ctx.set_fonts(defs);
}
pub(super) fn apply_theme(ctx: &egui::Context, prefs: &UiPrefs) {
    install_fonts(ctx);
    let p = Ink::new(prefs.light);
    let theme = if prefs.light {
        egui::Theme::Light
    } else {
        egui::Theme::Dark
    };
    ctx.set_theme(theme);
    let mut style = (*ctx.style()).clone();
    style.visuals = if prefs.light {
        egui::Visuals::light()
    } else {
        egui::Visuals::dark()
    };
    let v = &mut style.visuals;
    v.panel_fill = p.bg;
    v.window_fill = p.card;
    v.extreme_bg_color = p.raised;
    v.faint_bg_color = p.raised;
    v.code_bg_color = p.raised;
    v.hyperlink_color = p.accent;
    v.override_text_color = None;
    v.window_stroke = Stroke::new(1.0_f32, p.line);
    v.selection.bg_fill = p.tint;
    v.selection.stroke = Stroke::new(1.0_f32, p.accent);
    for (w, fill, fg) in [
        (&mut v.widgets.noninteractive, p.card, p.text),
        (&mut v.widgets.inactive, p.raised, p.text),
        (&mut v.widgets.hovered, p.tint, p.accent),
        (&mut v.widgets.active, p.tint, p.accent),
        (&mut v.widgets.open, p.raised, p.accent),
    ] {
        w.bg_fill = fill;
        w.weak_bg_fill = fill;
        w.bg_stroke = Stroke::new(1.0_f32, p.line);
        w.fg_stroke = Stroke::new(1.0_f32, fg);
        w.corner_radius = 8.into();
    }
    v.widgets.active.bg_stroke = Stroke::new(1.5_f32, p.accent);
    v.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, p.accent);
    style
        .text_styles
        .insert(egui::TextStyle::Body, egui::FontId::proportional(14.));
    style
        .text_styles
        .insert(egui::TextStyle::Button, semibold(14.));
    style
        .text_styles
        .insert(egui::TextStyle::Heading, semibold(18.));
    style.spacing.item_spacing = egui::vec2(8., 7.);
    style.spacing.button_padding = egui::vec2(11., 6.);
    style.spacing.interact_size.y = 32.;
    style.animation_time = if prefs.reduced_motion { 0. } else { 0.16 };
    ctx.set_style_of(theme, style);
}
fn dim(ui: &mut egui::Ui, p: Ink, s: impl AsRef<str>) {
    ui.label(RichText::new(s.as_ref()).size(13.).color(p.dim));
}
fn eyebrow(ui: &mut egui::Ui, p: Ink, s: &str) {
    ui.label(title(s, 11., p.dim).extra_letter_spacing(1.0));
}
fn heading(ui: &mut egui::Ui, p: Ink, s: &str) {
    ui.heading(title(s, 17., p.text));
}
fn card(ui: &mut egui::Ui, p: Ink, f: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new()
        .fill(p.card)
        .stroke(Stroke::new(1.0_f32, p.line))
        .shadow(egui::epaint::Shadow {
            offset: [0, 2],
            blur: 8,
            spread: 0,
            color: C::from_black_alpha(7),
        })
        .inner_margin(17)
        .corner_radius(15)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            f(ui);
        });
    ui.add_space(4.);
}
fn pill(ui: &mut egui::Ui, p: Ink, s: &str, active: bool) {
    egui::Frame::new()
        .fill(if active { p.tint } else { p.raised })
        .corner_radius(12)
        .inner_margin(egui::Margin::symmetric(8, 3))
        .show(ui, |ui| {
            ui.label(title(s, 12., if active { p.accent } else { p.dim }));
        });
}
fn output(app: &App) -> &str {
    if app.settings.output_device.trim().is_empty()
        || app.settings.output_device == "Системное устройство по умолчанию"
    {
        if app.system_output.trim().is_empty() {
            "Системное устройство"
        } else {
            &app.system_output
        }
    } else {
        &app.settings.output_device
    }
}

fn titlebar(app: &mut App, ctx: &egui::Context, p: Ink) {
    egui::TopBottomPanel::top("gv_title")
        .exact_height(44.)
        .frame(
            egui::Frame::new()
                .fill(p.rail)
                .inner_margin(egui::Margin::symmetric(8, 2)),
        )
        .show(ctx, |ui| {
            ui.horizontal_centered(|ui| {
                let (r, drag) = ui.allocate_exact_size(
                    egui::vec2((ui.available_width() - 140.).max(40.), 30.),
                    egui::Sense::click_and_drag(),
                );
                let center = egui::pos2(r.left() + 14., r.center().y);
                ui.painter().rect_filled(
                    egui::Rect::from_center_size(center, egui::vec2(24., 24.)),
                    7,
                    CORAL,
                );
                for (i, h) in [2., 4.5, 7., 3.5, 1.5].into_iter().enumerate() {
                    let x = center.x + (i as f32 - 2.) * 3.5;
                    ui.painter().line_segment(
                        [egui::pos2(x, center.y - h), egui::pos2(x, center.y + h)],
                        Stroke::new(2.0_f32, STAGE),
                    );
                }
                ui.painter().text(
                    egui::pos2(r.left() + 32., r.center().y),
                    egui::Align2::LEFT_CENTER,
                    "GameVoice Engine",
                    semibold(15.),
                    p.text,
                );
                let max = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
                if drag.double_clicked() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!max));
                } else if drag.drag_started() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                }
                for (glyph, label, act) in [
                    ("−", "Свернуть", 0),
                    (
                        "□",
                        if max {
                            "Восстановить размер"
                        } else {
                            "Развернуть"
                        },
                        1,
                    ),
                    ("×", "Закрыть", 2),
                ] {
                    let b = ui.add_sized(
                        [34., 26.],
                        egui::Button::new(RichText::new(glyph).size(17.)).frame(false),
                    );
                    b.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label)
                    });
                    if b.on_hover_text(label).clicked() {
                        match act {
                            0 => ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true)),
                            1 => ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!max)),
                            _ => {
                                app.closing = true;
                                if app.busy() {
                                    app.halt()
                                } else {
                                    ctx.send_viewport_cmd(egui::ViewportCommand::Close)
                                }
                            }
                        }
                    }
                }
            });
        });
}

fn nav_icon(ui: &egui::Ui, origin: egui::Pos2, page: Page, col: C) {
    let paint = ui.painter();
    let pt = |x: f32, y: f32| origin + egui::vec2(x, y);
    let st = Stroke::new(1.6_f32, col);
    let seg = |a: (f32, f32), b: (f32, f32)| {
        paint.line_segment([pt(a.0, a.1), pt(b.0, b.1)], st);
    };
    let circle = |x, y, r| {
        paint.circle_stroke(pt(x, y), r, st);
    };
    let rect = |a: (f32, f32), b: (f32, f32), cr: u8| {
        paint.rect_stroke(
            egui::Rect::from_two_pos(pt(a.0, a.1), pt(b.0, b.1)),
            cr,
            st,
            egui::StrokeKind::Inside,
        );
    };
    match page {
        Page::Session => {
            for (x, h) in [(1., 2.), (5., 5.), (9., 7.), (13., 4.), (17., 2.)] {
                seg((x, 9. - h), (x, 9. + h));
            }
        }
        Page::Games => {
            for (x, y) in [(1., 1.), (10., 1.), (1., 10.), (10., 10.)] {
                rect((x, y), (x + 7., y + 7.), 2);
            }
        }
        Page::Voices => {
            rect((6., 1.), (12., 11.), 3);
            seg((3., 7.), (3., 10.));
            seg((3., 10.), (6., 13.));
            seg((6., 13.), (12., 13.));
            seg((12., 13.), (15., 10.));
            seg((15., 10.), (15., 7.));
            seg((9., 13.), (9., 17.));
            seg((6., 17.), (12., 17.));
        }
        Page::History => {
            circle(9., 9., 7.5);
            seg((9., 5.), (9., 9.));
            seg((9., 9.), (12., 11.));
        }
        Page::Settings => {
            for (y, x) in [(4., 6.), (9., 12.), (14., 8.)] {
                seg((1., y), (x - 2., y));
                seg((x + 2., y), (17., y));
                circle(x, y, 2.);
            }
        }
        Page::Diagnostics => {
            seg((1., 15.), (17., 15.));
            for (x, h) in [(4., 5.), (9., 11.), (14., 8.)] {
                seg((x, 14.), (x, 14. - h));
            }
        }
    }
}
// Finite motion, only while the window has focus and motion is enabled.
fn motion_allowed(ctx: &egui::Context) -> bool {
    ctx.style().animation_time > 0.
        && ctx.input(|i| {
            i.viewport().focused.unwrap_or(false) && !i.viewport().minimized.unwrap_or(false)
        })
}
fn ease_out(x: f32) -> f32 {
    1. - (1. - x.clamp(0., 1.)).powi(3)
}
fn blend(a: C, b: C, t: f32) -> C {
    let v = a.to_array();
    let w = b.to_array();
    let t = t.clamp(0., 1.);
    let c = |i: usize| (v[i] as f32 + (w[i] as f32 - v[i] as f32) * t).round() as u8;
    C::from_rgba_premultiplied(c(0), c(1), c(2), c(3))
}
fn transition(ctx: &egui::Context, page: Page) -> f32 {
    let id = egui::Id::new("gv_page_transition");
    let now = ctx.input(|i| i.time);
    let allowed = motion_allowed(ctx);
    let (previous, start) = ctx.data_mut(|data| {
        let old = data.get_temp::<(Page, f64)>(id);
        let state = match old {
            Some((p, t)) if p == page => (p, t),
            Some(_) if allowed => (page, now),
            _ => (page, now - 1.),
        };
        data.insert_temp(id, state);
        state
    });
    let _ = previous;
    if !allowed {
        ctx.data_mut(|d| d.insert_temp(id, (page, now - 1.)));
        return 1.;
    }
    let raw = ((now - start) / 0.20).clamp(0., 1.) as f32;
    if raw < 1. {
        ctx.request_repaint_after(std::time::Duration::from_millis(16));
    }
    ease_out(raw)
}
fn primary_button(ui: &mut egui::Ui, label: &str, enabled: bool, stop: bool) -> egui::Response {
    let resp = ui.add_enabled(
        enabled,
        egui::Button::new("")
            .frame(false)
            .min_size(egui::vec2(178., 44.)),
    );
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, label));
    let hovered = enabled && (resp.hovered() || resp.has_focus());
    let pressed = enabled && resp.is_pointer_button_down_on();
    let hover = if motion_allowed(ui.ctx()) {
        ui.ctx()
            .animate_bool_with_time_and_easing(resp.id.with("hover"), hovered, 0.12, ease_out)
    } else {
        u8::from(hovered) as f32
    };
    let rect = resp.rect.shrink(if pressed { 1. } else { 0. });
    let fill = if enabled {
        blend(CORAL, C::WHITE, hover * 0.22)
    } else {
        CLOUD
    };
    let pen = ui.painter();
    pen.rect_filled(rect, 10, fill);
    let at = rect.left_center() + egui::vec2(23., 0.);
    if stop {
        pen.rect_filled(
            egui::Rect::from_center_size(at, egui::vec2(12., 12.)),
            2,
            STAGE,
        );
    } else {
        pen.add(egui::Shape::convex_polygon(
            vec![
                at + egui::vec2(-4., -7.),
                at + egui::vec2(7., 0.),
                at + egui::vec2(-4., 7.),
            ],
            STAGE,
            Stroke::NONE,
        ));
    }
    pen.text(
        rect.center() + egui::vec2(10., 0.),
        egui::Align2::CENTER_CENTER,
        label,
        semibold(15.),
        STAGE,
    );
    if resp.has_focus() {
        pen.rect_stroke(
            rect.expand(3.),
            12,
            Stroke::new(1.5_f32, C::WHITE),
            egui::StrokeKind::Inside,
        );
    }
    resp
}

fn nav_button(ui: &mut egui::Ui, which: Page, current: &mut Page, p: Ink, wide: bool) {
    let selected = *current == which;
    let resp = if wide {
        let resp = ui.add_sized(
            [ui.available_width(), 40.],
            egui::Button::new("").frame(false),
        );
        resp.widget_info(|| {
            egui::WidgetInfo::selected(
                egui::WidgetType::SelectableLabel,
                true,
                selected,
                which.name(),
            )
        });
        let hover = resp.hovered() || resp.has_focus();
        let t = if motion_allowed(ui.ctx()) {
            ui.ctx().animate_bool_with_time_and_easing(
                resp.id.with("nav-hover"),
                hover,
                0.14,
                ease_out,
            )
        } else {
            u8::from(hover) as f32
        };
        let rect = resp.rect;
        if selected {
            ui.painter().rect_filled(rect, 9, p.tint);
            ui.painter().rect_filled(
                egui::Rect::from_center_size(
                    rect.left_center() + egui::vec2(2., 0.),
                    egui::vec2(3., 18.),
                ),
                2,
                p.accent,
            );
        } else if t > 0. {
            ui.painter()
                .rect_filled(rect, 9, blend(p.rail, p.raised, t));
        }
        if resp.has_focus() {
            ui.painter().rect_stroke(
                rect,
                9,
                Stroke::new(1.5_f32, p.accent),
                egui::StrokeKind::Inside,
            );
        }
        let col = if selected { p.accent } else { p.text };
        nav_icon(
            ui,
            rect.left_center() + egui::vec2(13., -9.),
            which,
            if selected || hover { col } else { p.dim },
        );
        ui.painter().text(
            rect.left_center() + egui::vec2(43., 0.),
            egui::Align2::LEFT_CENTER,
            which.name(),
            if selected {
                semibold(15.)
            } else {
                egui::FontId::proportional(15.)
            },
            col,
        );
        resp
    } else {
        ui.selectable_label(
            selected,
            title(which.name(), 13., if selected { p.accent } else { p.text }),
        )
    };
    if resp.clicked() {
        *current = which;
    }
}

fn save_theme(app: &mut App, ctx: &egui::Context) {
    apply_theme(ctx, &app.ui_prefs);
    if let Err(e) = app.ui_prefs.save(&app.root) {
        app.status = format!("Не удалось сохранить оформление: {e}");
        app.logs.push(app.status.clone());
    }
}

fn sidebar(app: &mut App, ctx: &egui::Context, p: Ink) {
    if ctx.content_rect().width() < 790. {
        egui::TopBottomPanel::top("gv_tabs")
            .frame(egui::Frame::new().fill(p.rail).inner_margin(6))
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.;
                    ui.spacing_mut().button_padding.x = 8.;
                    for page in Page::ALL {
                        nav_button(ui, page, &mut app.ui_prefs.page, p, false);
                    }
                });
            });
        return;
    }
    let width = if ctx.content_rect().width() < 960. {
        164.
    } else {
        190.
    };
    egui::SidePanel::left("gv_nav")
        .exact_width(width)
        .resizable(false)
        .frame(egui::Frame::new().fill(p.rail).inner_margin(12))
        .show(ctx, |ui| {
            ui.add_space(8.);
            for (i, page) in Page::ALL.into_iter().enumerate() {
                if i == 0 || i == 4 {
                    if i == 4 {
                        ui.add_space(10.);
                    }
                    ui.horizontal(|ui| {
                        ui.add_space(12.);
                        eyebrow(
                            ui,
                            p,
                            if i == 0 {
                                "СТУДИЯ"
                            } else {
                                "СИСТЕМА"
                            },
                        );
                    });
                }
                nav_button(ui, page, &mut app.ui_prefs.page, p, true);
            }
            if ui.available_height() > 71. {
                ui.with_layout(egui::Layout::bottom_up(egui::Align::Center), |ui| {
                    dim(ui, p, concat!("GameVoice  v", env!("CARGO_PKG_VERSION")));
                    let switch = if app.ui_prefs.light {
                        "Тёмная тема"
                    } else {
                        "Светлая тема"
                    };
                    if ui
                        .add_sized([ui.available_width(), 34.], egui::Button::new(switch))
                        .clicked()
                    {
                        app.ui_prefs.light = !app.ui_prefs.light;
                        save_theme(app, ctx);
                    }
                });
            }
        });
}

fn statusbar(app: &mut App, ctx: &egui::Context, p: Ink) {
    egui::TopBottomPanel::bottom("gv_status")
        .exact_height(45.)
        .frame(
            egui::Frame::new()
                .fill(p.rail)
                .inner_margin(egui::Margin::symmetric(16, 5)),
        )
        .show(ctx, |ui| {
            ui.horizontal_centered(|ui| {
                let stopping = app.busy() && app.stop.load(Ordering::Acquire);
                let needs_stop = app.busy()
                    && (app.ui_prefs.page != Page::Session || app.activity != Activity::Dubbing);
                let color = if app.failure.is_some() {
                    p.error
                } else if app.busy() {
                    p.good
                } else {
                    p.dim
                };
                let (dot, _) = ui.allocate_exact_size(egui::vec2(10., 14.), egui::Sense::hover());
                ui.painter().circle_filled(dot.center(), 4., color);
                let status = if stopping && app.failure.is_none() {
                    "Останавливаю…".to_owned()
                } else if app.phase.is_empty() || app.status == app.phase {
                    app.status.clone()
                } else {
                    format!("{}   ·   {}", app.status, app.phase)
                };
                let width = (ui.available_width() - if needs_stop { 118. } else { 0. }).max(60.);
                ui.allocate_ui_with_layout(
                    egui::vec2(width, 30.),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.set_width(width);
                        ui.add(
                            egui::Label::new(RichText::new(&status).size(13.).color(p.text))
                                .truncate(),
                        )
                        .on_hover_text(&status);
                    },
                );
                if needs_stop
                    && ui
                        .add_enabled(
                            !stopping,
                            egui::Button::new(if app.activity == Activity::Dubbing {
                                "Стоп"
                            } else {
                                "Отменить"
                            }),
                        )
                        .clicked()
                {
                    app.halt();
                }
            });
        });
}

fn output_button(ui: &mut egui::Ui, app: &mut App, p: Ink) {
    let device = output(app);
    let w = ui.available_width().min(315.);
    let r = ui.add_sized([w, 36.], egui::Button::new("").frame(false));
    r.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::WidgetType::Button,
            true,
            format!("Аудиовыход: {device}"),
        )
    });
    let rect = r.rect;
    let paint = ui.painter();
    paint.rect_filled(rect, 9, p.card);
    paint.rect_stroke(
        rect,
        9,
        Stroke::new(
            1.0_f32,
            if r.hovered() || r.has_focus() {
                p.accent
            } else {
                p.line
            },
        ),
        egui::StrokeKind::Inside,
    );
    let at = rect.left_center() + egui::vec2(20., 0.);
    let line = Stroke::new(1.6_f32, p.dim);
    let arc = (0..=16)
        .map(|i| {
            let a = std::f32::consts::PI * i as f32 / 16.;
            at + egui::vec2(-a.cos() * 7., -a.sin() * 7.)
        })
        .collect();
    paint.add(egui::Shape::line(arc, line));
    for d in [-1., 1.] {
        paint.rect_stroke(
            egui::Rect::from_center_size(at + egui::vec2(d * 5.5, 3.), egui::vec2(4.5, 7.)),
            2,
            line,
            egui::StrokeKind::Inside,
        );
    }
    let mut job = egui::text::LayoutJob::simple_singleline(
        device.into(),
        egui::FontId::proportional(13.),
        p.text,
    );
    job.wrap = egui::text::TextWrapping::truncate_at_width((w - 65.).max(1.));
    let label = ui.fonts_mut(|f| f.layout_job(job));
    let right = rect.right_center() - egui::vec2(15., 0.);
    let start = at + egui::vec2(17., -label.size().y / 2.);
    let clip = egui::Rect::from_min_max(
        egui::pos2(start.x, rect.top()),
        rect.right_bottom() - egui::vec2(27., 0.),
    );
    paint.with_clip_rect(clip).galley(start, label, p.text);
    for dy in [-4., 4.] {
        paint.line_segment(
            [right + egui::vec2(-2., dy), right + egui::vec2(2., 0.)],
            line,
        );
    }
    if r.on_hover_text(format!("Выбрать аудиовыход · {device}"))
        .clicked()
    {
        app.ui_prefs.page = Page::Settings;
    }
}

pub(super) fn show(app: &mut App, ctx: &egui::Context) {
    let p = Ink::new(app.ui_prefs.light);
    titlebar(app, ctx, p);
    sidebar(app, ctx, p);
    statusbar(app, ctx, p);
    let page = app.ui_prefs.page;
    let progress = transition(ctx, page);
    let pad = if ctx.content_rect().width() < 960. {
        14
    } else {
        22
    };
    egui::CentralPanel::default()
        .frame(
            egui::Frame::new()
                .fill(p.bg)
                .inner_margin(egui::Margin::symmetric(pad, 14)),
        )
        .show(ctx, |ui| {
            egui::ScrollArea::vertical()
                .id_salt(("workspace", page as u8))
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.multiply_opacity(0.30 + 0.70 * progress);
                    ui.add_space((1. - progress) * 8.);
                    ui.horizontal(|ui| {
                        ui.heading(title(
                            if page == Page::Session {
                                "Сеанс озвучки"
                            } else {
                                page.name()
                            },
                            if ui.available_width() < 670. {
                                24.
                            } else {
                                29.
                            },
                            p.text,
                        ));
                        if page == Page::Session {
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| output_button(ui, app, p),
                            );
                        }
                    });
                    if page != Page::Session {
                        dim(ui, p, page.intro());
                    }
                    ui.add_space(4.);
                    if let Some(e) = &app.profile_error {
                        ui.colored_label(p.error, format!("Профиль не сохранён. {e}"));
                        if ui.button("Повторить сохранение").clicked() {
                            app.persist();
                        }
                    }
                    if let Some(e) = &app.failure {
                        ui.colored_label(p.error, e);
                    }
                    match page {
                        Page::Session => session(ui, app, p),
                        Page::Games => games(ui, app, p),
                        Page::Voices => voices(ui, app, p),
                        Page::History => history(ui, app, p),
                        Page::Settings => settings(ui, app, p),
                        Page::Diagnostics => diagnostics(ui, app, p),
                    }
                });
        });
    if app.ui_prefs.page != page {
        ctx.request_repaint();
    }
}
fn waveform(ui: &mut egui::Ui, p: Ink, animate: bool) {
    let (r, resp) = ui.allocate_exact_size(egui::vec2(86., 20.), egui::Sense::hover());
    let t = if animate {
        ui.ctx().input(|i| i.time) as f32
    } else {
        0.
    };
    for i in 0..15 {
        let x = r.left() + 4. + i as f32 * 5.5;
        let h = 2.
            + (0.6 + (t * 3. + i as f32 * 0.52).sin() * 0.4)
                * (2. + (i as f32 * 1.72).cos().abs() * 5.);
        ui.painter().line_segment(
            [
                egui::pos2(x, r.center().y - h),
                egui::pos2(x, r.center().y + h),
            ],
            Stroke::new(2.0_f32, p.accent),
        );
    }
    resp.on_hover_text("Индикатор воспроизведения, не измеритель громкости");
}
// Each column gets a bounded width before its content is measured. In particular a long
// Windows device name or process title must wrap rather than push the artwork off screen.
fn split_row(
    ui: &mut egui::Ui,
    portion: f32,
    left: impl FnOnce(&mut egui::Ui),
    right: impl FnOnce(&mut egui::Ui),
) {
    let width = (ui.available_width() - ui.spacing().item_spacing.x).max(0.);
    let a = (width * portion).floor();
    ui.horizontal_top(|ui| {
        let layout = egui::Layout::top_down(egui::Align::Min);
        ui.allocate_ui_with_layout(egui::vec2(a, 0.), layout, |ui| {
            ui.set_width(a);
            left(ui);
        });
        let b = width - a;
        ui.allocate_ui_with_layout(egui::vec2(b, 0.), layout, |ui| {
            ui.set_width(b);
            right(ui);
        });
    });
}

fn stage(ui: &mut egui::Ui, app: &mut App) {
    egui::Frame::new()
        .fill(STAGE)
        .stroke(Stroke::new(1.0_f32, C::from_rgb(55, 61, 75)))
        .inner_margin(egui::Margin::symmetric(20, 16))
        .corner_radius(16)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let wide = ui.available_width() >= 492.;
            let running = app
                .game_list
                .iter()
                .any(|g| g.pid != 0 && g.exe.eq_ignore_ascii_case(&app.settings.exe));
            let (mut action, mut choose, mut voices) = (false, false, false);
            let mut controls = |ui: &mut egui::Ui| {
                ui.add_space(2.);
                ui.horizontal(|ui| {
                    ui.label(title("ИГРА", 11., CLOUD).extra_letter_spacing(1.3));
                    ui.add_space(3.);
                    let col = if running {
                        C::from_rgb(118, 228, 192)
                    } else {
                        CLOUD
                    };
                    let (r, _) = ui.allocate_exact_size(egui::vec2(8., 12.), egui::Sense::hover());
                    ui.painter().circle_filled(r.center(), 3.5, col);
                    ui.label(
                        RichText::new(if running {
                            "Запущена"
                        } else if app.scanning {
                            "Ищу окно…"
                        } else {
                            "Окно не найдено"
                        })
                        .size(13.)
                        .color(col),
                    );
                });
                ui.add_space(3.);
                let name = if app.game.trim().is_empty() {
                    "Выбери игру"
                } else {
                    &app.game
                };
                ui.label(title(
                    name,
                    if ui.available_width() < 440. {
                        26.
                    } else {
                        32.
                    },
                    C::WHITE,
                ));
                ui.add(
                    egui::Label::new(RichText::new(&app.settings.exe).size(14.).color(CLOUD))
                        .truncate(),
                )
                .on_hover_text(&app.settings.exe);
                ui.add_space(12.);
                let stopping = app.busy() && app.stop.load(Ordering::Acquire);
                let label = if stopping {
                    "Остановка…"
                } else if app.activity == Activity::Dubbing {
                    "Остановить"
                } else if app.busy() {
                    "Отменить"
                } else {
                    "Начать озвучку"
                };
                ui.horizontal_wrapped(|ui| {
                    action = primary_button(
                        ui,
                        label,
                        !stopping && (app.busy() || !app.settings.exe.trim().is_empty()),
                        app.busy(),
                    )
                    .clicked();
                    if !app.busy() {
                        choose = ui
                            .add_sized([114., 44.], stage_button("Выбрать игру"))
                            .clicked();
                    }
                });
            };
            let mut voice = |ui: &mut egui::Ui| {
                let playing = app.playback_active
                    && app.activity == Activity::Dubbing
                    && !app.live_voice.trim().is_empty();
                let label = if playing {
                    &app.live_voice
                } else {
                    &app.settings.voice
                };
                let name = label.split('·').next().unwrap_or(label).trim();
                let caption = if ui.available_width() < 249. {
                    "Голос"
                } else if playing {
                    "Сейчас звучит"
                } else {
                    "Основной голос"
                };
                let active = app.playback_active && motion_allowed(ui.ctx());
                if wide {
                    crate::ui_art::orbital(ui, active, 132.);
                }
                ui.vertical_centered(|ui| {
                    voices = ui
                        .add(stage_button(&format!("{caption}    ·    {name}   →")))
                        .on_hover_text("Настроить голоса")
                        .clicked();
                });
            };
            if wide {
                split_row(ui, 0.55, controls, voice);
            } else {
                controls(ui);
                ui.add_space(4.);
                voice(ui);
            }
            if action {
                if app.busy() {
                    app.halt()
                } else {
                    app.start()
                }
            }
            if choose {
                app.ui_prefs.page = Page::Games;
            }
            if voices {
                app.ui_prefs.page = Page::Voices;
            }
        });
    ui.add_space(5.);
}

fn stage_button(label: &str) -> egui::Button<'static> {
    egui::Button::new(title(label, 14., C::WHITE))
        .corner_radius(10)
        .fill(C::from_rgb(42, 47, 61))
        .stroke(Stroke::new(1.0_f32, C::from_rgb(74, 81, 98)))
}

fn link(ui: &mut egui::Ui, p: Ink, text: &str) -> bool {
    ui.add(egui::Button::new(title(text, 13., p.accent)).frame(false))
        .clicked()
}

fn dialogue_panel(ui: &mut egui::Ui, app: &App, p: Ink, paired: bool) -> bool {
    let mut configure = false;
    card(ui, p, |ui| {
        if paired {
            ui.set_min_height(153.);
        }
        ui.horizontal(|ui| {
            heading(ui, p, "Последняя реплика");
            if !app.live_text.trim().is_empty() {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if link(ui, p, "Копировать") {
                        ui.ctx().copy_text(app.live_text.clone());
                    }
                });
            }
        });
        if app.live_text.trim().is_empty() {
            ui.add_space(6.);
            let help = if app.activity == Activity::Dubbing {
                "Жду субтитры в окне игры. Переключись в игру и открой диалог."
            } else {
                "Включи русские субтитры в игре. После запуска озвучки здесь появится текст диалога."
            };
            ui.label(RichText::new(help).size(15.).color(p.dim));
            if !app.busy() {
                configure = ui.button("Настроить область субтитров").clicked();
            }
        } else {
            ui.horizontal_wrapped(|ui| {
                pill(
                    ui,
                    p,
                    if app.live_name.is_empty() {
                        "Без имени"
                    } else {
                        &app.live_name
                    },
                    true,
                );
                if !app.live_voice.is_empty() {
                    dim(ui, p, &app.live_voice);
                }
                if app.playback_active && app.activity == Activity::Dubbing {
                    waveform(ui, p, motion_allowed(ui.ctx()));
                }
            });
            ui.add_space(3.);
            ui.add(
                egui::Label::new(RichText::new(&app.live_text).size(18.).color(p.text))
                    .selectable(true)
                    .wrap(),
            );
        }
    });
    configure
}

fn metrics_panel(ui: &mut egui::Ui, app: &App, p: Ink, paired: bool) -> bool {
    let values = [
        (
            "Распознавание",
            if app.ocr_ms > 0. {
                format!("{:.0} мс", app.ocr_ms)
            } else {
                "—".into()
            },
            "Длительность последнего цикла захвата и OCR.",
        ),
        (
            "До вывода",
            if app.tts_ms > 0. {
                format!("{:.2} с", app.tts_ms / 1000.).replace('.', ",")
            } else {
                "—".into()
            },
            "От обработки кадра до передачи первой части реплики аудиоустройству.",
        ),
        (
            "Фрагменты",
            app.spoken.to_string(),
            "Завершённые фрагменты с начала сеанса.",
        ),
        (
            "Кэш",
            if app.cache_bytes > 0 && app.cache_bytes < 52_429 {
                "<0,1 МиБ".into()
            } else {
                format!("{:.1} МиБ", app.cache_bytes as f64 / 1048576.).replace('.', ",")
            },
            "Размер дискового кэша реплик.",
        ),
    ];
    let mut open = false;
    card(ui, p, |ui| {
        if paired {
            ui.set_min_height(153.);
        }
        ui.horizontal_wrapped(|ui| {
            heading(ui, p, "Показатели");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                open = link(ui, p, "Детали →");
            });
        });
        let cols = if paired || ui.available_width() < 500. {
            2
        } else {
            4
        };
        for group in values.chunks(cols) {
            ui.columns(cols, |cells| {
                for (cell, (label, value, detail)) in cells.iter_mut().zip(group.iter()) {
                    cell.spacing_mut().item_spacing.y = 0.;
                    cell.label(title(value, 21., p.text)).on_hover_text(*detail);
                    cell.label(RichText::new(*label).size(12.).color(p.dim))
                        .on_hover_text(*detail);
                }
            });
        }
    });
    open
}

fn cast_overview(ui: &mut egui::Ui, app: &App, p: Ink) -> bool {
    let mut open = false;
    card(ui, p, |ui| {
        ui.set_min_height(111.);
        ui.horizontal_wrapped(|ui| {
            heading(ui, p, "Персонажи");
            pill(ui, p, &app.settings.voice_map.len().to_string(), false);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                open = link(ui, p, "Голоса →");
            });
        });
        if app.settings.voice_map.is_empty() {
            dim(
                ui,
                p,
                "После первой реплики с именем здесь появится голос персонажа.",
            );
        }
        for (name, voice) in app.settings.voice_map.iter().take(2) {
            ui.horizontal_wrapped(|ui| {
                let (r, _) = ui.allocate_exact_size(egui::vec2(30., 30.), egui::Sense::hover());
                ui.painter().circle_filled(r.center(), 15., p.raised);
                let mut chars = name.chars();
                let first = chars
                    .next()
                    .unwrap_or('?')
                    .to_uppercase()
                    .collect::<String>();
                ui.painter().text(
                    r.center(),
                    egui::Align2::CENTER_CENTER,
                    &first,
                    semibold(14.),
                    p.dim,
                );
                ui.label(title(format!("{first}{}", chars.as_str()), 14., p.text));
                dim(ui, p, voice);
            });
        }
    });
    open
}

fn recent_overview(ui: &mut egui::Ui, app: &App, p: Ink) -> bool {
    let mut open = false;
    card(ui, p, |ui| {
        ui.set_min_height(111.);
        ui.horizontal_wrapped(|ui| {
            heading(ui, p, "События");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                open = link(ui, p, "Журнал →");
            });
        });
        if app.logs.is_empty() {
            dim(ui, p, "Здесь появятся сообщения движка.");
        }
        for item in app.logs.iter().rev().take(2) {
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(egui::vec2(8., 22.), egui::Sense::hover());
                ui.painter().circle_filled(r.center(), 2.5, p.dim);
                ui.add(egui::Label::new(RichText::new(item).size(13.).color(p.text)).truncate())
                    .on_hover_text(item);
            });
        }
    });
    open
}

fn session(ui: &mut egui::Ui, app: &mut App, p: Ink) {
    stage(ui, app);
    let (mut configure, mut metrics, mut cast, mut recent) = (false, false, false, false);
    if ui.available_width() >= 655. {
        ui.spacing_mut().item_spacing.x = 14.;
        split_row(
            ui,
            0.59,
            |ui| configure = dialogue_panel(ui, app, p, true),
            |ui| metrics = metrics_panel(ui, app, p, true),
        );
        split_row(
            ui,
            0.59,
            |ui| cast = cast_overview(ui, app, p),
            |ui| recent = recent_overview(ui, app, p),
        );
    } else {
        configure = dialogue_panel(ui, app, p, false);
        metrics = metrics_panel(ui, app, p, false);
        cast = cast_overview(ui, app, p);
        recent = recent_overview(ui, app, p);
    }
    if configure {
        app.ui_prefs.page = Page::Games;
    }
    if metrics {
        app.ui_prefs.page = Page::Diagnostics;
    }
    if cast {
        app.ui_prefs.page = Page::Voices;
    }
    if recent {
        app.ui_prefs.page = Page::History;
    }
}

fn busy_hint(ui: &mut egui::Ui, app: &App, p: Ink) {
    if app.busy() {
        dim(ui,p,"Настройки станут доступны после остановки. Текущую операцию можно отменить внизу окна.");
    }
}
fn games(ui: &mut egui::Ui, app: &mut App, p: Ink) {
    busy_hint(ui, app, p);
    if ui.available_width() >= 795. {
        ui.spacing_mut().item_spacing.x = 14.;
        ui.columns(2, |cols| {
            catalog(&mut cols[0], app, p);
            region_panel(&mut cols[1], app, p);
        });
    } else {
        catalog(ui, app, p);
        region_panel(ui, app, p);
    }
}

fn catalog(ui: &mut egui::Ui, app: &mut App, p: Ink) {
    card(ui, p, |ui| {
        ui.horizontal_wrapped(|ui| {
            heading(ui, p, "Каталог");
            pill(ui, p, &app.game_list.len().to_string(), false);
            if ui
                .add_enabled(
                    !app.scanning && !app.busy(),
                    egui::Button::new(if app.scanning {
                        "Поиск…"
                    } else {
                        "Обновить"
                    }),
                )
                .clicked()
            {
                app.scanning = true;
                installed(app.root.clone(), app.game_tx.clone());
            }
        });
        if app.partial_catalog && !app.scanning {
            ui.colored_label(p.error,"Не удалось загрузить каталог. Проверь Python и нажми «Обновить». Запущенные игры доступны.");
        }
        ui.add(
            egui::TextEdit::singleline(&mut app.search)
                .hint_text("Название игры или файл .exe")
                .desired_width(f32::INFINITY)
                .margin(8),
        );
        let q = app.search.trim().to_lowercase();
        let mut pick = None;
        ui.add_enabled_ui(!app.busy(), |ui| {
            egui::ScrollArea::vertical()
                .id_salt("catalog_list")
                .max_height(212.)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    let mut found = false;
                    for g in app.game_list.iter().filter(|g| {
                        q.is_empty()
                            || g.name.to_lowercase().contains(&q)
                            || g.exe.to_lowercase().contains(&q)
                    }) {
                        found = true;
                        let usable = !g.exe.trim().is_empty();
                        let tag = if !usable {
                            "Укажи .exe вручную"
                        } else if g.pid != 0 {
                            "Запущена"
                        } else {
                            &g.source
                        };
                        let selected = usable && g.exe.eq_ignore_ascii_case(&app.settings.exe);
                        let text = format!("{}   ·   {tag}", g.name);
                        let row = egui::Button::selectable(selected, text)
                            .truncate()
                            .min_size(egui::vec2(ui.available_width(), 35.));
                        let response = ui.add_enabled(usable, row);
                        if response
                            .on_hover_text(format!("{}   {}", g.name, g.exe))
                            .clicked()
                        {
                            pick = Some(g.clone());
                        }
                    }
                    if !found && !app.scanning {
                        dim(
                            ui,
                            p,
                            if q.is_empty() {
                                "Игры не найдены. Укажи процесс вручную."
                            } else {
                                "Нет совпадений. Измени запрос или укажи процесс вручную."
                            },
                        );
                    }
                });
            if let Some(g) = pick {
                app.select_manual(&g);
            }
            ui.separator();
            if ui
                .checkbox(&mut app.auto_select, "Автовыбор запущенной игры")
                .on_hover_text("Ручной выбор отключает автовыбор до закрытия приложения.")
                .changed()
            {
                app.follow_running_game();
            }
            if app.ui_prefs.exe_source != app.settings.exe {
                app.ui_prefs.exe_source.clone_from(&app.settings.exe);
                app.ui_prefs.exe_draft.clone_from(&app.settings.exe);
            }
            ui.add_space(5.);
            heading(ui, p, "Процесс вручную");
            let input = ui.add(
                egui::TextEdit::singleline(&mut app.ui_prefs.exe_draft)
                    .hint_text("Game.exe")
                    .desired_width(f32::INFINITY)
                    .margin(8),
            );
            let exe = app.ui_prefs.exe_draft.trim();
            let valid = valid_exe(exe);
            let edited = !exe.eq_ignore_ascii_case(&app.settings.exe);
            let submit = ui
                .add_enabled(
                    valid && (edited || app.auto_select),
                    egui::Button::new("Выбрать процесс"),
                )
                .clicked()
                || (input.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)));
            if edited && !valid {
                ui.colored_label(
                    p.error,
                    "Укажи имя файла с расширением .exe без пути к папке.",
                );
            }
            if submit && valid {
                let game = app
                    .game_list
                    .iter()
                    .find(|g| g.exe.eq_ignore_ascii_case(exe))
                    .cloned()
                    .unwrap_or_else(|| Game {
                        name: if edited {
                            exe[..exe.len() - 4].to_owned()
                        } else {
                            app.game.clone()
                        },
                        exe: exe.into(),
                        pid: 0,
                        source: "Вручную".into(),
                    });
                app.select_manual(&game);
            }
        });
    });
}

fn valid_exe(s: &str) -> bool {
    s.to_ascii_lowercase().ends_with(".exe")
        && s.len() > 4
        && !s.contains(['/', '\\', ':', '"', '|', '?', '*', '<', '>'])
        && !s.chars().any(char::is_control)
}

fn drag_region([x, y, w, h]: [f32; 4], dx: f32, dy: f32, resize: bool) -> [f32; 4] {
    if resize {
        [
            x,
            y,
            (w + dx).clamp(0.01, (1. - x).max(0.01)),
            (h + dy).clamp(0.01, (1. - y).max(0.01)),
        ]
    } else {
        [
            (x + dx).clamp(0., (1. - w).max(0.)),
            (y + dy).clamp(0., (1. - h).max(0.)),
            w,
            h,
        ]
    }
}

// This is a normalized schematic only. No pixels outside the configured crop are captured.
fn region_editor(ui: &mut egui::Ui, region: &mut [f32; 4]) -> bool {
    let w = ui.available_width().min(368.);
    let (screen, _) = ui.allocate_exact_size(egui::vec2(w, w * 9. / 16.), egui::Sense::hover());
    let crop_rect = |[x, y, w, h]: [f32; 4]| {
        egui::Rect::from_min_size(
            screen.min + screen.size() * egui::vec2(x, y),
            screen.size() * egui::vec2(w, h),
        )
    };
    let crop = crop_rect(*region);
    let handle = egui::Rect::from_center_size(crop.max, egui::vec2(23., 23.)).intersect(screen);
    let area = ui
        .interact(crop, ui.id().with("move"), egui::Sense::drag())
        .on_hover_cursor(egui::CursorIcon::Grab);
    let corner = ui
        .interact(handle, ui.id().with("resize"), egui::Sense::drag())
        .on_hover_cursor(egui::CursorIcon::ResizeNwSe);
    if corner.dragged() || area.dragged() {
        let d = if corner.dragged() {
            corner.drag_delta()
        } else {
            area.drag_delta()
        } / screen.size();
        *region = drag_region(*region, d.x, d.y, corner.dragged());
    }
    let paint = ui.painter();
    paint.rect_filled(screen, 9, C::from_rgb(19, 23, 32));
    paint.rect_stroke(
        screen,
        9,
        Stroke::new(1.0_f32, C::from_rgb(80, 90, 110)),
        egui::StrokeKind::Inside,
    );
    for i in 1..4 {
        let k = i as f32 / 4.;
        let c = Stroke::new(1.0_f32, C::from_white_alpha(26));
        paint.hline(screen.x_range(), screen.top() + screen.height() * k, c);
        paint.vline(screen.left() + screen.width() * k, screen.y_range(), c);
    }
    paint.rect_filled(
        egui::Rect::from_center_size(screen.center(), egui::vec2(98., 28.)),
        6,
        STAGE,
    );
    paint.text(
        screen.center(),
        egui::Align2::CENTER_CENTER,
        "Окно игры",
        semibold(14.),
        CLOUD,
    );
    let rect = crop_rect(*region);
    paint.rect_filled(rect, 3, C::from_rgba_unmultiplied(255, 144, 85, 58));
    paint.rect_stroke(
        rect,
        3,
        Stroke::new(2.0_f32, CORAL),
        egui::StrokeKind::Inside,
    );
    paint.rect_filled(
        egui::Rect::from_center_size(rect.max, egui::vec2(11., 11.)),
        2,
        CORAL,
    );
    area.drag_stopped() || corner.drag_stopped()
}

fn region_panel(ui: &mut egui::Ui, app: &mut App, p: Ink) {
    card(ui, p, |ui| {
        heading(ui, p, "Область субтитров");
        dim(ui, p, format!("{}  ·  {}", app.game, app.settings.exe));
        ui.add_enabled_ui(!app.busy(),|ui| {
            let old = app.settings.region;
            let mut save = ui.vertical_centered(|ui| region_editor(ui,&mut app.settings.region)).inner;
            dim(ui,p,"Перетащи рамку или потяни за правый нижний угол. Значения ниже — доли ширины и высоты окна.");
            ui.columns(4, |cols|{
                for (i,label) in ["Слева","Сверху","Ширина","Высота"].iter().enumerate() {
                    let col = &mut cols[i];
                    let field = col.label(RichText::new(*label).color(p.dim).size(12.));
                    let (lo,hi) = if i<2 {(0.,0.99)} else {(0.01,(1.-app.settings.region[i-2]).max(0.01))};
                    let r = col.add_sized([col.available_width(),32.],egui::DragValue::new(&mut app.settings.region[i]).range(lo..=hi).speed(0.002).max_decimals(3)).labelled_by(field.id);
                    save |= r.drag_stopped() || (r.changed() && !r.dragged());
                }
            });
            if old != app.settings.region {app.clear_preview();}
            if save { app.persist(); }
            ui.horizontal_wrapped(|ui| {
                if ui.add_enabled(!app.settings.exe.trim().is_empty(),egui::Button::new("Снимок и OCR через 3 с")).clicked() {
                    app.preview_region();
                }
                if ui.add_enabled(!app.busy(),egui::Button::new("Сбросить область")).clicked() {
                    app.settings.region = if app.settings.name_line { MTA } else { DEFAULT };
                    app.clear_preview();
                    app.persist();
                }
            });
        });
        if app.activity == Activity::Preview {
            ui.colored_label(p.accent, &app.status);
        }
        if let Some(tex) = &app.preview {
            let size = tex.size_vec2();
            let scale = (ui.available_width() / size.x.max(1.))
                .min(190. / size.y.max(1.))
                .min(1.);
            ui.add(egui::Image::new(tex).fit_to_exact_size(size * scale));
        }
        if !app.preview_text.trim().is_empty() && app.failure.as_ref() != Some(&app.preview_text) {
            ui.label(&app.preview_text);
        }
    });
}
fn voice_select(ui: &mut egui::Ui, id: &str, value: &mut String) -> bool {
    let mut dirty = false;
    egui::ComboBox::from_id_salt(id)
        .width(ui.available_width())
        .truncate()
        .selected_text(value.as_str())
        .show_ui(ui, |ui| {
            for (name, _) in tts::VOICES {
                dirty |= ui.selectable_value(value, name.into(), name).changed();
            }
        });
    dirty
}

fn default_voice(ui: &mut egui::Ui, app: &mut App, p: Ink) {
    card(ui, p, |ui| {
        ui.set_min_height(148.);
        heading(ui, p, "Основной голос");
        dim(ui, p, "Для реплик без имени персонажа");
        ui.add_space(9.);
        ui.add_enabled_ui(!app.busy(), |ui| {
            if voice_select(ui, "gv_default_voice", &mut app.settings.voice) {
                app.persist();
            }
            if ui.button("Послушать пример").clicked() {
                app.test_voice(app.settings.voice.clone());
            }
        });
    });
}

fn assign_voice(ui: &mut egui::Ui, app: &mut App, p: Ink) {
    card(ui, p, |ui| {
        ui.set_min_height(148.);
        heading(ui, p, "Назначить голос");
        ui.add_enabled_ui(!app.busy(), |ui| {
            ui.add(
                egui::TextEdit::singleline(&mut app.speaker)
                    .hint_text("Имя персонажа из субтитров")
                    .margin(8)
                    .desired_width(f32::INFINITY),
            );
            voice_select(ui, "gv_character_voice", &mut app.mapping);
            let name = dialog::normalize(&app.speaker);
            let exists = app.settings.voice_map.get(&name);
            let can_save = !name.is_empty() && exists != Some(&app.mapping);
            let label = if exists.is_some() {
                "Заменить голос"
            } else {
                "Добавить персонажа"
            };
            if ui.add_enabled(can_save, egui::Button::new(label)).clicked() {
                app.settings.voice_map.insert(name, app.mapping.clone());
                app.persist();
                if app.profile_error.is_none() {
                    app.speaker.clear();
                }
            }
        });
    });
}

fn voices(ui: &mut egui::Ui, app: &mut App, p: Ink) {
    busy_hint(ui, app, p);
    if ui.available_width() >= 675. {
        ui.spacing_mut().item_spacing.x = 14.;
        ui.columns(2, |cols| {
            default_voice(&mut cols[0], app, p);
            assign_voice(&mut cols[1], app, p);
        });
    } else {
        default_voice(ui, app, p);
        assign_voice(ui, app, p);
    }
    card(ui, p, |ui| {
        ui.horizontal_wrapped(|ui| {
            heading(ui, p, "Персонажи");
            pill(ui, p, &app.settings.voice_map.len().to_string(), false);
            dim(ui, p, &app.game);
        });
        dim(ui,p,"«Авто» снимает закрепление. При следующей реплике движок подберёт голос по имени и речи.");
        if app.settings.voice_map.is_empty() {
            dim(ui,p,"Пока нет персонажей. Можно добавить их вручную или дождаться первой реплики с именем.");
            return;
        }
        let mut reset = None;
        let mut listen = None;
        let mut changed = false;
        ui.add_enabled_ui(!app.busy(), |ui| {
            for (name, voice) in &mut app.settings.voice_map {
                ui.separator();
                ui.push_id(name, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        let w = ui.available_width();
                        let name_width = (w * 0.32).min(285.);
                        ui.allocate_ui_with_layout(
                            egui::vec2(name_width, 32.),
                            egui::Layout::left_to_right(egui::Align::Center),
                            |ui| {
                                ui.set_width(name_width);
                                ui.add(egui::Label::new(title(name, 15., p.text)).truncate())
                                    .on_hover_text(name);
                            },
                        );
                        let size = (w - name_width - 207.).clamp(170., 320.);
                        ui.allocate_ui(egui::vec2(size, 32.), |ui| {
                            ui.set_width(size);
                            changed |= voice_select(ui, "voice", voice);
                        });
                        if ui.button("Послушать").clicked() {
                            listen = Some(voice.clone());
                        }
                        if ui
                            .button("Авто")
                            .on_hover_text("Снять закрепление голоса")
                            .clicked()
                        {
                            reset = Some(name.clone());
                        }
                    });
                });
            }
        });
        if let Some(name) = reset {
            app.settings.voice_map.remove(&name);
            changed = true;
        }
        if changed {
            app.persist();
        }
        if let Some(voice) = listen {
            app.test_voice(voice);
        }
    });
}
fn settings(ui: &mut egui::Ui, app: &mut App, p: Ink) {
    card(ui, p, |ui| {
        eyebrow(ui, p, "ЗВУК");
        heading(ui, p, "Устройство воспроизведения");
        busy_hint(ui, app, p);
        let mut changed = false;
        let selected = if app.settings.output_device.is_empty() {
            "Системное устройство по умолчанию".to_owned()
        } else {
            app.settings.output_device.clone()
        };
        ui.add_enabled_ui(!app.busy(), |ui| {
            egui::ComboBox::from_id_salt("gv_output")
                .truncate()
                .width(ui.available_width())
                .selected_text(selected)
                .show_ui(ui, |ui| {
                    for dev in &app.audio_devices {
                        changed |= ui
                            .selectable_value(&mut app.settings.output_device, dev.clone(), dev)
                            .changed();
                    }
                });
            if changed {
                app.persist();
            }
            ui.horizontal_wrapped(|ui| {
                if ui.button("Проверить звук").clicked() {
                    app.test_output();
                }
                if ui.button("Обновить устройства").clicked() {
                    app.audio_devices = audio::devices();
                    app.system_output = audio::default_device();
                }
            });
        });
        if !app.system_output.is_empty() {
            dim(
                ui,
                p,
                format!("По умолчанию в Windows: {}", app.system_output),
            );
        }
        if !app.settings.output_device.is_empty()
            && !app.audio_devices.contains(&app.settings.output_device)
        {
            ui.colored_label(
                p.error,
                "Выбранного устройства нет в списке. Подключи его и обнови список.",
            );
        }
    });
    card(ui, p, |ui| {
        eyebrow(ui, p, "ИНТЕРФЕЙС");
        heading(ui, p, "Оформление");
        let mut changed = false;
        ui.horizontal_wrapped(|ui| {
            ui.label("Тема");
            changed |= ui
                .selectable_value(&mut app.ui_prefs.light, false, "Графитовая")
                .changed();
            changed |= ui
                .selectable_value(&mut app.ui_prefs.light, true, "Светлая")
                .changed();
        });
        changed |= ui
            .checkbox(&mut app.ui_prefs.reduced_motion, "Уменьшить движение")
            .changed();
        dim(
            ui,
            p,
            "Отключает анимацию индикатора воспроизведения и переходы элементов.",
        );
        if changed {
            save_theme(app, ui.ctx());
        }
    });
}
fn matching_logs<'a>(logs: &'a [String], query: &str) -> Vec<&'a str> {
    let q = query.trim().to_lowercase();
    logs.iter()
        .rev()
        .map(String::as_str)
        .filter(|line| q.is_empty() || line.to_lowercase().contains(&q))
        .collect()
}

fn history(ui: &mut egui::Ui, app: &mut App, p: Ink) {
    card(ui, p, |ui| {
        ui.add(
            egui::TextEdit::singleline(&mut app.ui_prefs.log_query)
                .hint_text("Поиск по реплике, персонажу или сообщению")
                .margin(8)
                .desired_width(f32::INFINITY),
        );
        let items = matching_logs(&app.logs, &app.ui_prefs.log_query);
        let mut clear = false;
        ui.horizontal_wrapped(|ui| {
            heading(ui, p, "Журнал");
            pill(
                ui,
                p,
                &format!("{} из {}", items.len(), app.logs.len()),
                false,
            );
            if ui
                .add_enabled(!items.is_empty(), egui::Button::new("Копировать найденное"))
                .clicked()
            {
                ui.ctx().copy_text(items.join("\n"));
            }
            if ui
                .add_enabled(!app.logs.is_empty(), egui::Button::new("Очистить журнал"))
                .clicked()
            {
                app.ui_prefs.confirm_clear = true;
            }
        });
        if app.ui_prefs.confirm_clear {
            ui.horizontal_wrapped(|ui| {
                ui.label("Удалить все записи, включая скрытые фильтром?");
                if ui.button("Отмена").clicked() {
                    app.ui_prefs.confirm_clear = false;
                }
                clear = ui.button(title("Удалить все", 14., p.error)).clicked();
            });
        }
        if app.logs.is_empty() {
            dim(
                ui,
                p,
                "Здесь появятся озвученные реплики и сообщения движка.",
            );
        } else if items.is_empty() {
            dim(ui, p, "Нет совпадений.");
            if ui.button("Сбросить поиск").clicked() {
                app.ui_prefs.log_query.clear();
            }
        }
        for item in items {
            ui.separator();
            ui.add(
                egui::Label::new(RichText::new(item).color(p.text))
                    .selectable(true)
                    .wrap(),
            );
        }
        if clear {
            app.logs.clear();
            app.ui_prefs.confirm_clear = false;
            app.ui_prefs.log_query.clear();
        }
    });
}
fn diagnostics(ui: &mut egui::Ui, app: &App, p: Ink) {
    card(ui, p, |ui| {
        eyebrow(ui, p, "ПОСЛЕДНИЙ СЕАНС");
        heading(ui, p, "Измерения");
        for (label, value, description) in [
            (
                "Цикл OCR",
                if app.ocr_ms > 0. {
                    format!("{:.0} мс", app.ocr_ms)
                } else {
                    "—".into()
                },
                "Последний измеренный цикл распознавания.",
            ),
            (
                "До аудиовыхода",
                if app.tts_ms > 0. {
                    format!("{:.2} с", app.tts_ms / 1000.)
                } else {
                    "—".into()
                },
                "Последнее измерение от обработки до вывода звука.",
            ),
            (
                "Озвучено фрагментов",
                app.spoken.to_string(),
                "Завершённые фрагменты с начала сеанса.",
            ),
        ] {
            ui.separator();
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(label).strong().color(p.text));
                pill(ui, p, &value, true);
            });
            dim(ui, p, description);
        }
    });
    card(ui, p, |ui| {
        heading(ui, p, "Состояние движка");
        ui.label(&app.status);
        dim(ui, p, &app.phase);
        ui.separator();
        dim(ui, p, format!("Процесс: {}", app.settings.exe));
        dim(ui, p, format!("Вывод: {}", output(app)));
        dim(
            ui,
            p,
            format!("Файлов в кэше: {} из 512", app.cache_entries),
        );
        dim(
            ui,
            p,
            format!(
                "Каталог: {} игр, запущено: {}",
                app.game_list.len(),
                app.game_list.iter().filter(|g| g.pid != 0).count()
            ),
        );
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn region_dragging_stays_inside_game_window() {
        let r = [0.1, 0.2, 0.5, 0.75];
        assert_eq!(drag_region(r, 5., -1., false), [0.5, 0., 0.5, 0.75]);
        assert_eq!(drag_region(r, -1., 5., false), [0., 0.25, 0.5, 0.75]);
        assert_eq!(drag_region(r, 1., 1., true), [0.1, 0.2, 0.9, 0.8]);
        assert_eq!(drag_region(r, -2., -3., true), [0.1, 0.2, 0.01, 0.01]);
    }

    #[test]
    fn manual_input_accepts_process_names_only() {
        assert!(valid_exe("Моя игра.EXE"));
        for bad in [
            ".exe",
            "game",
            "Folder/game.exe",
            r"C:\Game.exe",
            "game*.exe",
            "game.exe\n.exe",
        ] {
            assert!(!valid_exe(bad), "{bad:?}");
        }
    }

    fn input(ctx: &egui::Context, app: &mut App, events: Vec<egui::Event>) -> egui::FullOutput {
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1180., 810.),
            )),
            events,
            ..Default::default()
        };
        ctx.run(raw, |ctx| show(app, ctx))
    }

    fn locate(frame: &egui::FullOutput, label: &str) -> egui::Pos2 {
        frame
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.text() == label => {
                    Some(t.visual_bounding_rect().center())
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("Missing UI label {label}"))
    }

    fn button_event(pos: egui::Pos2, pressed: bool) -> egui::Event {
        egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        }
    }
    fn click(ctx: &egui::Context, app: &mut App, label: &str) -> egui::FullOutput {
        let pos = locate(&input(ctx, app, vec![]), label);
        input(
            ctx,
            app,
            vec![egui::Event::PointerMoved(pos), button_event(pos, true)],
        );
        input(ctx, app, vec![button_event(pos, false)])
    }
    fn key(ctx: &egui::Context, app: &mut App, key: egui::Key) {
        let event = |pressed| egui::Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: Default::default(),
        };
        input(ctx, app, vec![event(true), event(false)]);
    }

    #[test]
    fn history_keyboard_navigation_search_copy_and_confirm() {
        let d = tempfile::tempdir().unwrap();
        let mut app = App::fixture(d.path().into());
        app.ui_prefs.reduced_motion = true;
        app.logs = vec![
            "Первая реплика".into(),
            "OCR".into(),
            "Вторая реплика".into(),
        ];
        let ctx = egui::Context::default();
        apply_theme(&ctx, &app.ui_prefs);
        let history = locate(&input(&ctx, &mut app, vec![]), "История");
        for _ in 0..18 {
            key(&ctx, &mut app, egui::Key::Tab);
            if ctx
                .memory(|m| m.focused())
                .and_then(|id| ctx.read_response(id))
                .is_some_and(|r| r.rect.contains(history))
            {
                key(&ctx, &mut app, egui::Key::Enter);
                break;
            }
        }
        assert_eq!(app.ui_prefs.page, Page::History);
        click(&ctx, &mut app, "Поиск по реплике, персонажу или сообщению");
        input(&ctx, &mut app, vec![egui::Event::Text(" РЕПЛИКА ".into())]);
        let output = click(&ctx, &mut app, "Копировать найденное");
        assert!(output.platform_output.commands.iter().any(
            |c| matches!(c,egui::OutputCommand::CopyText(t) if t=="Вторая реплика\nПервая реплика")
        ));
        click(&ctx, &mut app, "Очистить журнал");
        click(&ctx, &mut app, "Отмена");
        assert_eq!(app.logs.len(), 3);
        click(&ctx, &mut app, "Очистить журнал");
        click(&ctx, &mut app, "Удалить все");
        assert!(app.logs.is_empty() && app.ui_prefs.log_query.is_empty());
    }

    #[test]
    fn editing_character_does_not_change_default_voice() {
        let d = tempfile::tempdir().unwrap();
        let mut app = App::fixture(d.path().into());
        app.ui_prefs.reduced_motion = true;
        let ctx = egui::Context::default();
        apply_theme(&ctx, &app.ui_prefs);
        click(&ctx, &mut app, "Голоса →");
        assert_eq!(app.ui_prefs.page, Page::Voices);
        click(&ctx, &mut app, "Имя персонажа из субтитров");
        input(&ctx, &mut app, vec![egui::Event::Text("Комиссар".into())]);
        app.mapping = tts::VOICES[1].0.into();
        click(&ctx, &mut app, "Заменить голос");
        assert_eq!(app.settings.voice_map["комиссар"], tts::VOICES[1].0);
        assert_eq!(app.settings.voice, tts::VOICES[0].0);
        click(&ctx, &mut app, "Авто");
        assert!(app.settings.voice_map.is_empty());
        assert_eq!(
            crate::read_profile(d.path()).unwrap()["voice_map"],
            serde_json::json!({})
        );
    }

    #[test]
    fn dragging_crop_updates_profile_and_invalidates_old_preview() {
        let d = tempfile::tempdir().unwrap();
        let mut app = App::fixture(d.path().into());
        app.preview_text = "Старый кадр".into();
        app.ui_prefs.page = Page::Games;
        let ctx = egui::Context::default();
        apply_theme(&ctx, &app.ui_prefs);
        let frame = input(&ctx, &mut app, vec![]);
        let crop = frame
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::Shape::Rect(r) if r.stroke.color == CORAL => Some(r.rect),
                _ => None,
            })
            .unwrap();
        let a = crop.center();
        let b = a - egui::vec2(10., 20.);
        input(
            &ctx,
            &mut app,
            vec![egui::Event::PointerMoved(a), button_event(a, true)],
        );
        input(&ctx, &mut app, vec![egui::Event::PointerMoved(b)]);
        input(&ctx, &mut app, vec![button_event(b, false)]);
        assert!(app.settings.region[1] < DEFAULT[1] && app.preview_text.is_empty());
        assert_eq!(
            crate::region(&crate::read_profile(d.path()).unwrap()["region"], DEFAULT),
            app.settings.region
        );
    }

    #[test]
    fn prefs_are_local_atomic_and_leave_game_profiles_untouched() {
        let d = tempfile::tempdir().unwrap();
        let game = d.path().join("profiles.local.json");
        std::fs::write(&game, b"{}").unwrap();
        let mut p = UiPrefs::default();
        assert!(p.light && !p.reduced_motion);
        p.light = false;
        p.page = Page::Diagnostics;
        p.exe_draft = "private.exe".into();
        p.save(d.path()).unwrap();
        p.reduced_motion = true;
        p.save(d.path()).unwrap();
        let q = UiPrefs::load(d.path());
        assert!(!q.light && q.reduced_motion);
        assert_eq!(q.page, Page::Session);
        assert!(q.exe_draft.is_empty());
        assert_eq!(std::fs::read(game).unwrap(), b"{}");
        std::fs::write(d.path().join("ui.local.json"), b"broken").unwrap();
        assert!(UiPrefs::load(d.path()).light);
    }
    #[test]
    fn status_card_renders_in_both_themes_without_window_or_audio() {
        let ctx = egui::Context::default();
        for light in [false, true] {
            let prefs = UiPrefs {
                light,
                reduced_motion: true,
                ..Default::default()
            };
            apply_theme(&ctx, &prefs);
            let p = Ink::new(light);
            let output = ctx.run(Default::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    card(ui, p, |ui| {
                        heading(ui, p, "Сеанс");
                        pill(ui, p, "Готово", true);
                        waveform(ui, p, false);
                    });
                });
            });
            assert!(!output.shapes.is_empty());
            assert_eq!(ctx.style().visuals.dark_mode, !light);
        }
    }
    #[test]
    fn all_workspace_pages_render_at_desktop_and_compact_sizes_without_io_devices() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = App::fixture(dir.path().to_owned());
        let ctx = egui::Context::default();
        for light in [false, true] {
            app.ui_prefs.light = light;
            apply_theme(&ctx, &app.ui_prefs);
            for (w, h) in [(1180., 810.), (860., 600.), (580., 410.)] {
                for page in Page::ALL {
                    app.ui_prefs.page = page;
                    let raw = egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(w, h),
                        )),
                        ..Default::default()
                    };
                    let frame = ctx.run(raw, |ctx| show(&mut app, ctx));
                    assert!(!frame.shapes.is_empty(), "{page:?} {w}x{h}");
                    assert_eq!(app.ui_prefs.page, page);
                }
            }
        }
    }
    #[test]
    fn eased_transitions_use_bounded_monotonic_progress() {
        assert_eq!(ease_out(0.), 0.);
        assert_eq!(ease_out(1.), 1.);
        assert_eq!(ease_out(-1.), 0.);
        assert!(ease_out(0.25) > 0.25 && ease_out(0.25) < ease_out(0.5));
        assert_eq!(blend(C::BLACK, C::WHITE, 0.), C::BLACK);
        assert_eq!(blend(C::BLACK, C::WHITE, 1.), C::WHITE);
    }
    #[test]
    fn page_motion_finishes_and_respects_reduced_motion() {
        let ctx = egui::Context::default();
        let mut prefs = UiPrefs::default();
        apply_theme(&ctx, &prefs);
        let mut actual = Vec::new();
        for (page, time) in [
            (Page::Session, 0.),
            (Page::Games, 0.1),
            (Page::Games, 0.2),
            (Page::Games, 0.31),
        ] {
            let mut raw = egui::RawInput {
                time: Some(time),
                ..Default::default()
            };
            raw.viewports
                .get_mut(&egui::ViewportId::ROOT)
                .unwrap()
                .focused = Some(true);
            let _ = ctx.run(raw, |ctx| actual.push(transition(ctx, page)));
        }
        assert_eq!(actual[0], 1.);
        assert!(actual[1] < actual[2] && actual[2] < 1.);
        assert_eq!(actual[3], 1.);
        prefs.reduced_motion = true;
        apply_theme(&ctx, &prefs);
        let _ = ctx.run(Default::default(), |ctx| {
            assert_eq!(transition(ctx, Page::Voices), 1.)
        });
    }
}
