//! Native GameVoice workspace. Only presentation preferences live in ui.local.json.
use super::{audio, dialog, engine, installed, tts, App, Game, DEFAULT, MTA};
use eframe::egui::{self, Color32 as C, RichText, Stroke};
use serde::{Deserialize, Serialize};
use std::{io::Write, path::Path, sync::atomic::Ordering};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Page {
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
            Self::Games => "Выбери игру и укажи, где на экране появляются субтитры.",
            Self::Voices => "Закрепи голос за персонажем в выбранной игре.",
            Self::History => "События с момента запуска приложения. Новые записи наверху.",
            Self::Settings => "Устройство воспроизведения и внешний вид приложения.",
            Self::Diagnostics => "Последние измерения движка, без оценочных показателей.",
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct UiPrefs {
    light: bool,
    pub(crate) reduced_motion: bool,
    #[serde(skip)]
    page: Page,
    #[serde(skip)]
    exe_draft: String,
    #[serde(skip)]
    exe_source: String,
}
impl Default for UiPrefs {
    fn default() -> Self {
        Self {
            light: true,
            reduced_motion: false,
            page: Page::Session,
            exe_draft: String::new(),
            exe_source: String::new(),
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
    on: C,
}
impl Ink {
    fn new(light: bool) -> Self {
        let c = |v: u32| C::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8);
        let [bg, rail, card, raised, line, text, dim, accent, tint, on] = if light {
            [
                0xf0f0f0, 0xf9f9f9, 0xffffff, 0xf2f2f2, 0xdfdfdf, 0x171717, 0x5d5d5d, 0x171717,
                0xe9e9e9, 0xffffff,
            ]
        } else {
            [
                0x151515, 0x1a1a1a, 0x232323, 0x2d2d2d, 0x3b3b3b, 0xf7f7f7, 0xbababa, 0xf4f4f4,
                0x373737, 0x121212,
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
            on: c(on),
        }
    }
}
pub(super) fn apply_theme(ctx: &egui::Context, prefs: &UiPrefs) {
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
    v.extreme_bg_color = p.bg;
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
        w.corner_radius = 13.into();
    }
    style.spacing.item_spacing = egui::vec2(8., 7.);
    style.spacing.button_padding = egui::vec2(11., 6.);
    style.spacing.interact_size.y = 29.;
    style.animation_time = if prefs.reduced_motion { 0. } else { 0.16 };
    ctx.set_style_of(theme, style);
}
fn dim(ui: &mut egui::Ui, p: Ink, s: impl AsRef<str>) {
    ui.label(RichText::new(s.as_ref()).size(12.).color(p.dim));
}
fn eyebrow(ui: &mut egui::Ui, p: Ink, s: &str) {
    ui.label(RichText::new(s).size(10.).strong().color(p.accent));
}
fn heading(ui: &mut egui::Ui, p: Ink, s: &str) {
    ui.label(RichText::new(s).size(18.).strong().color(p.text));
}
fn card(ui: &mut egui::Ui, p: Ink, f: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new()
        .fill(p.card)
        .stroke(Stroke::new(0.7_f32, p.line))
        .shadow(egui::epaint::Shadow {
            offset: [0, 2],
            blur: 8,
            spread: 0,
            color: C::from_black_alpha(13),
        })
        .inner_margin(15)
        .corner_radius(19)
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
            ui.label(RichText::new(s).size(11.).strong().color(if active {
                p.accent
            } else {
                p.dim
            }));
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
        .exact_height(38.)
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
                ui.painter().circle_filled(center, 10., p.accent);
                for (i, h) in [3., 7., 5.].into_iter().enumerate() {
                    let x = center.x + (i as f32 - 1.) * 4.;
                    ui.painter().line_segment(
                        [egui::pos2(x, center.y - h), egui::pos2(x, center.y + h)],
                        Stroke::new(2.0_f32, p.on),
                    );
                }
                ui.painter().text(
                    egui::pos2(r.left() + 32., r.center().y),
                    egui::Align2::LEFT_CENTER,
                    "GameVoice Engine",
                    egui::FontId::proportional(14.),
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
                                if app.busy {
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
fn primary_button(ui: &mut egui::Ui, p: Ink, label: &str, enabled: bool) -> egui::Response {
    let resp = ui.add_enabled(
        enabled,
        egui::Button::new("")
            .frame(false)
            .min_size(egui::vec2(160., 43.)),
    );
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, label));
    let hovered = enabled && (resp.hovered() || resp.has_focus());
    let pressed = enabled && resp.is_pointer_button_down_on();
    let motion = motion_allowed(ui.ctx());
    let hover = if motion {
        ui.ctx()
            .animate_bool_with_time_and_easing(resp.id.with("hover"), hovered, 0.12, ease_out)
    } else {
        u8::from(hovered) as f32
    };
    let press = if motion {
        ui.ctx()
            .animate_bool_with_time_and_easing(resp.id.with("press"), pressed, 0.09, ease_out)
    } else {
        u8::from(pressed) as f32
    };
    let fill = if enabled {
        blend(
            p.accent,
            if p.on == C::WHITE {
                C::from_gray(57)
            } else {
                C::from_gray(205)
            },
            hover * 0.68,
        )
    } else {
        p.raised
    };
    let text = if enabled { p.on } else { p.dim };
    let rect = resp.rect.shrink(press * 1.6);
    ui.painter().rect_filled(rect, 22, fill);
    ui.painter().text(
        rect.center() + egui::vec2(0., press * 0.5),
        egui::Align2::CENTER_CENTER,
        label,
        egui::FontId::proportional(14.),
        text,
    );
    if resp.has_focus() {
        ui.painter().rect_stroke(
            rect.expand(2.),
            23,
            Stroke::new(1.0_f32, p.accent),
            egui::StrokeKind::Inside,
        );
    }
    resp
}
fn nav_button(ui: &mut egui::Ui, which: Page, current: &mut Page, p: Ink, wide: bool) {
    let selected = *current == which;
    let resp = if wide {
        // A real button retains focus/keyboard behaviour. The matching line icon and label
        // are drawn together to keep navigation alignment independent of system glyphs.
        let w = ui.available_width();
        let resp = ui.add_sized(
            [w, 37.],
            egui::Button::new("").selected(selected).frame(false),
        );
        resp.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::Button, true, which.name())
        });
        let hover = resp.hovered() || resp.has_focus();
        let motion = motion_allowed(ui.ctx());
        let hover_t = if motion {
            ui.ctx().animate_bool_with_time_and_easing(
                resp.id.with("nav-hover"),
                hover,
                0.14,
                ease_out,
            )
        } else {
            u8::from(hover) as f32
        };
        let select_t = if motion {
            ui.ctx().animate_bool_with_time_and_easing(
                resp.id.with("nav-selected"),
                selected,
                0.16,
                ease_out,
            )
        } else {
            u8::from(selected) as f32
        };
        if select_t > 0.001 {
            // Keep the selected pill visible as it settles into its slot.
            ui.painter().rect_filled(
                resp.rect.shrink((1. - select_t) * 4.),
                18,
                p.accent.gamma_multiply(select_t),
            );
        } else if hover_t > 0.001 {
            ui.painter()
                .rect_filled(resp.rect, 18, blend(C::TRANSPARENT, p.raised, hover_t));
        }
        if resp.has_focus() {
            ui.painter().rect_stroke(
                resp.rect.shrink(2.0),
                17,
                Stroke::new(1.5_f32, if selected { p.on } else { p.accent }),
                egui::StrokeKind::Inside,
            );
        }
        let col = if select_t > 0.56 { p.on } else { p.text };
        nav_icon(
            ui,
            egui::pos2(resp.rect.left() + 10., resp.rect.center().y - 9.),
            which,
            col,
        );
        ui.painter().text(
            egui::pos2(resp.rect.left() + 36., resp.rect.center().y),
            egui::Align2::LEFT_CENTER,
            which.name(),
            egui::FontId::proportional(14.),
            col,
        );
        resp
    } else {
        ui.add(
            egui::Button::new(
                RichText::new(which.name())
                    .color(if selected { p.on } else { p.text })
                    .size(13.),
            )
            .selected(selected)
            .fill(if selected { p.accent } else { C::TRANSPARENT })
            .stroke(Stroke::NONE)
            .corner_radius(18),
        )
    };
    if resp.clicked() {
        *current = which
    }
}

