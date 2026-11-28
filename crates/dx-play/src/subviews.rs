//! The 3D views of the window system's viewport windows (drone and zoom views) and the actors `GC.DrawActor` drew.

use crate::{ClipFrame, Session};
use dx_soft::Camera;

impl Session {
    /// The 3D views of the viewport windows painted by the last `ui_quads`, ready for the renderer.
    pub fn ui_subviews(&mut self) -> Vec<dx_vk::renderer::SubView> {
        let views: Vec<ue_vm::ui::gc::ViewCmd> = self.vm.ui_views().to_vec();
        views
            .into_iter()
            .enumerate()
            .map(|(i, v)| {
                let cam = Camera { pos: v.pos, pitch: v.rot[0], yaw: v.rot[1], fov: v.fov, roll: v.rot[2] };
                // what the view's own visibility pass drew this engine frame (`update_subview_visibility`): its main
                // frame's sprites in their list order, and its lists (`DrawFrame` of its master frame, as the main view)
                let frames = self.subview_frames.get(i).cloned().flatten().filter(|f| !f.is_empty());
                let (actors, lists) = match frames {
                    Some(frames) => {
                        let (out, _) = self.with_walk(frames, |s| {
                            let fv = &s.vis_frames()[0];
                            let (a, p) = Self::picked(std::slice::from_ref(fv));
                            let ranks = Self::sprite_ranks(fv);
                            let (blended, mirrors) = (Self::list_order(fv, 2), Self::list_order(fv, 0));
                            let dynamic = s.frame_dynamic_nodes(0);
                            let clip = ClipFrame::of(&s.vis_frames()[0].frame);
                            let actors = if s.draw_meshes { s.draw_list(&cam, v.hide_actor, v.show_weapons, Some((&a, &p)), Some(&ranks), false, Some(&clip)) } else { Vec::new() };
                            // its child frames have no fog maps of their own (the view's pass makes none)
                            let mut children = if s.draw_meshes { s.child_views_hiding(&cam, v.hide_actor).unwrap_or_default() } else { Vec::new() };
                            for c in &mut children {
                                c.frame = usize::MAX;
                            }
                            let (details, details_blended) = s.frame_details(0);
                            (actors, dx_vk::renderer::ViewLists { solid: s.main_solid_nodes(), solid_mirror: s.solid_mirror_order(), children, blended, mirrors, dynamic, details, details_blended })
                        });
                        (out.0, Some(out.1))
                    }
                    None => (if self.draw_meshes { self.actor_draws_for(&cam, v.hide_actor, v.show_weapons) } else { Vec::new() }, None),
                };
                let coronas = self.subview_coronas.get(i).cloned().unwrap_or_default();
                dx_vk::renderer::SubView { after: v.after, seq: v.seq, rect: v.rect, clip: v.clip, cam, actors, coronas, lists }
            })
            .collect()
    }

    /// The window system's `GC.DrawActor`s of the last `ui_quads` (vision augmentation), ready for the renderer: drawn
    /// by the main camera; a lit one gets the actor's lighting as in the world.
    pub fn ui_actor_draws(&mut self) -> Vec<dx_vk::renderer::UiActors> {
        let cmds: Vec<ue_vm::ui::gc::ActorCmd> = self.vm.ui_actor_cmds().to_vec();
        if cmds.is_empty() {
            return Vec::new();
        }
        cmds.into_iter()
            .map(|c| {
                let mut actors = Vec::new();
                if let Some(d) = c.draw.filter(|d| d.location.iter().all(|x| x.is_finite())) {
                    let unlit = d.unlit;
                    let mut ad = Self::to_actor_draw(d, false);
                    if !unlit {
                        ad.lighting = Some(self.mesh_lighting(c.actor, false));
                    }
                    actors.push(ad);
                }
                dx_vk::renderer::UiActors { after: c.after, seq: c.seq, clear_z: c.clear_z, actors }
            })
            .collect()
    }

    /// The camera the main view is drawn with now and its scene frame for the renderer (`None` = the whole screen,
    /// an empty rectangle = no world).
    pub(crate) fn scene_camera(&mut self) -> (Camera, Option<[u32; 4]>) {
        let cam = self.render_camera();
        let (w, h) = self.vis_size;
        match self.scene_view(&cam) {
            None => (cam, Some([0; 4])),
            Some((c, r)) if r == [0, 0, w, h] => (c, None),
            Some((c, r)) => (c, Some([r[0] as u32, r[1] as u32, r[2] as u32, r[3] as u32])),
        }
    }
}
