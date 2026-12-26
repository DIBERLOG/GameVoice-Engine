//! Optional CPU-only preview from egui's actual draw meshes. Used only in
//! tests, never in the app or games. It approximates the GPU renderer.
use super::{ui, App};
use eframe::egui::{
    self,
    epaint::{ImageData, Primitive},
    Color32, ColorImage, Pos2, TextureId,
};
use std::collections::HashMap;
use std::io::Write;
use std::path::Path;

fn cross(a: Pos2, b: Pos2, c: Pos2) -> f32 {
    (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x)
}
fn render(ctx: &egui::Context, output: egui::FullOutput, width: usize, height: usize, path: &Path) {
    let mut textures = HashMap::<TextureId, ColorImage>::new();
    for (id, delta) in output.textures_delta.set {
        let ImageData::Color(img) = delta.image;
        if let Some([x, y]) = delta.pos {
            if let Some(target) = textures.get_mut(&id) {
                for iy in 0..img.size[1] {
                    let i = (y + iy) * target.size[0] + x;
                    let j = iy * img.size[0];
                    target.pixels[i..i + img.size[0]]
                        .copy_from_slice(&img.pixels[j..j + img.size[0]]);
                }
            }
        } else {
            textures.insert(id, (*img).clone());
        }
    }
    let mut pixels = vec![[0u8, 0, 0]; width * height];
    for clipped in ctx.tessellate(output.shapes, output.pixels_per_point) {
        let Primitive::Mesh(mesh) = clipped.primitive else {
            continue;
        };
        let clip = clipped.clip_rect;
        let texture = textures.get(&mesh.texture_id);
        for triangle in mesh.indices.as_chunks::<3>().0 {
            let v = [
                mesh.vertices[triangle[0] as usize],
                mesh.vertices[triangle[1] as usize],
                mesh.vertices[triangle[2] as usize],
            ];
            let a = v[0].pos;
            let b = v[1].pos;
            let c = v[2].pos;
            let area = cross(a, b, c);
            if area.abs() < 0.00001 {
                continue;
            }
            let x0 = a.x.min(b.x).min(c.x).max(clip.min.x).floor().max(0.) as usize;
            let y0 = a.y.min(b.y).min(c.y).max(clip.min.y).floor().max(0.) as usize;
            let x1 = a.x.max(b.x).max(c.x).min(clip.max.x).ceil().max(0.) as usize;
            let y1 = a.y.max(b.y).max(c.y).min(clip.max.y).ceil().max(0.) as usize;
            let rgba = [
                v[0].color.to_array(),
                v[1].color.to_array(),
                v[2].color.to_array(),
            ];
            for y in y0.min(height)..y1.min(height) {
                for x in x0.min(width)..x1.min(width) {
                    let point = egui::pos2(x as f32 + 0.5, y as f32 + 0.5);
                    if !clip.contains(point) {
                        continue;
                    }
                    let w = [
                        cross(b, c, point) / area,
                        cross(c, a, point) / area,
                        cross(a, b, point) / area,
                    ];
                    if w.iter().any(|t| *t < 0.) {
                        continue;
                    }
                    let uv = v[0].uv.to_vec2() * w[0]
                        + v[1].uv.to_vec2() * w[1]
                        + v[2].uv.to_vec2() * w[2];
                    let tex = if let Some(img) = texture {
                        let tx = (uv.x * img.size[0] as f32)
                            .floor()
                            .clamp(0., (img.size[0] - 1) as f32)
                            as usize;
                        let ty = (uv.y * img.size[1] as f32)
                            .floor()
                            .clamp(0., (img.size[1] - 1) as f32)
                            as usize;
                        img.pixels[ty * img.size[0] + tx].to_array()
                    } else {
                        Color32::WHITE.to_array()
                    };
                    let mut src = [0f32; 4];
                    for j in 0..4 {
                        src[j] = (rgba[0][j] as f32 * w[0]
                            + rgba[1][j] as f32 * w[1]
                            + rgba[2][j] as f32 * w[2])
                            * tex[j] as f32
                            / 255.;
                    }
                    let alpha = src[3] / 255.;
                    for j in 0..3 {
                        pixels[y * width + x][j] =
                            (src[j] + pixels[y * width + x][j] as f32 * (1. - alpha))
                                .clamp(0., 255.) as u8;
                    }
                }
            }
        }
    }
    let mut f = std::io::BufWriter::new(std::fs::File::create(path).unwrap());
    write!(f, "P6\n{width} {height}\n255\n").unwrap();
    for pixel in pixels {
        f.write_all(&pixel).unwrap();
    }
    f.flush().unwrap();
}
#[test]
fn export_headless_session_preview_when_requested() {
    let Some(dir) = std::env::var_os("GAMEVOICE_SNAPSHOT_DIR") else {
        return;
    };
    let dir = std::path::PathBuf::from(dir);
    std::fs::create_dir_all(&dir).unwrap();
    let fixture = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(900., 360.),
        )),
        ..Default::default()
    };
    let output = ctx.run(raw, |ctx| {
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(Color32::from_rgb(27, 31, 42)))
            .show(ctx, |ui| {
                crate::ui_art::orbital(ui, false, 360.);
            });
    });
    render(&ctx, output, 900, 360, &dir.join("orbit.ppm"));
    use ui::Page::*;
    for (name, page, light, width, height, playing) in [
        ("light", Session, true, 1180, 810, true),
        ("dark", Session, false, 1180, 810, true),
        ("idle", Session, true, 1180, 810, false),
        ("games", Games, false, 1180, 810, false),
        ("voices", Voices, true, 1180, 810, false),
        ("settings", Settings, false, 860, 600, false),
        ("compact", Session, true, 580, 460, false),
        ("narrow", Session, false, 860, 600, true),
        ("history", History, true, 860, 600, false),
        ("diagnostics", Diagnostics, false, 860, 600, false),
    ] {
        let ctx = egui::Context::default();
        let mut app = App::fixture(fixture.path().into());
        app.ui_prefs =
            serde_json::from_value(serde_json::json!({"light":light,"reduced_motion":true}))
                .unwrap();
        app.ui_prefs.page = page;
        if playing {
            app.activity = super::Activity::Dubbing;
            app.playback_active = true;
            app.live_text =
                "Слышишь? За перевалом уже гудят моторы. Нужно успеть до рассвета.".into();
            app.settings
                .voice_map
                .insert("механик".into(), super::tts::VOICES[4].0.into());
            app.logs = vec![
                "Механик · Ryan · Я проверю двигатель.".into(),
                "Голос закреплён за комиссаром".into(),
            ];
        } else {
            app.status = "Озвучка выключена".into();
            app.phase.clear();
            app.reset_dialogue();
            app.logs.clear();
            if name == "history" {
                app.logs = vec![
                    "Проверка звука завершена".into(),
                    "Голос закреплён за комиссаром".into(),
                ];
            }
        }
        if name == "compact" || name == "settings" {
            app.settings.output_device =
                "Динамики и наушники (USB Audio Device Windows High Definition Audio)".into();
        }
        ui::apply_theme(&ctx, &app.ui_prefs);
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(width as f32, height as f32),
            )),
            ..Default::default()
        };
        let mut output = ctx.run(raw.clone(), |ctx| ui::show(&mut app, ctx));
        output.append(ctx.run(raw, |ctx| ui::show(&mut app, ctx)));
        render(
            &ctx,
            output,
            width,
            height,
            &dir.join(format!("{name}.ppm")),
        );
    }
}
