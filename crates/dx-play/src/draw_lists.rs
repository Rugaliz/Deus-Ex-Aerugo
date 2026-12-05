//! The visibility pass as the renderers use it: the actors each frame draws (`DrawFrame`'s lists, in its order), the
//! child frames (sky, mirrors), the decals stamped as drawn, and `mark_rendered`, which stamps `LastRenderTime` once
//! per engine frame.

use crate::{ClipFrame, Picked, Session, STEP_PROFILE};
use dx_soft::Camera;

impl Session {
    /// The frames of the last visibility pass (empty before the first).
    pub fn vis_frames(&self) -> &[dx_vis::walk::FrameVis] {
        self.vis_cache.as_ref().map(|(_, f)| f.as_slice()).unwrap_or(&[])
    }

    /// The main view's screen size; a new size redoes this step's visibility pass for it.
    pub(crate) fn set_vis_size(&mut self, w: u32, h: u32) {
        let size = (w.max(1) as i32, h.max(1) as i32);
        if self.vis_size != size {
            self.vis_size = size;
            self.vis_cache = None;
        }
    }

    /// What the main view draws: the actors (and particles) the last visibility pass drew, the first-person weapon.
    /// The pass runs once per simulation step (`tick_world`); a view drawn before any step runs it here.
    pub fn actor_draws(&mut self, cam: &Camera) -> Vec<dx_soft::ActorDraw> {
        if self.vis_cache.as_ref().map(|(m, _)| *m != self.map_pkg).unwrap_or(true) {
            self.mark_rendered(cam);
        }
        // the main frame's own sprites: the sky and mirror frames draw theirs (`child_views`)
        let (actors, particles) = match &self.vis_cache {
            Some((_, frames)) => Self::picked(&frames[..frames.len().min(1)]),
            None => Default::default(),
        };
        let ranks = self.vis_cache.as_ref().and_then(|(_, f)| f.first()).map(Self::sprite_ranks).unwrap_or_default();
        let clip = self.vis_frames().first().map(|f| ClipFrame::of(&f.frame));
        self.draw_list(cam, 0, true, Some((&actors, &particles)), Some(&ranks), false, clip.as_ref())
    }

    /// The walk's child frames (`DrawFrame` draws them first: the sky zone seen through backdrops, mirrors), every one
    /// naming its parent, each with its own sprites (ranked in its sprite list), level nodes, movers and third list. A
    /// mirror's plane: the one the child's camera is the parent's reflected in; the sky's: the rotation between the two
    /// frames' axes. Child frames show the viewing pawn when their walk drew it. `None` without a walk.
    pub fn child_views(&mut self, cam: &Camera) -> Option<Vec<dx_vk::renderer::ChildView>> {
        self.child_views_hiding(cam, 0)
    }