pub(super) fn show(app: &mut App, ctx: &egui::Context) {
    let p = Ink::new(app.ui_prefs.light);
    titlebar(app, ctx, p);
    if ctx.content_rect().width() >= 680. {
        egui::SidePanel::left("gv_nav")
            .exact_width(155.)
            .resizable(false)
            .frame(egui::Frame::new().fill(p.rail).inner_margin(12))
            .show(ctx, |ui| {
                ui.add_space(10.);
                ui.label(RichText::new("Studio").size(30.).strong().color(p.text));
                dim(ui, p, "GameVoice Engine");
                ui.add_space(19.);
                for (i, page) in Page::ALL.into_iter().enumerate() {
                    if i == 4 {
                        ui.add_space(12.);
                        ui.separator();
                        ui.add_space(3.);
                    }
                    nav_button(ui, page, &mut app.ui_prefs.page, p, true);
                }
            });
    } else {
        egui::TopBottomPanel::top("gv_tabs")
            .frame(egui::Frame::new().fill(p.rail).inner_margin(6))
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    for page in Page::ALL {
                        nav_button(ui, page, &mut app.ui_prefs.page, p, false);
                    }
                });
            });
    }
    egui::TopBottomPanel::bottom("gv_status")
        .frame(
            egui::Frame::new()
                .fill(p.rail)
                .inner_margin(egui::Margin::symmetric(12, 6)),
        )
        .show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                pill(ui, p, "Локальная озвучка", true);
                dim(ui, p, format!("Аудио: {}", output(app)));
                ui.separator();
                dim(ui, p, format!("Кэш: {} записей", app.cache_entries));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    dim(ui, p, concat!("v", env!("CARGO_PKG_VERSION")));
                });
            });
        });
    let page = app.ui_prefs.page;
    let progress = transition(ctx, page);
    egui::CentralPanel::default()
        .frame(egui::Frame::new().fill(p.bg).inner_margin(12))
        .show(ctx, |ui| {
            egui::ScrollArea::vertical()
                .id_salt(("workspace", page as u8))
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.multiply_opacity(0.30 + 0.70 * progress);
                    ui.add_space(2. + (1. - progress) * 8.);
                    let compact = ui.available_width() < 610.;
                    if page == Page::Session {
                        eyebrow(ui, p, "GAMEVOICE   /   СТУДИЯ");
                        ui.label(
                            RichText::new("Студия озвучки")
                                .size(if compact { 30. } else { 40. })
                                .strong()
                                .color(p.text),
                        );
                    } else {
                        eyebrow(ui, p, "GAMEVOICE   /   РАБОЧЕЕ ПРОСТРАНСТВО");
                        ui.label(
                            RichText::new(page.name())
                                .size(if compact { 30. } else { 38. })
                                .strong()
                                .color(p.text),
                        );
                        dim(ui, p, page.intro());
                    }
                    ui.add_space(5.);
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

fn game_hero(ui: &mut egui::Ui, app: &mut App, p: Ink, paired: bool) {
    let running = app
        .game_list
        .iter()
        .any(|g| g.pid != 0 && g.exe.eq_ignore_ascii_case(&app.settings.exe));
    card(ui, p, |ui| {
        if paired {
            ui.set_min_height(222.);
        }
        ui.horizontal_wrapped(|ui| {
            eyebrow(ui, p, "01   /   ИГРА");
            if running {
                pill(ui, p, "Запущена", true);
            }
        });
        let title = if app.game.is_empty() {
            "Выбери игру"
        } else {
            &app.game
        };
        ui.label(
            RichText::new(title)
                .size(if ui.available_width() < 370. {
                    25.
                } else {
                    30.
                })
                .strong()
                .color(p.text),
        );
        if !app.settings.exe.is_empty() {
            dim(ui, p, &app.settings.exe);
        }
        ui.add_space(3.);
        let stopping = app.busy && app.stop.load(Ordering::Acquire);
        let label = if stopping {
            "Остановка…"
        } else if app.busy {
            "Остановить"
        } else {
            "Начать озвучку"
        };
        ui.horizontal_wrapped(|ui| {
            if primary_button(
                ui,
                p,
                label,
                !stopping && (app.busy || !app.settings.exe.trim().is_empty()),
            )
            .clicked()
            {
                if app.busy {
                    app.halt()
                } else {
                    app.start()
                }
            }
            if ui
                .add_enabled(!app.busy, egui::Button::new("Выбрать игру").frame(false))
                .clicked()
            {
                app.ui_prefs.page = Page::Games;
            }
        });
        ui.add_space(1.);
        ui.separator();
        ui.label(RichText::new(&app.status).color(p.text).size(12.).strong());
        if !app.phase.trim().is_empty() && app.phase != app.status {
            dim(ui, p, &app.phase);
        }
    });
}

fn sound_art(ui: &mut egui::Ui, app: &mut App, paired: bool) {
    // The sculpture is decorative. It never presents estimated waveform amplitude or fake levels.
    let onyx = C::from_gray(25);
    egui::Frame::new()
        .fill(onyx)
        .stroke(Stroke::new(1.0_f32, C::from_gray(54)))
        .shadow(egui::epaint::Shadow {
            offset: [0, 2],
            blur: 10,
            spread: 0,
            color: C::from_black_alpha(20),
        })
        .inner_margin(15)
        .corner_radius(19)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            if paired {
                ui.set_min_height(222.);
            }
            ui.label(
                RichText::new("02   /   ЗВУК")
                    .size(10.)
                    .strong()
                    .color(C::from_gray(203)),
            );
            let active = app.playback_active
                && !app.ui_prefs.reduced_motion
                && ui.ctx().input(|i| i.viewport().focused.unwrap_or(false));
            crate::ui_art::orbital(ui, active, if paired { 141. } else { 106. });
            let playing = app.playback_active && !app.live_voice.trim().is_empty();
            let voice = if playing {
                &app.live_voice
            } else {
                &app.settings.voice
            };
            let name = voice.split('·').next().unwrap_or(voice).trim();
            ui.label(
                RichText::new(if name.is_empty() {
                    "Не назначен"
                } else {
                    name
                })
                .size(23.)
                .strong()
                .color(C::WHITE),
            );
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(if playing {
                        "Сейчас звучит"
                    } else {
                        "Голос по умолчанию"
                    })
                    .size(11.)
                    .color(C::from_gray(201)),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let pick = egui::Button::new(
                        RichText::new("Голоса").size(11.).strong().color(C::WHITE),
                    )
                    .corner_radius(13)
                    .fill(C::from_gray(48))
                    .stroke(Stroke::new(1.0_f32, C::from_gray(84)));
                    if ui.add(pick).clicked() {
                        app.ui_prefs.page = Page::Voices;
                    }
                });
            });
        });
    ui.add_space(4.);
}

