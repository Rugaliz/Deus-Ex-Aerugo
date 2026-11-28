//! Debug markers drawn over the software picture: boxes around the pawns in view.

use crate::Session;
use dx_soft::{Camera, Image};

impl Session {
    /// Screen-space boxes (x, y, width, height, is_scripted) of the live pawns in front of the camera and in sight.
    pub fn pawn_boxes(&mut self, cam: &Camera, w: u32, h: u32) -> Vec<(i32, i32, i32, i32, bool)> {
        let ang = |u: i32| (u & 0xFFFF) as f32 * std::f32::consts::TAU / 65536.0;
        let (sp, cp) = ang(cam.pitch).sin_cos();
        let (sy, cy) = ang(cam.yaw).sin_cos();
        let fwd = [cp * cy, cp * sy, sp];
        let right = [-sy, cy, 0.0];
        let up = [-sp * cy, -sp * sy, cp];
        let focal = (w as f32 * 0.5) / dx_vk::world::hor_plus_tan(cam.fov, w as f32 / h.max(1) as f32);
        let pawn = self.vm.reg.class_by_name("Pawn").unwrap();
        let scripted = self.vm.reg.class_by_name("ScriptedPawn");
        let mut out = Vec::new();
        let ids: Vec<u32> = self.vm.live_actors();
        for a in ids {
            let Some(c) = self.vm.class_of(a) else { continue };
            if a == self.player || !self.vm.is_a(c, pawn) || self.vm.mesh_draw(a).is_none() {
                continue;
            }
            let loc = self.vm.location(a);
            let d = [loc[0] - cam.pos[0], loc[1] - cam.pos[1], loc[2] - cam.pos[2]];
            let depth = d[0] * fwd[0] + d[1] * fwd[1] + d[2] * fwd[2];
            if depth < 20.0 || depth > 6000.0 {
                continue;
            }
            if !self.vm.bsp.as_ref().map(|b| b.fast_line_check(loc, cam.pos)).unwrap_or(true) {
                continue;
            }
            let x = d[0] * right[0] + d[1] * right[1] + d[2] * right[2];
            let y = d[0] * up[0] + d[1] * up[1] + d[2] * up[2];
            let (r, hh) = (self.vm.get_prop(a, "CollisionRadius", 0).ok().and_then(|v| v.as_f32()).unwrap_or(17.0), self.vm.get_prop(a, "CollisionHeight", 0).ok().and_then(|v| v.as_f32()).unwrap_or(39.0));
            let (sx, sy_) = (w as f32 * 0.5 + x / depth * focal, h as f32 * 0.5 - y / depth * focal);
            let (bw, bh) = (r * 2.0 / depth * focal, hh * 2.0 / depth * focal);
            let is_scripted = scripted.map(|s| self.vm.is_a(c, s)).unwrap_or(false);
            out.push(((sx - bw * 0.5) as i32, (sy_ - bh * 0.5) as i32, bw.max(2.0) as i32, bh.max(2.0) as i32, is_scripted));
        }
        out
    }

    pub(crate) fn draw_markers(&mut self, cam: &Camera, img: &mut Image) {
        let (w, h) = (img.width as i32, img.height as i32);
        for (x, y, bw, bh, scripted) in self.pawn_boxes(cam, img.width, img.height) {
            let color = if scripted { [255, 140, 30, 255] } else { [200, 200, 200, 255] };
            for t in 0..=1 {
                for i in 0..=bw {
                    plot(img, w, h, x + i, y + t * bh, color);
                }
                for i in 0..=bh {
                    plot(img, w, h, x + t * bw, y + i, color);
                }
            }
        }
    }
}

fn plot(img: &mut Image, w: i32, h: i32, x: i32, y: i32, c: [u8; 4]) {
    if x >= 0 && y >= 0 && x < w && y < h {
        let i = (y * w + x) as usize * 4;
        img.rgba[i..i + 4].copy_from_slice(&c);
    }
}
