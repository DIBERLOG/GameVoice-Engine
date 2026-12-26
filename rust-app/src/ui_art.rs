//! The session artwork is generated locally. Project the glass and metal once,
//! then animate a single glint along the visible portion of the orbit.
use eframe::egui::{self, epaint::Mesh, Color32, ColorImage, Pos2, Rect, Shape, Vec2};
use std::f32::consts::TAU;

const TILT: f32 = 0.34;
const FLATTEN: f32 = 0.335;
const INNER: f32 = 1.48;
const OUTER: f32 = 1.93;
const TRACE: f32 = 2.16;
const SPAN: f32 = 4.7;
type Rgb = [f32; 3];

fn mix(a: Rgb, b: Rgb, amount: f32) -> Rgb {
    let k = amount.clamp(0., 1.);
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * k)
}
fn glow(x: f32, width: f32) -> f32 {
    (-(x / width).powi(2)).exp()
}

// Screen coordinates in sphere radii. The circular cross-section gives the
// front normal directly, without triangle seams near the silhouette.
fn glass(p: Vec2, local: Vec2) -> Rgb {
    let z = (1. - p.length_sq()).max(0.).sqrt();
    let light = (-0.49 * p.x - 0.72 * p.y + 0.49 * z).clamp(0., 1.);
    let mut c = mix([96., 16., 31.], [255., 82., 14.], light.sqrt());
    c = mix(c, [255., 194., 103.], light.powi(3));
    // The amber core directs light toward the lower, opposite edge.
    let caustic = (0.32 * p.x + 0.86 * p.y + 0.22).max(0.);
    c = mix(c, [255., 91., 16.], caustic * glow(z - 0.64, 0.42) * 1.7);
    c = mix(c, [255., 207., 100.], caustic * glow(z - 0.47, 0.19));
    // Occlusion and the reflected edge follow the projected curve of the ring.
    let edge = local.y - FLATTEN * (INNER * INNER - local.x * local.x).sqrt();
    c = mix(c, [77., 9., 24.], glow(edge - 0.20, 0.085) * 0.61);
    c = mix(c, [255., 195., 111.], glow(edge + 0.07, 0.026) * 0.24 * z);
    // A broad studio light, a second narrow reflection and a bright rim.
    let x = p.x * 0.8 - p.y * 0.6;
    let y = p.x * 0.6 + p.y * 0.8;
    let band = y + 0.73 - 0.46 * x * x;
    let highlight = glow(band, 0.104) * glow(x + 0.03, 0.41);
    c = mix(
        c,
        [255., 252., 228.],
        highlight * 1.12 + light.powi(26) * 0.32,
    );
    c = mix(
        c,
        [255., 242., 199.],
        glow(band - 0.19, 0.029) * glow(x + 0.18, 0.17) * 0.63,
    );
    c = mix(
        c,
        [255., 255., 246.],
        glow(band - 0.193, 0.022) * glow(x + 0.38, 0.032),
    );
    c = mix(
        c,
        [255., 241., 202.],
        glow(z - 0.33, 0.048) * glow(p.x - 0.91, 0.11) * 0.78,
    );
    c = mix(c, [255., 159., 93.], (1. - z).powi(4));
    mix(c, [255., 235., 184.], glow(z, 0.17) * 0.87)
}

// The ring is a shallow annulus. Its polished surface and its vertical edge
// see different parts of the studio lighting and the adjacent amber glass.
fn metal(u: f32, t: f32, front: bool) -> Rgb {
    let x = u + 0.10 * (t - 0.5);
    let diffuse = 0.34 + 0.24 * (x * 8. + t * 1.2).cos();
    let mut c = mix([17., 21., 37.], [195., 203., 226.], diffuse);
    if front {
        c = mix(c, [255., 113., 38.], glow(x, 0.48) * (1.25 - 0.85 * t));
        c = mix(c, [255., 231., 185.], glow(x + 0.12, 0.14) * (1. - t));
    } else {
        c = mix(c, [78., 38., 41.], glow(x - 0.31, 0.44));
    }
    let lights = glow(x + 0.74, 0.18) + glow(x - 0.65, 0.19) + 0.75 * glow(x + 0.93, 0.048);
    c = mix(c, [255., 245., 231.], lights);
    c = mix(
        c,
        [23., 26., 41.],
        glow(x - 0.93, 0.032) * 0.80 + glow(t - 0.76, 0.032) * 0.63,
    );
    c = mix(c, [255., 174., 110.], glow(t - 0.85, 0.045) * 0.8);
    let bevel = glow(t - 0.03, 0.065) + glow(t - 0.98, 0.055);
    mix(c, [255., 245., 225.], bevel * (0.66 + lights))
}

