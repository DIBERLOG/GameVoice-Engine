//! Original procedural monochrome "voice orbit" artwork.
//! Static vector mesh, no image asset, shader, capture, or second GPU model.
use eframe::egui::{self, epaint::Mesh, Color32, Pos2, Rect, Shape};
use std::f32::consts::TAU;

#[derive(Clone, Copy)]
struct V3(f32, f32, f32);
impl V3 {
    fn rotate_x(self, a: f32) -> Self {
        let (s, c) = a.sin_cos();
        let Self(x, y, z) = self;
        Self(x, y * c - z * s, y * s + z * c)
    }
    fn rotate_y(self, a: f32) -> Self {
        let (s, c) = a.sin_cos();
        let Self(x, y, z) = self;
        Self(x * c + z * s, y, -x * s + z * c)
    }
    fn rotate_z(self, a: f32) -> Self {
        let (s, c) = a.sin_cos();
        let Self(x, y, z) = self;
        Self(x * c - y * s, x * s + y * c, z)
    }
    fn dot(self, b: Self) -> f32 {
        self.0 * b.0 + self.1 * b.1 + self.2 * b.2
    }
    fn normalize(self) -> Self {
        let k = self.dot(self).sqrt().max(0.0001);
        Self(self.0 / k, self.1 / k, self.2 / k)
    }
}
#[derive(Clone, Copy)]
struct Vertex {
    pos: V3,
    normal: V3,
}
#[derive(Clone, Copy)]
enum Material {
    Ceramic,
    Chrome,
    FineOrbit,
}
struct Face {
    verts: [Vertex; 4],
    depth: f32,
    material: Material,
}

