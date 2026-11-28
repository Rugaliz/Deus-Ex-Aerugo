//! Third-person items: a pawn's weapon placed on its mesh's weapon triangle while the pawn is drawn, as
//! `DrawActorSprite` and `DrawLodMesh` do.

use crate::Session;

impl Session {
    /// `DrawActorSprite` after drawing a pawn whose mesh has a weapon triangle (a special face: the human meshes):
    /// the pawn's third-person item (`Vm::third_person_item`), once per engine frame for every pawn drawn.
    pub(crate) fn update_third_person(&mut self, drawn: &[u32]) {
        self.third_person.clear();
        let Some(pawn_class) = self.vm.reg.class_by_name("Pawn") else { return };
        for &a in drawn {
            if !self.vm.class_of(a).map(|c| self.vm.is_a(c, pawn_class)).unwrap_or(false) {
                continue;
            }
            let Some(d) = self.vm.mesh_draw(a) else { continue };
            let has_triangle = self.view.mesh_data(&d.mesh).map(|md| !md.lod.special_faces.is_empty()).unwrap_or(false);
            if !has_triangle {
                continue;
            }
            if let Some((item, pose)) = self.vm.third_person_item(a) {
                self.third_person.push((a, item, pose));
            }
        }
    }

    /// The weapon triangle frame `DrawLodMesh` keeps for a pawn drawn as `d` (Render 10b0ea80, the special face's
    /// vertices v0, v1, v2 as `GetFrame` placed them, before `Fatness`): `X = SafeNormal(v1 - v0)`,
    /// `Y = SafeNormal(X x (v0 - v2))`, `Z = Y x X`, origin `(v0 + v2) * 0.5`, all in the view's mirrored coordinates;
    /// here in world terms (a cross product changes sign): `Y = -SafeNormal(X x (v0 - v2))`, `Z = X x Y`. Kept only when
    /// the three vertices' outcodes in `clip` (the frame being drawn) have no side in common. Returns origin, X, Y, Z.
    pub(crate) fn weapon_triangle(&mut self, d: &ue_vm::animation::MeshDraw, clip: Option<&ClipFrame>) -> Option<[[f32; 3]; 4]> {
        let md = self.view.mesh_data(&d.mesh)?;
        let lod = &md.lod;
        let face = lod.special_faces.first()?;
        let pose = dx_vk::actors::posed_vertices(lod, &Self::to_actor_draw(d.clone(), false));
        let get = |k: usize| pose.get(face.wedge[k] as usize).copied();
        let (v0, v1, v2) = (get(0)?, get(1)?, get(2)?);
        if let Some(c) = clip {
            if c.outcode(v0) & c.outcode(v1) & c.outcode(v2) != 0 {
                return None;
            }
        }
        Some(weapon_frame(v0, v1, v2))
    }
}

/// What `DrawLodMesh`'s outcodes need of the frame being drawn: its camera and side slopes.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ClipFrame {
    origin: [f32; 3],
    axes: [[f32; 3]; 3],
    /// `PrjXM`, `PrjYM`, `PrjXP`, `PrjYP`.
    prj: [f32; 4],
}

impl ClipFrame {
    pub(crate) fn of(f: &dx_vis::frame::Frame) -> ClipFrame {
        ClipFrame { origin: f.origin, axes: [f.x_axis, f.y_axis, f.z_axis], prj: [f.prj_xm, f.prj_ym, f.prj_xp, f.prj_yp] }
    }

    /// A world point's outcode (Render 10b0ea80's transform loop): one bit per side the view-space point is outside,
    /// `z PrjXM + x`, `z PrjYM + y`, `z PrjXP - x`, `z PrjYP - y` with the sign bit set (the engine tests the stored
    /// float's sign bit: -0.0 counts).
    pub(crate) fn outcode(&self, p: [f32; 3]) -> u8 {
        let d = [p[0] - self.origin[0], p[1] - self.origin[1], p[2] - self.origin[2]];
        let v: [f32; 3] = std::array::from_fn(|i| d[0] * self.axes[i][0] + d[1] * self.axes[i][1] + d[2] * self.axes[i][2]);
        let side = [v[2] * self.prj[0] + v[0], v[2] * self.prj[1] + v[1], v[2] * self.prj[2] - v[0], v[2] * self.prj[3] - v[1]];
        side.iter().enumerate().fold(0u8, |m, (k, &s)| if s.is_sign_negative() { m | 1 << k } else { m })
    }
}

/// The weapon triangle frame of special vertices `v0`, `v1`, `v2` in world terms (see `Session::weapon_triangle`):
/// origin, X, Y, Z.
fn weapon_frame(v0: [f32; 3], v1: [f32; 3], v2: [f32; 3]) -> [[f32; 3]; 4] {
    let sub = |a: [f32; 3], b: [f32; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    let cross = |a: [f32; 3], b: [f32; 3]| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
    let x = ue_bsp::safe_normal(sub(v1, v0));
    let u = ue_bsp::safe_normal(cross(x, sub(v0, v2)));
    let y = [-u[0], -u[1], -u[2]];
    let z = cross(x, y);
    let mid = [(v0[0] + v2[0]) * 0.5, (v0[1] + v2[1]) * 0.5, (v0[2] + v2[2]) * 0.5];
    [mid, x, y, z]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The engine builds the frame in view space (`ViewCoords`: view = (w.y, -w.z, w.x)): for v0 = 0, v1 = 10 x,
    /// v2 = -5 z the view points are (0,0,0), (0,0,10), (0,5,0); X = (0,0,1), Y = SafeNormal(X x (v0 - v2)) = (1,0,0),
    /// Z = Y x X = (0,-1,0); back in world terms (w = (c, a, -b)) X = +x, Y = +y, Z = +z, origin (0, 0, -2.5).
    #[test]
    fn weapon_frame_as_the_engine_builds_it_in_view_space() {
        let f = weapon_frame([0.0; 3], [10.0, 0.0, 0.0], [0.0, 0.0, -5.0]);
        assert_eq!(f, [[0.0, 0.0, -2.5], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]);
    }

    /// Outcodes against a 90-degree 800 x 600 view looking along +x: a point far left is outside the left side only,
    /// one above the top outside the top only; -0.0 counts as outside (sign bit).
    #[test]
    fn outcodes_of_the_frame_being_drawn() {
        let f = dx_vis::frame::Frame::master([0.0; 3], [0, 0, 0], 90.0, 800, 600);
        let c = ClipFrame::of(&f);
        assert_eq!(c.outcode([100.0, 0.0, 0.0]), 0);
        assert_eq!(c.outcode([100.0, -300.0, 0.0]), 1);
        assert_eq!(c.outcode([100.0, 0.0, 300.0]), 2);
        assert_eq!(c.outcode([100.0, 300.0, 0.0]), 4);
        assert_eq!(c.outcode([100.0, 0.0, -300.0]), 8);
        // exactly on the left edge (z PrjXM + x = 100 - 100 = 0.0, positive zero): inside
        assert_eq!(c.outcode([100.0, -100.0, 0.0]) & 1, 0);
        let side = -0.0f32;
        assert!(side.is_sign_negative());
    }
}