fn sample(p: Vec2, rotation: egui::emath::Rot2) -> Color32 {
    let local = rotation * p;
    let front = local.y >= 0.;
    let in_sphere = p.length_sq() <= 1.;
    let opaque = |[r, g, b]: Rgb| Color32::from_rgb(r as u8, g as u8, b as u8);
    if front || !in_sphere {
        let radius = egui::vec2(local.x, local.y / FLATTEN).length();
        if (INNER..=OUTER).contains(&radius) {
            return opaque(metal(
                local.x / radius,
                (radius - INNER) / (OUTER - INNER),
                front,
            ));
        }
        let edge = if front { OUTER } else { INNER };
        if local.x.abs() < edge {
            let v = (edge * edge - local.x * local.x).sqrt() * FLATTEN;
            let depth = (local.y - if front { v } else { -v }) / 0.062;
            if (0.0..1.).contains(&depth) {
                let x = local.x / edge;
                let side = mix(
                    [15., 17., 29.],
                    [164., 168., 192.],
                    0.22 + glow(x + 0.78, 0.085) + glow(x - 0.56, 0.18),
                );
                let bounce = mix(side, [240., 94., 39.], glow(x - 0.14, 0.34) * 0.6);
                return opaque(mix(
                    bounce,
                    [255., 208., 160.],
                    glow(depth - 0.88, 0.13) * 0.74,
                ));
            }
        }
        // A fine outer orbit with constant screen thickness, even at grazing angles.
        let slope = if radius > 0. {
            local.y / (radius * FLATTEN)
        } else {
            0.
        };
        let distance = (radius - TRACE) / (1. + (1. / FLATTEN.powi(2) - 1.) * slope * slope).sqrt();
        let coverage = (1. - distance.abs() / 0.019).max(0.);
        if coverage > 0. {
            return Color32::from_rgba_unmultiplied(255, 184, 121, (coverage * 216.) as u8);
        }
    }
    if in_sphere {
        return opaque(glass(p, local));
    }
    let fade = (1. - (p.y * 4. / SPAN).powi(4)).max(0.);
    let halo = glow(p.length() - 1., 0.47) * fade;
    Color32::from_rgba_unmultiplied(255, 102, 28, (halo * 49.) as u8)
}

fn orbit_image(height: usize) -> ColorImage {
    let w = height * 2;
    let mut image = ColorImage::filled([w, height], Color32::TRANSPARENT);
    let rotation = egui::emath::Rot2::from_angle(TILT);
    // Average subpixels at the actual display density so the fine orbit and
    // rim stay smooth without depending on the backend's minification filter.
    let n = if height <= 160 { 4 } else { 2 };
    for (i, pixel) in image.pixels.iter_mut().enumerate() {
        let xy = egui::vec2((i % w) as f32, (i / w) as f32);
        let mut sum = [0u32; 4];
        for y in 0..n {
            for x in 0..n {
                let offset = egui::vec2(x as f32 + 0.5, y as f32 + 0.5) / n as f32;
                let point = ((xy + offset) / w as f32 - egui::vec2(0.5, 0.25)) * SPAN;
                let color = sample(point, rotation);
                for (s, v) in sum.iter_mut().zip(color.to_array()) {
                    *s += v as u32;
                }
            }
        }
        let [r, g, b, a] = sum.map(|v| ((v + n * n / 2) / (n * n)) as u8);
        *pixel = Color32::from_rgba_premultiplied(r, g, b, a);
    }
    image
}

// Thin ribbons fade at both edges. Their geometry does not represent signal levels.
fn mesh_for(rect: Rect) -> Mesh {
    let mut mesh = Mesh::default();
    for row in 0..21 {
        let k = row as f32 / 20.;
        for i in 0..=120 {
            let u = i as f32 / 120.;
            let a = u * TAU;
            let envelope = (a * 0.5).sin().max(0.);
            let y = (a * 2.15 + k * 3.4).sin() * 0.17
                + (a * 3.7 - k * 2.3).sin() * 0.088
                + (k - 0.5) * 0.32;
            let center = egui::pos2(
                rect.left() + u * rect.width(),
                rect.center().y + rect.height() * y * envelope.sqrt(),
            );
            let alpha = (envelope * (90. - k * 54.)) as u8;
            let color = Color32::from_rgba_unmultiplied(
                255,
                (131. + 60. * k) as u8,
                (74. + 110. * k) as u8,
                alpha,
            );
            let idx = mesh.vertices.len() as u32;
            for offset in [-1., 0., 1.] {
                mesh.colored_vertex(
                    center + egui::vec2(0., offset),
                    if offset == 0. {
                        color
                    } else {
                        Color32::TRANSPARENT
                    },
                );
            }
            if i > 0 {
                for j in [idx, idx + 1] {
                    mesh.add_triangle(j - 3, j - 2, j);
                    mesh.add_triangle(j - 2, j + 1, j);
                }
            }
        }
    }
    mesh
}