fn face(verts: [Vertex; 4], material: Material) -> Face {
    Face {
        depth: verts.iter().map(|v| v.pos.2).sum::<f32>() * 0.25,
        verts,
        material,
    }
}
fn sphere(u: f32, v: f32) -> Vertex {
    let (su, cu) = u.sin_cos();
    let (sv, cv) = v.sin_cos();
    let n = V3(cv * cu, sv, cv * su);
    Vertex {
        pos: V3(n.0 * 0.43, n.1 * 0.43, n.2 * 0.43),
        normal: n,
    }
}
fn ribbon(u: f32, v: f32, fine: bool) -> Vertex {
    let (su, cu) = u.sin_cos();
    let phase = v + u * 1.6;
    let (sv, cv) = phase.sin_cos();
    let (r, t) = if fine {
        (0.91, 0.023)
    } else {
        (
            0.74 + 0.052 * (u * 3.).sin(),
            0.15 + 0.018 * (u * 3. + 0.7).cos(),
        )
    };
    let radius = r + t * cv;
    let n = V3(cu * cv, su * cv, sv).normalize();
    let pos = V3(
        radius * cu,
        radius * su,
        t * sv * (if fine { 1. } else { 0.70 }),
    );
    let rotate = |p: V3| {
        if fine {
            p.rotate_x(1.11).rotate_y(-0.49).rotate_z(0.35)
        } else {
            p.rotate_x(0.50).rotate_y(0.87).rotate_z(-0.60)
        }
    };
    Vertex {
        pos: rotate(pos),
        normal: rotate(n).normalize(),
    }
}
fn surfaces() -> Vec<Face> {
    let mut faces = Vec::with_capacity(1500);
    for a in 0..44 {
        let u0 = TAU * a as f32 / 44.;
        let u1 = TAU * (a + 1) as f32 / 44.;
        for b in 0..22 {
            let v0 = -std::f32::consts::FRAC_PI_2 + std::f32::consts::PI * b as f32 / 22.;
            let v1 = -std::f32::consts::FRAC_PI_2 + std::f32::consts::PI * (b + 1) as f32 / 22.;
            faces.push(face(
                [
                    sphere(u0, v0),
                    sphere(u1, v0),
                    sphere(u1, v1),
                    sphere(u0, v1),
                ],
                Material::Ceramic,
            ));
        }
    }
    for fine in [true, false] {
        let seg = if fine { 72 } else { 64 };
        let width = if fine { 6 } else { 14 };
        for a in 0..seg {
            let u0 = TAU * a as f32 / seg as f32;
            let u1 = TAU * (a + 1) as f32 / seg as f32;
            for b in 0..width {
                let v0 = TAU * b as f32 / width as f32;
                let v1 = TAU * (b + 1) as f32 / width as f32;
                faces.push(face(
                    [
                        ribbon(u0, v0, fine),
                        ribbon(u1, v0, fine),
                        ribbon(u1, v1, fine),
                        ribbon(u0, v1, fine),
                    ],
                    if fine {
                        Material::FineOrbit
                    } else {
                        Material::Chrome
                    },
                ));
            }
        }
    }
    // Orthographic scene: paint back-to-front for overlap of orbital objects.
    faces.sort_by(|a, b| a.depth.total_cmp(&b.depth));
    faces
}
fn shade(n: V3, material: Material) -> Color32 {
    let light = V3(-0.5, -0.75, 0.8).normalize();
    let half = V3(light.0, light.1, light.2 + 1.).normalize();
    let d = n.dot(light).max(0.);
    let spec = n.dot(half).max(0.);
    let val = match material {
        Material::Ceramic => 94. + 130. * d + 29. * spec.powf(12.),
        Material::Chrome => {
            18. + 128. * d + 103. * spec.powf(10.) + 23. * (n.0 * 6. + n.1 * 2.).sin().abs()
        }
        Material::FineOrbit => 30. + 96. * d + 86. * spec.powf(8.),
    }
    .clamp(0., 255.) as u8;
    Color32::from_gray(val)
}
fn mesh_for(rect: Rect) -> Mesh {
    let mut mesh = Mesh::default();
    let center = rect.center();
    let scale = (rect.width().min(rect.height()) * 0.50).max(0.);
    for f in surfaces() {
        let index = mesh.vertices.len() as u32;
        for v in f.verts {
            let pos = Pos2::new(center.x + scale * v.pos.0, center.y + scale * v.pos.1);
            mesh.colored_vertex(pos, shade(v.normal, f.material));
        }
        mesh.add_triangle(index, index + 1, index + 2);
        mesh.add_triangle(index, index + 2, index + 3);
    }
    mesh
}
pub(super) fn orbital(ui: &mut egui::Ui, active: bool, height: f32) {
    let desired = egui::vec2(ui.available_width(), height.max(84.));
    let (rect, response) = ui.allocate_exact_size(desired, egui::Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }
    // Soft halo; the object is decorative, not a measurement.
    let p = ui.painter().with_clip_rect(rect);
    let r = rect.height().min(rect.width()) * 0.42;
    for i in (0..9).rev() {
        let frac = (i + 1) as f32 / 9.;
        p.circle_filled(
            rect.center(),
            r * frac,
            Color32::from_white_alpha(if active { 3 } else { 2 }),
        );
    }
    // Cache mesh by exact rectangle so the idle display uses no repeated geometry work.
    let id = ui.id().with("gv_orbital_mesh");
    let mut mesh = ui.ctx().data_mut(|d| {
        if let Some((saved, m)) = d.get_temp::<(Rect, Mesh)>(id) {
            if saved == rect {
                return m;
            }
        }
        let m = mesh_for(rect);
        d.insert_temp(id, (rect, m.clone()));
        m
    });
    if active {
        let t = ui.ctx().input(|i| i.time) as f32;
        // A slow breathing motion gated by real audio state. The motion is
        // illustrative, not calculated from the audio waveform.
        let angle = (t * 1.8).sin() * 0.13;
        let scale = 1. + (t * 2.2).sin() * 0.035;
        let (sn, cs) = angle.sin_cos();
        let center = rect.center();
        for v in &mut mesh.vertices {
            let d = v.pos - center;
            v.pos =
                center + egui::vec2((d.x * cs - d.y * sn) * scale, (d.x * sn + d.y * cs) * scale);
        }
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(33));
    }
    p.add(Shape::mesh(mesh));
    response.on_hover_text("Декоративная визуализация темы; не спектр и не уровень громкости");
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
}
