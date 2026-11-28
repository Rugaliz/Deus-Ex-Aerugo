//! Actor lighting for the renderers: `SetupForActor`'s lights and ambient colour of a mesh, and the lights an unlit
//! actor's ray-traced shadow uses.

use crate::Session;

impl Session {
    /// The lights and ambient colour of actor `a` for the renderer (`SetupForActor`): the lights permeating its leaf,
    /// and with `walk` its sprite's leaf lights and fog lights from the main view's visibility pass.
    pub fn mesh_lighting(&mut self, a: u32, walk: bool) -> dx_soft::MeshLighting {
        let l = self.actor_lighting(a, walk);
        // the fog lights (`PF_RenderFog`), farthest from the camera first along its view axis, with their colour and
        // brightness of the moment as the fog maps take them
        let mut fog_lights = Vec::new();
        if l.render_fog && !l.fog_lights.is_empty() {
            let cam = self.camera();
            let ang = |u: i32| (u & 0xFFFF) as f32 * std::f32::consts::TAU / 65536.0;
            let (sp, cp) = ang(cam.pitch).sin_cos();
            let (sy, cy) = ang(cam.yaw).sin_cos();
            let fwd = [cp * cy, cp * sy, sp];
            let time = self.level_time();
            let level_brightness = self.vm.fp(self.vm.level, "Brightness");
            let mut seen = std::collections::HashSet::new();
            for &id in &l.fog_lights {
                if !seen.insert(id) || !self.vm.is_live(id) {
                    continue;
                }
                let li = self.live_light(id);
                let b = self.light_brightness_now(id, &li, time);
                let colour = dx_light::manager::light_colour(&li, b, level_brightness);
                fog_lights.push((li.pos, self.vm.u8p(id, "VolumeRadius"), self.vm.u8p(id, "VolumeBrightness"), self.vm.u8p(id, "VolumeFog"), b, colour));
            }
            let depth = |p: [f32; 3]| (p[0] - cam.pos[0]) * fwd[0] + (p[1] - cam.pos[1]) * fwd[1] + (p[2] - cam.pos[2]) * fwd[2];
            fog_lights.sort_by(|x, y| depth(y.0).partial_cmp(&depth(x.0)).unwrap_or(std::cmp::Ordering::Equal));
        }
        dx_soft::MeshLighting { ambient: l.ambient, scale: l.scale, lights: l.lights.iter().map(|m| (m.pos, m.color, m.radius)).collect(), fog_lights }
    }

    /// The lights around an unlit actor for the ray-traced shadows it casts (the port's own; the engine lights it not
    /// at all): the lights permeating its leaf that reach it, with their colour of the moment, its zone's ambient. Reads
    /// only (no light cache, no light tags).
    pub fn shadow_lighting(&mut self, a: u32) -> dx_soft::MeshLighting {
        let leaf = self.vm.region_leaf(a);
        let loc = self.vm.location(a);
        let mut ids = Vec::new();
        if leaf >= 0 {
            if let Some(lf) = self.view.model.leaves.get(leaf as usize) {
                if lf.i_permeating >= 0 {
                    let mut i = lf.i_permeating as usize;
                    while self.view.model.lights.get(i).copied().unwrap_or(0) != 0 {
                        if let Some(&l) = self.vm.model_light_actors.get(i) {
                            ids.push(l);
                        }
                        i += 1;
                    }
                }
            }
        }
        let time = self.level_time();
        let level_brightness = self.vm.fp(self.vm.level, "Brightness");
        let mut lights = Vec::new();
        for l in ids {
            if l == 0 || !self.vm.is_live(l) || self.vm.u8p(l, "LightType") == 0 || self.vm.u8p(l, "LightBrightness") == 0 {
                continue;
            }
            let li = self.live_light(l);
            let r = (self.vm.u8p(l, "LightRadius") as f32 + 1.0) * 25.0;
            let d2 = (0..3).map(|k| (li.pos[k] - loc[k]).powi(2)).sum::<f32>();
            if d2 >= r * r {
                continue;
            }
            let b = self.light_brightness_now(l, &li, time);
            lights.push((li.pos, dx_light::manager::light_colour(&li, b, level_brightness), r));
        }
        let zone = self.vm.zone_of_actor(a);
        let zone = if zone != 0 { zone } else { self.vm.level };
        let ambient = ue_assets::light::hsv_to_rgb(self.vm.u8p(zone, "AmbientHue"), self.vm.u8p(zone, "AmbientSaturation"), self.vm.u8p(zone, "AmbientBrightness"));
        dx_soft::MeshLighting { ambient, scale: 1.4, lights, fog_lights: Vec::new() }
    }

    /// `SetupForActor` for actor `a` this frame (see `mesh_lighting`); updates its light cache and fades.
    pub fn actor_lighting(&mut self, a: u32, walk: bool) -> ue_vm::lighting::ActorLighting {
        let leaf = self.vm.region_leaf(a);
        let model = &self.view.model;
        let mut permeating = Vec::new();
        if leaf >= 0 {
            if let Some(lf) = model.leaves.get(leaf as usize) {
                if lf.i_permeating >= 0 {
                    let mut i = lf.i_permeating as usize;
                    while model.lights.get(i).copied().unwrap_or(0) != 0 {
                        if let Some(&l) = self.vm.model_light_actors.get(i) {
                            if l != 0 {
                                permeating.push(l);
                            }
                        }
                        i += 1;
                    }
                }
            }
        }
        let (mut leaf_lights, mut vols) = (Vec::new(), Vec::new());
        if walk {
            if let Some(fv) = self.vis_frames().first() {
                leaf_lights = fv.vis.leaf_lights.get(&leaf).cloned().unwrap_or_default();
                if let Some(i) = fv.sprites.iter().position(|sp| sp.id == a && sp.item == u32::MAX) {
                    vols = fv.vis.sprite_vols.get(i).cloned().unwrap_or_default();
                }
            }
        }
        let fr = ue_vm::lighting::ActorFrame {
            frame_count: self.light_frame,
            fade_step: self.light_step,
            viewport_time: self.viewport_time(),
            has_leaves: !self.view.model.leaves.is_empty(),
            lit_view: self.lit_view(),
            permeating: &permeating,
            leaf_lights: &leaf_lights,
            volumetrics: &vols,
        };
        self.vm.setup_for_actor(a, &fr)
    }
}