    /// `child_views` without actor `hide` (a viewport window's origin actor, hidden during its pass).
    pub(crate) fn child_views_hiding(&mut self, cam: &Camera, hide: u32) -> Option<Vec<dx_vk::renderer::ChildView>> {
        struct Spec {
            parent: Option<usize>,
            mirror: Option<[f32; 4]>,
            sky: Option<([[f32; 3]; 3], [f32; 3])>,
            picked: Picked,
            ranks: ue_registry::FxHashMap<(u32, u32), u32>,
            blended: Vec<u32>,
            mirrors: Vec<u32>,
            dynamic: Vec<u32>,
            solid: Vec<u32>,
            fi: usize,
        }
        let mut specs: Vec<Spec> = Vec::new();
        {
            let first_dynamic = self.brush_tracker.as_ref().map(|t| t.1.first_dynamic_surf).unwrap_or(usize::MAX);
            let model = self.vm.world_model.as_deref().unwrap_or(&self.view.model);
            let frames = &self.vis_cache.as_ref().filter(|(m, _)| *m == self.map_pkg)?.1;
            frames.first()?;
            // frame index -> view index (the main frame has none; a frame left out leaves out its own children)
            let mut view_of: std::collections::HashMap<usize, Option<usize>> = std::collections::HashMap::from([(0, None)]);
            for (fi, fv) in frames.iter().enumerate().skip(1) {
                let Some(pi) = fv.parent else { continue };
                let Some(&parent) = view_of.get(&pi) else { continue };
                let pf = &frames[pi].frame;
                let (mirror, sky) = if fv.frame.mirror != pf.mirror {
                    // the plane the child's camera is the parent's reflected in
                    let (a, b) = (pf.origin, fv.frame.origin);
                    let d = [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
                    let l = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
                    if l < 1e-3 {
                        continue;
                    }
                    let n = d.map(|c| c / l);
                    let mid = [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5, (a[2] + b[2]) * 0.5];
                    (Some([n[0], n[1], n[2], n[0] * mid[0] + n[1] * mid[1] + n[2] * mid[2]]), None)
                } else {
                    // the sky zone's rotation taking the parent's axes to the child's (both orthonormal: C Pᵀ)
                    let (pa, ca) = ([pf.x_axis, pf.y_axis, pf.z_axis], [fv.frame.x_axis, fv.frame.y_axis, fv.frame.z_axis]);
                    let rot: [[f32; 3]; 3] = std::array::from_fn(|col| std::array::from_fn(|row| (0..3).map(|k| ca[k][row] * pa[k][col]).sum()));
                    (None, Some((rot, fv.frame.origin)))
                };
                view_of.insert(fi, Some(specs.len()));
                let blended = Self::list_order(fv, 2);
                let mirrors = Self::list_order(fv, 0);
                // its movers' nodes, and its level nodes (the renderer draws their solid and masked faces with the
                // solid world: masked surfaces are in list 2, which the device draws masked)
                let (mut dynamic, mut solid): (Vec<u32>, Vec<u32>) = (Vec::new(), Vec::new());
                let mut seen = std::collections::HashSet::new();
                for &(node, _, _) in &fv.vis.surfaces {
                    let s = model.nodes.get(node as usize).map(|n| n.i_surf).unwrap_or(-1);
                    if s < 0 || !seen.insert(node) {
                        continue;
                    }
                    if s as usize >= first_dynamic {
                        dynamic.push(node);
                    } else {
                        solid.push(node);
                    }
                }
                specs.push(Spec { parent, mirror, sky, picked: Self::picked(std::slice::from_ref(fv)), ranks: Self::sprite_ranks(fv), blended, mirrors, dynamic, solid, fi });
            }
        }
        Some(
            specs
                .into_iter()
                .map(|sp| {
                    let clip = self.vis_frames().get(sp.fi).map(|f| ClipFrame::of(&f.frame));
                    let actors = self.draw_list(cam, hide, false, Some((&sp.picked.0, &sp.picked.1)), Some(&sp.ranks), true, clip.as_ref());
                    let (details, details_blended) = self.frame_details(sp.fi);
                    dx_vk::renderer::ChildView { frame: sp.fi, parent: sp.parent, mirror: sp.mirror, sky: sp.sky, actors, blended: sp.blended, mirrors: sp.mirrors, dynamic: sp.dynamic, solid: sp.solid, details, details_blended }
                })
                .collect(),
        )
    }

    /// The place of each sprite in a frame's sprite list, as `DrawFrame` walks it: the walk links a sprite at the head
    /// when its first piece shows (`Visibility::sprite_order`), so the list is that order reversed. Keyed by (actor,
    /// render-iterator item; `u32::MAX` for the actor itself).
    pub fn sprite_ranks(fv: &dx_vis::walk::FrameVis) -> ue_registry::FxHashMap<(u32, u32), u32> {
        fv.vis.sprite_order.iter().rev().enumerate().filter_map(|(r, &i)| fv.sprites.get(i).map(|s| ((s.id, s.item), r as u32))).collect()
    }

    /// The main view's non-occluding surfaces in the order `DrawFrame` draws its third list (each piece is a draw list
    /// of its own, linked at the head: newest first), as BSP nodes.
    pub fn blended_order(&self) -> Option<Vec<u32>> {
        Some(Self::list_order(self.vis_cache.as_ref().and_then(|(_, f)| f.first())?, 2))
    }

    /// The visibility pass of the camera a window frame is drawn with (`w` x `h` scene), when that is not the camera of
    /// the step's pass; `None` when it is (or there is no pass of this level). Port-only: the original draws every
    /// frame from the camera its pass used, but the port draws between simulation steps, with the eye blended between
    /// the last two steps and the mouse turn not yet simulated shown ahead (`render_camera`). The step's pass, made
    /// for the step's camera, left out the surfaces and actors that come into view at the picture's edges from there
    /// (most of the frames while moving, most visibly beside a wall: holes at the screen's side). The step's pass
    /// stays what the game counts as rendered (`mark_rendered`); this one only says what the frame draws.
    ///
    /// Nothing moves between a step and the frames drawn after it, so the walk takes the step pass's actor candidates
    /// and mesh boxes (`step_vis`) and its brush tracker as they are: the same result as a full pass, for less.
    pub fn frame_walk(&mut self, cam: &Camera, w: i32, h: i32) -> Option<Vec<dx_vis::walk::FrameVis>> {
        let (c, cw, ch) = self.vis_cam?;
        if self.vis_cache.as_ref().map(|(m, _)| *m != self.map_pkg).unwrap_or(true) {
            return None;
        }
        let same = cw == w && ch == h && c.pos == cam.pos && c.pitch == cam.pitch && c.yaw == cam.yaw && c.roll == cam.roll && c.fov == cam.fov;
        if same {
            return None;
        }
        let (cands, boxes) = self.step_vis.take()?;
        let (saved_cands, saved_boxes) = (std::mem::replace(&mut self.vis_cands, cands), std::mem::replace(&mut self.vis_boxes, boxes));
        self.vis_reuse = true;
        let frames = self.compute_visibility(cam, w, h).1;
        // (boxes found now stay for the next frame of this step)
        self.step_vis = Some((std::mem::replace(&mut self.vis_cands, saved_cands), std::mem::replace(&mut self.vis_boxes, saved_boxes)));
        Some(frames)
    }

    /// The child views of a frame's own pass (`frame_walk`) keep the fog atlas of the step pass's frame with the same
    /// index only when that frame is the same child (same parent, same mirror); the others get none for that frame.
    pub(crate) fn match_child_fog(&self, frames: &[dx_vis::walk::FrameVis], children: &mut [dx_vk::renderer::ChildView]) {
        let step = self.vis_frames();
        for c in children {
            let same = match (frames.get(c.frame), step.get(c.frame)) {
                (Some(a), Some(b)) => a.parent == b.parent && a.frame.mirror == b.frame.mirror,
                _ => false,
            };
            if !same {
                c.frame = usize::MAX;
            }
        }
    }

    /// Runs `f` with `frames` (another view's visibility pass) as the last pass, then puts the main view's back.
    pub(crate) fn with_walk<R>(&mut self, frames: Vec<dx_vis::walk::FrameVis>, f: impl FnOnce(&mut Self) -> R) -> (R, Vec<dx_vis::walk::FrameVis>) {
        let saved = self.vis_cache.replace((self.map_pkg, frames));
        let r = f(self);
        let frames = std::mem::replace(&mut self.vis_cache, saved).map(|(_, f)| f).unwrap_or_default();
        (r, frames)
    }

    /// The movers' dynamic nodes frame `fi` of the last pass drew, each once.
    pub(crate) fn frame_dynamic_nodes(&self, fi: usize) -> Vec<u32> {
        let (Some(fv), Some((_, tracker, _)), Some(m)) = (self.vis_frames().get(fi), self.brush_tracker.as_ref(), self.vm.world_model.as_deref()) else { return Vec::new() };
        let mut out: Vec<u32> = Vec::new();
        for &(node, _, _) in &fv.vis.surfaces {
            if !out.contains(&node) && m.nodes.get(node as usize).map(|nd| nd.i_surf >= 0 && tracker.surf_is_dynamic(nd.i_surf as usize)).unwrap_or(false) {
                out.push(node);
            }
        }
        out
    }

    /// The main view's translucent mirrors drawn solid: list 1 entries the walk cleared `PF_Translucent` on while the
    /// surface is a translucent mirror (`OccludeBsp` with `ShinySurfaces` off).
    pub fn solid_mirror_order(&self) -> Option<Vec<u32>> {
        let fv = self.vis_cache.as_ref().and_then(|(_, f)| f.first())?;
        const PF_TRANSLUCENT: u32 = 0x4;
        const PF_MIRRORED: u32 = 0x0800_0000;
        let model = &self.view.model;
        let v: Vec<u32> = fv
            .vis
            .surfaces
            .iter()
            .zip(&fv.vis.surface_lists)
            .filter(|((node, flags, _), &l)| {
                let surf = model.nodes.get(*node as usize).and_then(|n| model.surfs.get(n.i_surf as usize)).map(|s| s.poly_flags).unwrap_or(0);
                l == 1 && flags & PF_TRANSLUCENT == 0 && surf & (PF_TRANSLUCENT | PF_MIRRORED) == PF_TRANSLUCENT | PF_MIRRORED
            })
            .map(|((node, _, _), _)| *node)
            .collect();
        Some(v)
    }

    /// The main frame's level nodes from the last walk, each once, movers' nodes left out (`DrawFrame` draws its own
    /// lists, not the visible zones whole). `None` without a walk of this level.
    pub fn main_solid_nodes(&self) -> Option<Vec<u32>> {
        let fv = self.vis_cache.as_ref().filter(|(m, _)| *m == self.map_pkg).and_then(|(_, f)| f.first())?;
        let first_dynamic = self.brush_tracker.as_ref().map(|t| t.1.first_dynamic_surf).unwrap_or(usize::MAX);
        let model = self.vm.world_model.as_deref().unwrap_or(&self.view.model);
        let mut seen = std::collections::HashSet::new();
        Some(
            fv.vis
                .surfaces
                .iter()
                .map(|&(node, _, _)| node)
                .filter(|&node| {
                    let s = model.nodes.get(node as usize).map(|n| n.i_surf).unwrap_or(-1);
                    s >= 0 && (s as usize) < first_dynamic && seen.insert(node)
                })
                .collect(),
        )
    }

    /// The main view's first list (mirrors that opened a child frame) in the order `DrawFrame` draws it, as BSP nodes.
    pub fn mirror_order(&self) -> Option<Vec<u32>> {
        Some(Self::list_order(self.vis_cache.as_ref().and_then(|(_, f)| f.first())?, 0))
    }

    /// Frame list `list` of a walked frame as `DrawFrame` draws it: every piece is linked at the head of its list, list 0
    /// is reversed before drawing (walk order), list 2 is drawn as linked (newest first).
    pub fn list_order(fv: &dx_vis::walk::FrameVis, list: u8) -> Vec<u32> {
        let nodes = fv.vis.surfaces.iter().zip(&fv.vis.surface_lists).filter(|(_, &l)| l == list).map(|(&(node, _, _), _)| node);
        if list == 0 {
            nodes.collect()
        } else {
            let mut v: Vec<u32> = nodes.collect();
            v.reverse();
            v
        }
    }

    /// The actors view `i` of the window system's last paint drew in its own visibility pass (tests and tools).
    pub fn subview_drawn(&self, i: usize) -> Vec<u32> {
        self.subview_vis.get(i).cloned().flatten().map(|(a, _)| a.into_iter().collect()).unwrap_or_default()
    }

    /// The actors the main view's last visibility pass drew (tests and tools).
    pub fn main_drawn(&self) -> Vec<u32> {
        self.vis_cache.as_ref().map(|(_, f)| Self::picked(f).0.into_iter().collect()).unwrap_or_default()
    }

    /// `DrawFrame` draws the decals of every surface on its draw lists, node by node: a decal entry that touches the
    /// node (or lists no nodes) is clipped to it (`ClipDecal`), and when something is left the decal's
    /// `LastRenderedTime` becomes the level time (`DeusExDecal.Timer` keeps decals seen within the last second).
    pub(crate) fn stamp_decals(&mut self, frames: &[dx_vis::walk::FrameVis]) {
        if self.vm.decals.is_empty() {
            return;
        }
        let now = self.level_time();
        let Some(model) = self.vm.world_model.clone() else { return };
        let mut stamped: std::collections::HashSet<u32> = Default::default();
        for fv in frames {
            for &(node, _, _) in &fv.vis.surfaces {
                let node = node as usize;
                let Some(nd) = model.nodes.get(node) else { continue };
                if nd.i_surf < 0 {
                    continue;
                }
                let decals = self.vm.surf_decals.get(&(nd.i_surf as usize)).cloned().unwrap_or_default();
                for d in decals {
                    if stamped.contains(&d) {
                        continue;
                    }
                    let Some(place) = self.vm.decals.get(&d) else { continue };
                    let hit = place.surfs.iter().filter(|e| e.surf == nd.i_surf as usize).any(|e| {
                        // (a piece on a mover follows it: its nodes now, not those listed when it was put on)
                        if e.nodes.is_empty() || e.mover != 0 {
                            let n = model.vectors.get(model.surfs[e.surf].v_normal as usize).copied().unwrap_or([0.0, 0.0, 1.0]);
                            !ue_vm::decal::clip_to_node(&model, node, n, self.vm.decal_entry_verts(e).to_vec()).is_empty()
                        } else {
                            e.nodes.contains(&node)
                        }
                    });
                    if hit {
                        stamped.insert(d);
                    }
                }
            }
        }
        for d in stamped {
            self.vm.set_fp(d, "LastRenderedTime", now);
        }
    }

    /// With `max_decals`: the newest that many `DeusExDecal`s count as drawn this frame, so `DeusExDecal.Timer` keeps
    /// them (it destroys a decal not drawn within the last second); older ones are left to it as in the original.
    pub(crate) fn keep_newest_decals(&mut self) {
        if self.max_decals == 0 {
            return;
        }
        let Some(cls) = self.vm.reg.class_by_name("DeusExDecal") else { return };
        let vm = &self.vm;
        self.decal_order.retain(|d| vm.decals.contains_key(d));
        let known: ue_registry::FxHashSet<u32> = self.decal_order.iter().copied().collect();
        let mut new: Vec<u32> = self.vm.decals.keys().copied().filter(|d| !known.contains(d) && self.vm.class_of(*d).is_some_and(|c| self.vm.is_a(c, cls))).collect();
        new.sort_unstable();
        self.decal_order.extend(new);
        let now = self.level_time();
        let from = self.decal_order.len().saturating_sub(self.max_decals);
        for i in from..self.decal_order.len() {
            let d = self.decal_order[i];
            self.vm.set_fp(d, "LastRenderedTime", now);
        }
    }

    /// The actors and (proxy, particle) items a visibility pass drew in any of its frames.
    pub(crate) fn picked(frames: &[dx_vis::walk::FrameVis]) -> Picked {
        let (mut actors, mut particles) = (ue_registry::FxHashSet::default(), ue_registry::FxHashSet::default());
        for fv in frames {
            for (s, &v) in fv.sprites.iter().zip(&fv.vis.sprites) {
                if v {
                    if s.item == u32::MAX {
                        actors.insert(s.id);
                    } else {
                        particles.insert((s.id, s.item as usize));
                    }
                }
            }
        }
        (actors, particles)
    }

    /// `XViewportWindow::Draw` (Extension 1004a770) for the views the window system painted last: a master frame of the
    /// window's size at its camera, the viewing player in behind view unless the window shows weapons from the player's
    /// own eye, the origin actor hidden unless shown, then `RenderFrame` -> `DrawWorld`: the visibility pass of that
    /// frame, which stamps what it draws (`LastRenderTime`, zone render times) like the main view. Once per engine
    /// frame; each view then draws exactly what its pass picked. (Coronas of these frames are not drawn.)
    pub(crate) fn update_subview_visibility(&mut self) {
        let views: Vec<ue_vm::ui::gc::ViewCmd> = self.vm.ui_views().to_vec();
        self.subview_vis.clear();
        self.subview_coronas.clear();
        self.subview_frames.clear();
        let now = self.level_time();
        let p = self.player;
        for v in views {
            let (w, h) = (v.rect[2] as i32, v.rect[3] as i32);
            if w <= 0 || h <= 0 {
                self.subview_vis.push(None);
                self.subview_coronas.push(Vec::new());
                self.subview_frames.push(None);
                continue;
            }
            let cam = Camera { pos: v.pos, pitch: v.rot[0], yaw: v.rot[1], fov: v.fov, roll: v.rot[2] };
            let behind = self.vm.bp(p, "bBehindView");
            self.vm.set_bp(p, "bBehindView", !v.show_weapons);
            let hidden = (v.hide_actor != 0).then(|| self.vm.bp(v.hide_actor, "bHidden"));
            if v.hide_actor != 0 {
                self.vm.set_bp(v.hide_actor, "bHidden", true);
            }
            let (drawn, frames) = self.compute_visibility(&cam, w, h);
            if let Some(hd) = hidden {
                self.vm.set_bp(v.hide_actor, "bHidden", hd);
            }
            self.vm.set_bp(p, "bBehindView", behind);
            let zones = dx_vis::walk::zones_seen(&frames);
            for z in 0..self.vm.zone_render_times.len().min(64) {
                if zones & (1u64 << z) != 0 {
                    self.vm.zone_render_times[z] = now;
                }
            }
            for &a in &drawn {
                self.vm.set_fp(a, "LastRenderTime", now);
            }
            self.stamp_decals(&frames);
            // the view's `DrawFrame` runs its corona pass (on the shared table and clock) and draws the result
            let leaf = self.vm.region_leaf(p);
            let walked = frames.first().and_then(|fv| fv.vis.leaf_lights.get(&leaf).cloned()).unwrap_or_default();
            self.corona_pass(cam.pos, walked);
            let coronas = self.corona_quads(&cam, [v.rect[0] as i32, v.rect[1] as i32, w, h]);
            self.subview_coronas.push(coronas);
            self.subview_vis.push(Some(Self::picked(&frames)));
            self.subview_frames.push(Some(frames));
        }
    }

    /// The renderer stamps every actor it draws with the level time (`Actor.LastRenderTime`, set only in
    /// `URender::DrawActorSprite`) and every zone it reaches (`FZoneProperties.LastRenderTime`, read by `InStasis`):
    /// scripts ask `LastRendered()` to wake pawns nobody has seen yet, pick cameras, freeze distant generators...
    /// Which actors and zones count comes from the original's visibility pass (`dx-vis`: the front-to-back BSP walk with
    /// span-buffer occlusion and zone portals), so actors behind walls are not stamped.
    pub fn mark_rendered(&mut self, cam: &Camera) {
        let prof = crate::step_profile() != 0;
        let mut t = std::time::Instant::now();
        let lap = |name: &'static str, t: &mut std::time::Instant| {
            if prof {
                let e = t.elapsed().as_secs_f64();
                STEP_PROFILE.with(|p| *p.borrow_mut().entry(name).or_insert(0.0) += e);
                *t = std::time::Instant::now();
            }
        };
        let now = self.level_time();
        // the visibility pass works on the scene frame (`XRootWindow::PreRender`): nothing when the world is not drawn
        let (drawn, frames) = match self.scene_view(cam) {
            Some((c, r)) => {
                self.vis_cam = Some((c, r[2], r[3]));
                let out = self.compute_visibility(&c, r[2], r[3]);
                self.step_vis = Some((self.vis_cands.take(), std::mem::take(&mut self.vis_boxes)));
                out
            }
            None => {
                self.vis_cam = None;
                self.step_vis = None;
                (Vec::new(), Vec::new())
            }
        };
        lap("  visibility walk", &mut t);
        let zones = dx_vis::walk::zones_seen(&frames);
        for z in 0..self.vm.zone_render_times.len().min(64) {
            if zones & (1u64 << z) != 0 {
                self.vm.zone_render_times[z] = now;
            }
        }
        for &a in &drawn {
            self.vm.set_fp(a, "LastRenderTime", now);
        }
        lap("  stamps", &mut t);
        self.update_third_person(&drawn);
        lap("  third person", &mut t);
        if let Some((_, frames)) = self.vis_cache.take() {
            self.stamp_decals(&frames);
            self.vis_cache = Some((self.map_pkg, frames));
        }
        self.keep_newest_decals();
        lap("  decals", &mut t);
        self.update_texture_animation(&drawn);
        lap("  texture animation", &mut t);
        self.update_coronas(cam);
        lap("  coronas", &mut t);
        self.vis_cache = Some((self.map_pkg, frames));
        // the viewport's frame counter and the actor lights' fade step for this frame
        let now = self.viewport_time();
        self.light_step = (((now - self.light_time) * 768.0) as i32).clamp(0, 255);
        self.light_time = now;
        self.light_frame = self.light_frame.wrapping_add(1);
        self.update_world_light();
        lap("  world light", &mut t);
        self.update_fog();
        lap("  fog", &mut t);
    }