fn dialogue_panel(ui: &mut egui::Ui, app: &App, p: Ink, paired: bool) {
    card(ui, p, |ui| {
        if paired {
            ui.set_min_height(125.);
        }
        ui.horizontal_wrapped(|ui| {
            eyebrow(ui, p, "03   /   СУБТИТРЫ");
            if app.playback_active {
                let active = !app.ui_prefs.reduced_motion
                    && ui.ctx().input(|i| i.viewport().focused.unwrap_or(false));
                waveform(ui, p, active);
            }
        });
        heading(ui, p, "Последняя реплика");
        if app.live_text.trim().is_empty() {
            dim(
                ui,
                p,
                if app.busy {
                    "Ожидаем субтитры в окне игры."
                } else {
                    "Открой сцену с субтитрами и включи озвучку."
                },
            );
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
            });
            ui.label(RichText::new(&app.live_text).size(16.).color(p.text));
        }
    });
}

fn metrics_panel(ui: &mut egui::Ui, app: &App, p: Ink, short: bool) {
    let metrics = [
        (
            "Распознавание",
            if app.ocr_ms > 0. {
                format!("{:.0} мс", app.ocr_ms)
            } else {
                "—".into()
            },
            "Последний измеренный цикл OCR.",
        ),
        (
            "До вывода",
            if app.tts_ms > 0. {
                format!("{:.2} с", app.tts_ms / 1000.)
            } else {
                "—".into()
            },
            "Последнее измерение от обработки до аудиовыхода.",
        ),
        (
            "Фрагменты",
            app.spoken.to_string(),
            "Число завершённых фрагментов с начала сеанса.",
        ),
        (
            "Кэш",
            if app.cache_bytes > 0 && app.cache_bytes < 52_429 {
                "<0,1 МБ".into()
            } else {
                format!("{:.1} МБ", app.cache_bytes as f64 / 1048576.)
            },
            "Объём сохранённых локальных реплик.",
        ),
    ];
    card(ui, p, |ui| {
        eyebrow(ui, p, "04   /   ПОКАЗАТЕЛИ");
        let cols = if short || ui.available_width() < 470. {
            2
        } else {
            4
        };
        for (row, group) in metrics.chunks(cols).enumerate() {
            if row > 0 {
                ui.separator();
            }
            ui.columns(cols, |cells| {
                for (cell, (label, value, detail)) in cells.iter_mut().zip(group.iter()) {
                    cell.spacing_mut().item_spacing.y = 1.;
                    cell.label(
                        RichText::new(value)
                            .size(if short { 20. } else { 22. })
                            .strong()
                            .color(p.text),
                    )
                    .on_hover_text(*detail);
                    cell.label(RichText::new(*label).size(11.).color(p.dim))
                        .on_hover_text(*detail);
                }
            });
        }
    });
}

