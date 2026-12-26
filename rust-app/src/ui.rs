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

#[derive(Default, Debug, Serialize, Deserialize)]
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
                0xf3f5f4, 0xe9eeec, 0xffffff, 0xf2f5f3, 0xcdd6d1, 0x18251f, 0x52645b, 0x116c50,
                0xdbeee4, 0xffffff,
            ]
        } else {
            [
                0x151819, 0x1b201f, 0x202624, 0x29302d, 0x39423d, 0xf1f5f1, 0xa9b8af, 0x92e4bb,
                0x2a4035, 0x113224,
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
        w.corner_radius = 7.into();
    }
    style.spacing.item_spacing = egui::vec2(8., 7.);
    style.spacing.button_padding = egui::vec2(11., 6.);
    style.spacing.interact_size.y = 29.;
    style.animation_time = if prefs.reduced_motion { 0. } else { 0.12 };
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
        .stroke(Stroke::new(1.0_f32, p.line))
        .inner_margin(16)
        .corner_radius(14)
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
                ui.painter().circle_filled(center, 10., p.tint);
                for (i, h) in [3., 7., 5.].into_iter().enumerate() {
                    let x = center.x + (i as f32 - 1.) * 4.;
                    ui.painter().line_segment(
                        [egui::pos2(x, center.y - h), egui::pos2(x, center.y + h)],
                        Stroke::new(2.0_f32, p.accent),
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
fn nav_button(ui: &mut egui::Ui, which: Page, current: &mut Page, p: Ink, wide: bool) {
    let selected = *current == which;
    let resp = if wide {
        // A real button retains focus/keyboard behaviour. The matching line icon and label
        // are drawn together to keep navigation alignment independent of system glyphs.
        let w = ui.available_width();
        let resp = ui.add_sized(
            [w, 35.],
            egui::Button::new("").selected(selected).frame(false),
        );
        resp.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::Button, true, which.name())
        });
        if selected || resp.hovered() || resp.has_focus() {
            ui.painter()
                .rect_filled(resp.rect, 8, if selected { p.tint } else { p.raised });
        }
        if resp.has_focus() {
            ui.painter().rect_stroke(
                resp.rect,
                8,
                Stroke::new(1.0_f32, p.accent),
                egui::StrokeKind::Inside,
            );
        }
        let col = if selected { p.accent } else { p.text };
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
                    .color(if selected { p.accent } else { p.text })
                    .size(13.),
            )
            .selected(selected)
            .fill(if selected { p.tint } else { C::TRANSPARENT })
            .stroke(Stroke::NONE)
            .corner_radius(8),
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
                ui.add_space(14.);
                eyebrow(ui, p, "РАБОЧАЯ ОБЛАСТЬ");
                ui.add_space(4.);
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
    egui::CentralPanel::default()
        .frame(egui::Frame::new().fill(p.bg).inner_margin(12))
        .show(ctx, |ui| {
            egui::ScrollArea::vertical()
                .id_salt(("workspace", page as u8))
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.add_space(4.);
                    ui.label(RichText::new(page.name()).size(29.).strong().color(p.text));
                    dim(ui, p, page.intro());
                    ui.add_space(7.);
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
fn session(ui: &mut egui::Ui, app: &mut App, p: Ink) {
    let running = app
        .game_list
        .iter()
        .any(|g| g.pid != 0 && g.exe.eq_ignore_ascii_case(&app.settings.exe));
    card(ui, p, |ui| {
        ui.horizontal_wrapped(|ui| {
            eyebrow(ui, p, "ИГРОВОЙ ПРОФИЛЬ");
            pill(
                ui,
                p,
                if running {
                    "Игра запущена"
                } else {
                    "Выбран в каталоге"
                },
                running,
            );
        });
        ui.label(
            RichText::new(if app.game.is_empty() {
                "Игра не выбрана"
            } else {
                &app.game
            })
            .size(32.)
            .strong()
            .color(p.text),
        );
        dim(ui, p, format!("Аудиовыход: {}", output(app)));
        ui.add_space(5.);
        let stopping = app.busy && app.stop.load(Ordering::Acquire);
        let label = if stopping {
            "Остановка…"
        } else if app.busy {
            "Остановить"
        } else {
            "Начать озвучку"
        };
        let button = egui::Button::new(RichText::new(label).strong().color(p.on))
            .fill(p.accent)
            .stroke(Stroke::NONE)
            .min_size(egui::vec2(200., 44.));
        if ui
            .add_enabled(
                !stopping && (app.busy || !app.settings.exe.trim().is_empty()),
                button,
            )
            .clicked()
        {
            if app.busy {
                app.halt()
            } else {
                app.start()
            }
        }
        ui.separator();
        ui.label(RichText::new(&app.status).color(p.text).strong());
        if !app.phase.is_empty() {
            dim(ui, p, &app.phase);
        }
    });
    card(ui, p, |ui| {
        ui.horizontal_wrapped(|ui| {
            heading(ui, p, "Последний диалог");
            if app.playback_active {
                pill(ui, p, "Воспроизведение", true);
                let motion = !app.ui_prefs.reduced_motion
                    && ui.ctx().input(|i| i.viewport().focused.unwrap_or(false));
                waveform(ui, p, motion);
            }
        });
        if app.live_text.trim().is_empty() {
            dim(
                ui,
                p,
                if app.busy {
                    "Здесь появится распознанная реплика."
                } else {
                    "Запусти озвучку и открой сцену с субтитрами."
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
                    dim(ui, p, format!("Голос: {}", app.live_voice));
                }
            });
            ui.label(RichText::new(&app.live_text).size(17.).color(p.text));
        }
    });
    let metrics = [
        (
            "ЦИКЛ OCR",
            if app.ocr_ms > 0. {
                format!("{:.0} мс", app.ocr_ms)
            } else {
                "—".into()
            },
            "Захват и обработка",
        ),
        (
            "ДО ВЫВОДА",
            if app.tts_ms > 0. {
                format!("{:.2} с", app.tts_ms / 1000.)
            } else {
                "—".into()
            },
            "Передача первой части",
        ),
        ("ФРАГМЕНТЫ", app.spoken.to_string(), "Завершено за сеанс"),
        (
            "КЭШ",
            format!("{:.1} МБ", app.cache_bytes as f64 / 1048576.),
            "Локальное хранилище",
        ),
    ];
    ui.add_space(5.);
    heading(ui, p, "Статистика сеанса");
    if ui.available_width() >= 700. {
        ui.columns(4, |cols| {
            for ((label, value, detail), col) in metrics.iter().zip(cols) {
                metric_tile(col, p, label, value, detail);
            }
        });
    } else {
        for row in metrics.chunks(2) {
            ui.columns(2, |cols| {
                for ((label, value, detail), col) in row.iter().zip(cols) {
                    metric_tile(col, p, label, value, detail);
                }
            });
        }
    }
}

fn metric_tile(ui: &mut egui::Ui, p: Ink, label: &str, value: &str, detail: &str) {
    card(ui, p, |ui| {
        eyebrow(ui, p, label);
        ui.label(RichText::new(value).size(27.).strong().color(p.text));
        dim(ui, p, detail);
    });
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
        dim(ui,p,"Имя из субтитров связывается с одним голосом в этой игре. Назначение можно изменить вручную.");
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
            for (name, voice) in &app.settings.voice_map {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(name).color(p.text).strong());
                    dim(ui, p, voice);
                });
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
        assert!(!p.light && !p.reduced_motion);
        p.light = true;
        p.page = Page::Diagnostics;
        p.exe_draft = "private.exe".into();
        p.save(d.path()).unwrap();
        p.reduced_motion = true;
        p.save(d.path()).unwrap();
        let q = UiPrefs::load(d.path());
        assert!(q.light && q.reduced_motion);
        assert_eq!(q.page, Page::Session);
        assert!(q.exe_draft.is_empty());
        assert_eq!(std::fs::read(game).unwrap(), b"{}");
        std::fs::write(d.path().join("ui.local.json"), b"broken").unwrap();
        assert!(!UiPrefs::load(d.path()).light);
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
}