    /// The actors seen from `cam`, without `hide` (the actor a viewport window looks out of) and with the first-person
    /// weapon only when `weapon` is set.
    pub fn actor_draws_for(&mut self, cam: &Camera, hide: u32, weapon: bool) -> Vec<dx_soft::ActorDraw> {
        self.draw_list(cam, hide, weapon, None, None, false, None)
    }

    /// The draw list of a view. `picked`: the actors and (proxy, particle) items a visibility pass drew; without it
    /// (viewport windows, which have no pass of their own yet) every actor not well behind the camera. `child`: a
    /// child frame's list, which keeps the viewing pawn (its walk decides).
    #[allow(clippy::type_complexity)]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw_list(&mut self, cam: &Camera, hide: u32, weapon: bool, picked: Option<(&ue_registry::FxHashSet<u32>, &ue_registry::FxHashSet<(u32, usize)>)>, ranks: Option<&ue_registry::FxHashMap<(u32, u32), u32>>, child: bool, clip: Option<&ClipFrame>) -> Vec<dx_soft::ActorDraw> {
        let rank_of = |a: u32, item: u32| ranks.and_then(|r| r.get(&(a, item)).copied()).unwrap_or(u32::MAX);
        // with ray-traced shadows, unlit meshes (trees) get the lights around them too, for their shadows
        let shadow_lights = !child && self.quality().rt_shadows;
        // Aerugo (issue #3): where the renderer casts the characters' shadows by ray tracing, their blob shadows (the
        // `Shadow` decals under pawns) are not drawn; the decals themselves stay, as the scripts keep them
        let hide_blobs = !child && self.vk_quality.is_some_and(|q| q.rt_shadows);
        let blob_class = if hide_blobs { self.vm.reg.class_by_name("Shadow") } else { None };
        let ang = |u: i32| (u & 0xFFFF) as f32 * std::f32::consts::TAU / 65536.0;
        let (sp, cp) = ang(cam.pitch).sin_cos();
        let (sy, cy) = ang(cam.yaw).sin_cos();
        let fwd = [cp * cy, cp * sy, sp];
        let mut candidates: Vec<(f32, u32, ue_vm::animation::MeshDraw)> = Vec::new();
        for a in self.vm.live_actors() {
            if (!child && a == self.hidden_actor()) || a == hide {
                continue;
            }
            // a view draws what its walk picked, and decals (drawn with their surfaces): nothing else needs its draw
            if let Some((set, _)) = picked {
                if !set.contains(&a) && !self.vm.decals.contains_key(&a) {
                    continue;
                }
            }
            let Some(mut d) = self.vm.mesh_draw(a) else { continue };
            if d.decal.is_some() && blob_class.is_some_and(|c| self.vm.class_of(a).is_some_and(|ac| self.vm.is_a(ac, c))) {
                continue;
            }
            // decals are drawn with the surfaces they stick to, not as sprites of the walk
            if let Some((set, _)) = picked {
                if d.decal.is_none() && !set.contains(&a) {
                    continue;
                }
            }
            // blended between the last two simulation steps
            let (dp, dr) = self.pose_offset(a);
            for k in 0..3 {
                d.location[k] += dp[k];
                d.rotation[k] = d.rotation[k].wrapping_add(dr[k]);
            }
            if d.sprite.is_some() && !self.draw_sprites {
                continue;
            }
            // an actor whose position is not a number (the engine's maths can produce one, e.g. a swimming pawn with
            // no mass) fails the original's visibility tests: never drawn
            if !d.location.iter().all(|x| x.is_finite()) {
                continue;
            }
            let rel = [d.location[0] - cam.pos[0], d.location[1] - cam.pos[1], d.location[2] - cam.pos[2]];
            let depth = rel[0] * fwd[0] + rel[1] * fwd[1] + rel[2] * fwd[2];
            let dist = (rel[0] * rel[0] + rel[1] * rel[1] + rel[2] * rel[2]).sqrt();
            // the original draws whatever its visibility lets through, however far (the Statue of Liberty is ~13600 units
            // from the island's start); only what is well behind the camera is left out here
            if picked.is_none() && depth < -150.0 {
                continue;
            }
            candidates.push((dist, a, d));
        }
        candidates.sort_by(|x, y| x.0.total_cmp(&y.0));
        // every decal: `DrawFrame` draws the decals of each surface it draws, however many (a cap on the nearest made
        // the far ones of a fight's blood and bullet holes pop out); they are not counted against the others
        let (decals, others): (Vec<_>, Vec<_>) = candidates.into_iter().partition(|(_, _, d)| d.decal.is_some());
        let chosen: Vec<(u32, ue_vm::animation::MeshDraw)> = others.into_iter().take(1024).chain(decals).map(|(_, a, d)| (a, d)).collect();
        let mut out: Vec<dx_soft::ActorDraw> = Vec::with_capacity(chosen.len() + 1);
        let carcass_class = self.vm.reg.class_by_name("Carcass");
        for (a, d) in chosen {
            let lit = d.sprite.is_none() && !d.unlit;
            // the pawn's third-person item on its weapon triangle, lit as the pawn (`DrawMesh(item, Owner = pawn)`)
            let item = self.third_person.iter().find(|t| t.0 == a).map(|t| t.2.clone());
            // the triangle is worked out only for an actor that carries a third-person item
            let placed = match item {
                Some(pose) => self.weapon_triangle(&d, clip).map(|frame| (pose, frame)),
                None => None,
            };
            let mut draw = Self::to_actor_draw(d, false);
            draw.rank = rank_of(a, u32::MAX);
            draw.carcass = carcass_class.is_some_and(|c| self.vm.is_instance_of(a, c));
            if lit {
                draw.lighting = Some(self.mesh_lighting(a, true));
            } else if shadow_lights && draw.sprite.is_none() && draw.decal.is_none() && !draw.overlay {
                draw.shadow_lighting = Some(self.shadow_lighting(a));
            }
            let pawn_lighting = draw.lighting.clone();
            let draw_rank = draw.rank;
            out.push(draw);
            if let Some((pose, frame)) = placed {
                let unlit = pose.unlit;
                let mut w = Self::to_actor_draw(pose, false);
                // drawn on the frame itself: `DrawActorSprite` passes it to `DrawMesh` as the coordinates
                w.frame = Some(frame);
                // drawn by the pawn's sprite, right after it
                w.rank = draw_rank;
                if !unlit {
                    w.lighting = pawn_lighting;
                }
                out.push(w);
            }
        }
        // particles: the proxy of every generator, once per live particle
        // (`RenderInterface` is an `Actor` property: one offset for every actor)
        let generators: Vec<u32> = match self.vm.actor_prop_offset("RenderInterface") {
            Some((off, _)) => self.vm.live_actors().into_iter().filter(|&a| self.vm.u32_at(a, off) != 0).collect(),
            None => Vec::new(),
        };
        for g in generators {
            let it = self.vm.op(g, "RenderInterface");
            let proxy = self.vm.op(it, "proxy");
            for (i, d) in self.vm.particle_draws(g) {
                if picked.map(|(_, p)| p.contains(&(proxy, i))).unwrap_or(true) {
                    let mut pd = Self::to_actor_draw(d, false);
                    pd.rank = rank_of(proxy, i as u32);
                    out.push(pd);
                }
            }
        }
        if weapon {
            out.extend(self.hand_overlays());
        }
        out
    }

    pub(crate) fn to_actor_draw(d: ue_vm::animation::MeshDraw, overlay: bool) -> dx_soft::ActorDraw {
        dx_soft::ActorDraw { mesh: d.mesh, frame_a: d.frame_a, frame_b: d.frame_b, blend: d.blend, location: d.location, rotation: d.rotation, pre_pivot: d.pre_pivot, frame: None, scale: d.scale, skins: d.skins, style: d.style, glow: d.glow, unlit: d.unlit, sprite: d.sprite, decal: d.decal, decal_polys: d.decal_polys, overlay,
            lighting: None,
            shadow_lighting: None,
            carcass: false,
            blends: d.blends,
            rank: u32::MAX,
            fatness: d.fatness,
            ambient_glow: d.ambient_glow,
            lod_bias: d.lod_bias,
            flags: d.flags,
            env_texture: d.env_texture,
            all_textures: d.all_textures,
        }
    }
}