fn cast_overview(ui: &mut egui::Ui, app: &mut App, p: Ink) {
    card(ui, p, |ui| {
        ui.set_min_height(102.);
        ui.horizontal_wrapped(|ui| {
            eyebrow(ui, p, "05   /   ПЕРСОНАЖИ");
            pill(ui, p, &app.settings.voice_map.len().to_string(), true);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("Все голоса").clicked() {
                    app.ui_prefs.page = Page::Voices;
                }
            });
        });
        if app.settings.voice_map.is_empty() {
            dim(ui, p, "Голос закрепится за персонажем при первой реплике.");
        } else {
            for (name, voice) in app.settings.voice_map.iter().take(2) {
                ui.horizontal_wrapped(|ui| {
                    let initial = name
                        .chars()
                        .next()
                        .unwrap_or('?')
                        .to_uppercase()
                        .collect::<String>();
                    let (r, _) = ui.allocate_exact_size(egui::vec2(29., 29.), egui::Sense::hover());
                    ui.painter().circle_filled(r.center(), 14.5, p.raised);
                    ui.painter().text(
                        r.center(),
                        egui::Align2::CENTER_CENTER,
                        initial,
                        egui::FontId::proportional(14.),
                        p.text,
                    );
                    ui.label(RichText::new(name).color(p.text).strong());
                    dim(ui, p, voice);
                });
            }
        }
    });
}
fn recent_overview(ui: &mut egui::Ui, app: &mut App, p: Ink) {
    card(ui, p, |ui| {
        ui.set_min_height(102.);
        ui.horizontal_wrapped(|ui| {
            eyebrow(ui, p, "06   /   СОБЫТИЯ");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("Журнал").clicked() {
                    app.ui_prefs.page = Page::History;
                }
            });
        });
        if app.logs.is_empty() {
            dim(ui, p, "Здесь появятся последние события сеанса.");
        } else {
            for log in app.logs.iter().rev().take(2) {
                let short = log.chars().take(85).collect::<String>();
                let clipped = if short.len() < log.len() {
                    format!("{short}…")
                } else {
                    short
                };
                ui.label(RichText::new(clipped).color(p.text).size(12.))
                    .on_hover_text(log);
            }
        }
    });
}
fn session(ui: &mut egui::Ui, app: &mut App, p: Ink) {
    let width = ui.available_width();
    if width >= 600. {
        // Use sequential child UIs: start/stop and opening voices both modify app state.
        let gap = ui.spacing().item_spacing.x;
        let left = ((width - gap) * 0.59).floor();
        let right = width - gap - left;
        ui.horizontal_top(|ui| {
            let layout = egui::Layout::top_down(egui::Align::Min);
            ui.allocate_ui_with_layout(egui::vec2(left, 0.), layout, |ui| {
                ui.set_width(left);
                game_hero(ui, app, p, true);
            });
            ui.allocate_ui_with_layout(egui::vec2(right, 0.), layout, |ui| {
                ui.set_width(right);
                sound_art(ui, app, true);
            });
        });
        split_row(
            ui,
            0.59,
            |ui| dialogue_panel(ui, app, p, true),
            |ui| metrics_panel(ui, app, p, true),
        );
        ui.horizontal_top(|ui| {
            let layout = egui::Layout::top_down(egui::Align::Min);
            ui.allocate_ui_with_layout(egui::vec2(left, 0.), layout, |ui| {
                ui.set_width(left);
                cast_overview(ui, app, p);
            });
            ui.allocate_ui_with_layout(egui::vec2(right, 0.), layout, |ui| {
                ui.set_width(right);
                recent_overview(ui, app, p);
            });
        });
    } else {
        game_hero(ui, app, p, false);
        dialogue_panel(ui, app, p, false);
        sound_art(ui, app, false);
        metrics_panel(ui, app, p, false);
        cast_overview(ui, app, p);
        recent_overview(ui, app, p);
    }
}
fn busy_hint(ui: &mut egui::Ui, app: &App, p: Ink) {
    if app.busy {
        dim(ui,p,"Чтобы изменить профиль или запустить проверку, сначала останови озвучку на странице «Сеанс».");
    }
}
fn games(ui: &mut egui::Ui, app: &mut App, p: Ink) {
    busy_hint(ui, app, p);
    card(ui, p, |ui| {
        ui.horizontal_wrapped(|ui| {
            heading(ui, p, "Каталог");
            pill(ui, p, &format!("{} игр", app.game_list.len()), false);
            if ui
                .add_enabled(!app.busy, egui::Button::new("Обновить список"))
                .clicked()
            {
                installed(app.root.clone(), app.game_tx.clone());
            }
        });
        ui.add(
            egui::TextEdit::singleline(&mut app.search)
                .hint_text("Найти по названию или процессу")
                .desired_width(f32::INFINITY),
        );
        let q = app.search.trim().to_lowercase();
        let mut pick = None;
        let choices = app
            .game_list
            .iter()
            .filter(|g| g.name.to_lowercase().contains(&q) || g.exe.to_lowercase().contains(&q))
            .collect::<Vec<_>>();
        let mut shown = false;
        ui.add_enabled_ui(!app.busy, |ui| {
            egui::ComboBox::from_id_salt("gv_catalog")
                .width(ui.available_width())
                .selected_text(&app.game)
                .show_ui(ui, |ui| {
                    for g in &choices {
                        let tag = if g.pid != 0 {
                            "Запущена"
                        } else {
                            &g.source
                        };
                        let text = format!("{} · {}", g.name, tag);
                        if ui
                            .selectable_label(g.exe.eq_ignore_ascii_case(&app.settings.exe), text)
                            .clicked()
                        {
                            pick = Some((*g).clone());
                        }
                    }
                });
            shown = !choices.is_empty();
        });
        if !shown {
            dim(ui, p, "Нет совпадений. Можно указать имя процесса вручную.");
        }
        if let Some(g) = pick {
            app.select(&g);
        }
        if app.ui_prefs.exe_source != app.settings.exe {
            app.ui_prefs.exe_source = app.settings.exe.clone();
            app.ui_prefs.exe_draft = app.settings.exe.clone();
            app.preview = None;
            app.preview_text.clear();
        }
        let old = app.settings.exe.clone();
        ui.add_enabled_ui(!app.busy, |ui| {
            dim(ui, p, "Имя процесса игры");
            ui.add(
                egui::TextEdit::singleline(&mut app.ui_prefs.exe_draft)
                    .hint_text("Game.exe")
                    .desired_width(f32::INFINITY),
            );
            let exe = app.ui_prefs.exe_draft.trim();
            let valid = exe.to_ascii_lowercase().ends_with(".exe")
                && exe.len() > 4
                && !exe.contains(['/', '\\', ':', '\0']);
            let edited = !exe.eq_ignore_ascii_case(&old);
            if ui
                .add_enabled(valid && edited, egui::Button::new("Выбрать процесс"))
                .clicked()
            {
                let exe = exe.to_owned();
                let g = app
                    .game_list
                    .iter()
                    .find(|g| g.exe.eq_ignore_ascii_case(&exe))
                    .cloned()
                    .unwrap_or_else(|| Game {
                        name: exe[..exe.len() - 4].to_owned(),
                        exe,
                        pid: 0,
                        source: "Вручную".into(),
                    });
                app.select(&g);
            }
            if edited && !valid {
                dim(
                    ui,
                    p,
                    "Укажи имя файла с расширением .exe, без пути к папке.",
                );
            }
        });
    });
    card(ui, p, |ui| {
        eyebrow(ui, p, "РАСПОЗНАВАНИЕ");
        heading(ui, p, "Область субтитров");
        dim(
            ui,
            p,
            "Координаты и размеры задаются в долях окна игры: от 0 до 1.",
        );
        ui.add_enabled_ui(!app.busy, |ui| {
            let mut changed = false;
            ui.horizontal_wrapped(|ui| {
                for (i, label) in ["Слева", "Сверху", "Ширина", "Высота"]
                    .into_iter()
                    .enumerate()
                {
                    ui.vertical(|ui| {
                        dim(ui, p, label);
                        let limit = match i {
                            2 => (1. - app.settings.region[0]).max(0.01),
                            3 => (1. - app.settings.region[1]).max(0.01),
                            _ => 0.99,
                        };
                        let low = if i < 2 { 0. } else { 0.01 };
                        let response = ui.add(
                            egui::DragValue::new(&mut app.settings.region[i])
                                .range(low..=limit)
                                .speed(0.002)
                                .max_decimals(3),
                        );
                        changed |= response.drag_stopped()
                            || response.lost_focus()
                            || (response.changed() && !response.dragged() && !response.has_focus());
                    });
                }
            });
            if changed {
                app.settings.region[2] =
                    app.settings.region[2].clamp(0.01, (1. - app.settings.region[0]).max(0.01));
                app.settings.region[3] =
                    app.settings.region[3].clamp(0.01, (1. - app.settings.region[1]).max(0.01));
                app.persist();
            }
            ui.horizontal_wrapped(|ui| {
                if ui.button("Сбросить область").clicked() {
                    app.settings.region = if app.settings.name_line { MTA } else { DEFAULT };
                    app.persist();
                }
                if ui.button("Снимок и OCR через 3 с").clicked() {
                    app.preview = None;
                    app.preview_text =
                        "Переключись в окно игры. Снимок будет сделан через 3 секунды.".into();
                    engine::preview(
                        app.settings.exe.clone(),
                        app.settings.region,
                        app.tx.clone(),
                    );
                }
            });
        });
        if let Some(tex) = &app.preview {
            let size = tex.size_vec2();
            let f = (ui.available_width() / size.x.max(1.))
                .min(190. / size.y.max(1.))
                .min(1.);
            ui.add(egui::Image::new(tex).fit_to_exact_size(size * f));
        }
        if !app.preview_text.trim().is_empty() {
            dim(ui, p, &app.preview_text);
        }
    });
}
fn voice_select(ui: &mut egui::Ui, id: &str, value: &mut String) -> bool {
    let mut dirty = false;
    egui::ComboBox::from_id_salt(id)
        .width(ui.available_width())
        .selected_text(value.as_str())
        .show_ui(ui, |ui| {
            for (name, _) in tts::VOICES {
                dirty |= ui.selectable_value(value, name.into(), name).changed();
            }
        });
    dirty
}
fn voices(ui: &mut egui::Ui, app: &mut App, p: Ink) {
    busy_hint(ui, app, p);
    card(ui, p, |ui| {
        eyebrow(ui, p, "ЛОКАЛЬНЫЙ СИНТЕЗ");
        heading(ui, p, "Голос для реплик без имени");
        dim(ui, p, format!("Настройки игры: {}", app.game));
        ui.add_enabled_ui(!app.busy, |ui| {
            if voice_select(ui, "gv_default_voice", &mut app.settings.voice) {
                app.persist();
            }
            if ui.button("Послушать пример").clicked() {
                app.test_voice();
            }
        });
    });
    card(ui, p, |ui| {
        heading(ui, p, "Голоса персонажей");
        dim(ui,p,"Автоподбор по имени и речи; если неясно — женский голос. Закреплённое назначение сохраняется до ручного изменения.");
        ui.add_enabled_ui(!app.busy, |ui| {
            ui.add(
                egui::TextEdit::singleline(&mut app.speaker)
                    .hint_text("Имя персонажа из субтитров")
                    .desired_width(f32::INFINITY),
            );
            voice_select(ui, "gv_character_voice", &mut app.mapping);
            let name = dialog::normalize(&app.speaker);
            if ui
                .add_enabled(
                    !name.trim().is_empty(),
                    egui::Button::new("Сохранить назначение"),
                )
                .clicked()
            {
                app.settings.voice_map.insert(name, app.mapping.clone());
                app.persist();
            }
        });
        if !app.settings.voice_map.is_empty() {
            ui.separator();
            let mut reset = None;
            for (name, voice) in &app.settings.voice_map {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(name).color(p.text).strong());
                    dim(ui, p, voice);
                    if ui.add_enabled(!app.busy, egui::Button::new("Авто"))
                        .on_hover_text("Сбросить закрепление: при следующей реплике выбрать голос заново")
                        .clicked() {
                        reset = Some(name.clone());
                    }
                });
            }
            if let Some(name) = reset {
                app.settings.voice_map.remove(&name);
                app.persist();
            }
        } else {
            dim(ui, p, "Закреплённых голосов пока нет.");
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
        ui.add_enabled_ui(!app.busy, |ui| {
            egui::ComboBox::from_id_salt("gv_output")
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
            dim(
                ui,
                p,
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
            apply_theme(ui.ctx(), &app.ui_prefs);
            if let Err(e) = app.ui_prefs.save(&app.root) {
                app.status = format!("Не удалось сохранить оформление: {e}");
                app.logs.push(app.status.clone());
            }
        }
    });
}
fn history(ui: &mut egui::Ui, app: &mut App, p: Ink) {
    card(ui, p, |ui| {
        ui.horizontal_wrapped(|ui| {
            heading(ui, p, "Журнал");
            pill(ui, p, &app.logs.len().to_string(), false);
            if ui
                .add_enabled(!app.logs.is_empty(), egui::Button::new("Очистить журнал"))
                .clicked()
            {
                app.logs.clear();
            }
        });
        if app.logs.is_empty() {
            dim(
                ui,
                p,
                "Пока нет записей. Распознанные реплики и сообщения движка появятся здесь.",
            );
        }
        for item in app.logs.iter().rev() {
            ui.separator();
            ui.label(RichText::new(item).color(p.text));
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
        prefs.reduced_motion = false;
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