fn draw_glint(paint: &egui::Painter, rect: Rect, time: f32) {
    let (sin, cos) = (time * 1.35).sin_cos();
    let at = egui::emath::Rot2::from_angle(-TILT) * egui::vec2(cos, sin * FLATTEN) * TRACE;
    if sin < 0. && at.length_sq() < 1. {
        return;
    }
    let center = rect.center() + at * (rect.width() / SPAN);
    for (r, alpha) in [(12., 12), (8., 27), (5., 56), (3.5, 160)] {
        paint.circle_filled(
            center,
            r,
            Color32::from_rgba_unmultiplied(255, 157, 86, alpha),
        );
    }
    paint.circle_filled(center, 2., Color32::from_rgb(255, 249, 221));
}

pub(super) fn orbital(ui: &mut egui::Ui, active: bool, height: f32) {
    let desired = egui::vec2(ui.available_width(), height.max(84.));
    let (rect, response) = ui.allocate_exact_size(desired, egui::Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }
    let p = ui.painter().with_clip_rect(rect);
    let id = ui.id().with("gv_contours");
    let waves = ui.ctx().data_mut(|d| {
        if let Some((saved, mesh)) = d.get_temp::<(Rect, std::sync::Arc<Mesh>)>(id) {
            if saved == rect {
                return mesh;
            }
        }
        let mesh = std::sync::Arc::new(mesh_for(rect));
        d.insert_temp(id, (rect, mesh.clone()));
        mesh
    });
    p.add(Shape::Mesh(waves));
    let height = rect.height().min(0.5 * rect.width());
    let px = (rect.height() * ui.ctx().pixels_per_point())
        .round()
        .clamp(96., 360.) as usize;
    let tex_id = egui::Id::new("gv_orbit");
    let cached = ui
        .ctx()
        .data_mut(|d| d.get_temp::<egui::TextureHandle>(tex_id))
        .filter(|handle| handle.size()[1] == px);
    let texture = cached.unwrap_or_else(|| {
        let handle =
            ui.ctx()
                .load_texture("voice-orbit", orbit_image(px), egui::TextureOptions::LINEAR);
        ui.ctx().data_mut(|d| d.insert_temp(tex_id, handle.clone()));
        handle
    });
    let art = Rect::from_center_size(rect.center(), egui::vec2(height * 2., height));
    p.image(
        texture.id(),
        art,
        Rect::from_min_max(Pos2::ZERO, egui::pos2(1., 1.)),
        Color32::WHITE,
    );
    if active {
        draw_glint(&p, art, ui.ctx().input(|i| i.time) as f32);
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(33));
    }
    response.on_hover_text("Во время воспроизведения по орбите движется огонёк");
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn finite_mesh_fits_art_region() {
        let r = Rect::from_min_size(Pos2::ZERO, egui::vec2(210., 180.));
        let m = mesh_for(r);
        assert!(m.vertices.len() > 100 && m.indices.len() > 100);
        for v in &m.vertices {
            assert!(v.pos.x.is_finite() && v.pos.y.is_finite() && r.contains(v.pos));
        }
        assert!(m.indices.iter().all(|i| (*i as usize) < m.vertices.len()));
    }

    #[test]
    fn orbit_is_transparent_outside_and_occluded_at_the_back() {
        let image = orbit_image(132);
        let [w, h] = image.size;
        assert_eq!(image[(0, 0)], Color32::TRANSPARENT);
        assert_eq!(image[(w / 2, h / 2)].a(), 255);
        let rotation = egui::emath::Rot2::from_angle(TILT);
        for sign in [-1., 1.] {
            let v = egui::vec2(0., sign * FLATTEN * 1.7);
            let xy = rotation.inverse() * v;
            let [r, g, b] = glass(xy, v);
            let surface = Color32::from_rgb(r as u8, g as u8, b as u8);
            assert_eq!(sample(xy, rotation) == surface, sign < 0.);
        }
    }
}
