//! Driving the Vulkan renderer: the frame packet (camera, actors, movers, lightmap and fog updates), the movers'
//! brush worlds, snapshots for saved games, and the window, bench and offscreen entry points.

use crate::{vk_validation, BenchFrame, MoverBrush, Session};
use dx_soft::{Camera, Image};

impl Session {
    /// Makes sure the renderer has the brush models of all movers and tells it where they stand now, and which movers
    /// the main view draws through its lists (the fragments the walk drew; then even a hidden mover's).
    /// The package and export of a brush model (registry object id), looked up by its path once.
    pub(crate) fn brush_export(&mut self, brush: u32) -> Option<(usize, usize)> {
        if let Some(&hit) = self.brush_exports.get(&brush) {
            return hit;
        }
        let path = self.vm.reg.obj_path(ue_registry::ObjId(brush)).to_string();
        let hit = self.vm.reg.export_by_path(&path);
        self.brush_exports.insert(brush, hit);
        hit
    }

    /// The movers for this frame into `p` (their brushes given to the renderer on first sight), and the world's per-view
    /// lists.
    pub(crate) fn sync_movers(&mut self, p: &mut dx_vk::renderer::FramePacket) -> Vec<MoverBrush> {
        let mut list = Vec::new();
        let mut brushes = Vec::new();
        for a in self.vm.live_actors() {
            let Some(d) = self.vm.mover_draw(a) else { continue };
            let Some((pi, export)) = self.brush_export(d.brush) else { continue };
            if pi != self.map_pkg {
                continue;
            }
            brushes.push(MoverBrush { actor: a, export, location: d.location, rotation: d.rotation, drawn: true });
            // doors and lifts are drawn blended between the last two steps too
            let (dp, dr) = self.pose_offset(a);
            let location = [d.location[0] + dp[0], d.location[1] + dp[1], d.location[2] + dp[2]];
            let rotation: [i32; 3] = std::array::from_fn(|k| d.rotation[k].wrapping_add(dr[k]));
            list.push((export, self.mover_placement(a, location, rotation)));
        }
        p.movers = list;
        p.mover_lists = match self.listed_movers() {
            Some(listed) => {
                for &(a, export) in &listed.owners {
                    if self.vm.is_live(a) {
                        let (location, rotation) = (self.vm.location(a), self.vm.rotation(a));
                        brushes.push(MoverBrush { actor: a, export, location, rotation, drawn: false });
                    }
                }
                Some((listed.fragments, listed.nodes, listed.main))
            }
            None => None,
        };
        p.blended_order = self.blended_order();
        p.mirror_order = self.mirror_order();
        p.solid_mirror_order = self.solid_mirror_order();
        p.main_solid = self.main_solid_nodes();
        brushes
    }

    /// The renderer's part of a frame packet, once it is built: the movers' brushes it has not had yet (a mover whose
    /// brush cannot be made is not drawn this frame), then the packet applied.
    pub(crate) fn finish_vk_packet(&mut self, renderer: &mut dx_vk::renderer::Renderer, mut p: dx_vk::renderer::FramePacket, brushes: Vec<MoverBrush>) {
        for b in brushes {
            if !self.ensure_mover_world(renderer, b.actor, b.export, b.location, b.rotation) && b.drawn {
                p.movers.retain(|m| m.0 != b.export);
            }
        }
        renderer.apply(p);
    }

    /// A save game's picture asked for by the scripts: the last frame read back (needs the renderer; rare).
    pub(crate) fn read_snapshots(&mut self, renderer: &mut dx_vk::renderer::Renderer) {
        if !self.vm.snapshot_requests.is_empty() {
            if let Ok(Some((w, h, rgba))) = renderer.read_last_frame() {
                self.vm.fill_snapshots(w, h, &rgba, self.brightness);
            }
        }
    }

    /// The clock and the screen flash for this frame's packet.
    pub(crate) fn frame_clock(&mut self, p: &mut dx_vk::renderer::FramePacket) {
        p.lightmaps = self.lightmaps;
        p.world_time = self.level_time();
        p.view_time = self.viewport_time();
        p.flash = self.screen_flash();
    }

    /// Gives the renderer mover `a`'s brush model (`export`) with the lightmaps baked where it stands now, once.
    pub(crate) fn ensure_mover_world(&mut self, renderer: &mut dx_vk::renderer::Renderer, a: u32, export: usize, location: [f32; 3], rotation: [i32; 3]) -> bool {
        if renderer.has_mover(export) {
            return true;
        }
        let Some((model, lighting)) = self.mover_lighting(a, export, location, rotation) else { return false };
        let maps = dx_light::generate(&model, &lighting);
        if renderer.add_mover(&self.view, export, &model, Some(&lighting), Some(maps)).is_err() {
            return false;
        }
        if let Some(wl) = &mut self.world_light {
            wl.movers.forget_brush(export);
        }
        true
    }

    /// Mover `a`'s surfaces as the moving-brush tracker makes them (one per brush polygon, `dx_light::mover_model`) and
    /// the lighting `SetupForSurf` (Render 10b06c90) gives them, in the brush's own space at the pose it is first drawn
    /// in: the brush model's stored lightmaps, light list and shadow bits; for a `bDynamicLightMover` the unshadowed
    /// lights permeating its leaf instead (`dx_light::leaf_light_lists`). Static lights only: the per-frame lights, and
    /// the static part again whenever the mover moves, come from `update_mover_light` once a surface is drawn.
    pub(crate) fn mover_lighting(&mut self, a: u32, export: usize, location: [f32; 3], rotation: [i32; 3]) -> Option<(ue_assets::model::Model, dx_light::MapLighting)> {
        let brush = self.view.model_at(export)?;
        let polys = self.view.brush_polys(export).unwrap_or_default();
        let place = self.mover_placement(a, location, rotation);
        let fine = self.quality().fine_lighting;
        if self.world_lighting.as_ref().is_none_or(|l| l.fine != fine) {
            self.world_lighting = Some(self.map_lighting());
        }
        let special_lit = self.vm.bp(a, "bSpecialLit");
        let zone = self.vm.zone_number(a);
        let mut model = dx_light::mover_model(&brush, &polys, special_lit, zone);
        let to_local = |l: dx_light::Light| dx_light::Light { pos: place.to_local(l.pos), dir: place.dir_to_local(l.dir), ..l };
        let lights = if self.vm.bp(a, "bDynamicLightMover") {
            let wl = self.world_lighting.as_ref().unwrap();
            let mut leaf_lights = Vec::new();
            let leaf = self.vm.region_leaf(a);
            if let Some(l) = usize::try_from(leaf).ok().and_then(|l| self.view.model.leaves.get(l)).filter(|_| !self.view.model.leaves.is_empty()) {
                if l.i_permeating >= 0 {
                    let mut k = l.i_permeating as usize;
                    while self.view.model.lights.get(k).copied().unwrap_or(0) != 0 {
                        if let Some(Some(light)) = wl.lights.get(k) {
                            leaf_lights.push(to_local(*light));
                        }
                        k += 1;
                    }
                }
            }
            dx_light::leaf_light_lists(&mut model, &leaf_lights, special_lit)
        } else {
            dx_light::collect(&mut self.vm.reg, self.map_pkg, &brush).lights.into_iter().map(|l| l.map(to_local)).collect()
        };
        let wl = self.world_lighting.as_ref().unwrap();
        let shadowed = !self.vm.bp(a, "bDynamicLightMover");
        Some((model, dx_light::MapLighting { lights, zone_ambient: wl.zone_ambient.clone(), zone_pan: wl.zone_pan.clone(), level_brightness: wl.level_brightness, shadowed, static_only: true, fine: wl.fine, zone_ambient_fine: wl.zone_ambient_fine.clone() }))
    }

    /// Where mover `a`'s brush is drawn at `location`/`rotation`: `ABrush::ToWorld` (scales and pre-pivot included), the
    /// frame the moving-brush tracker puts the brush polygons through.
    pub(crate) fn mover_placement(&mut self, a: u32, location: [f32; 3], rotation: [i32; 3]) -> dx_vk::world::Placement {
        let c = self.vm.brush_to_world(a, location, rotation);
        dx_vk::world::Placement::from_coords(c.origin, c.x, c.y, c.z)
    }

    /// A Vulkan renderer for this map that can present into a window (`instance_extensions` from the windowing library).
    pub fn make_vk_renderer(&mut self, instance_extensions: &[*const std::ffi::c_char]) -> Result<dx_vk::renderer::Renderer, String> {
        let lighting = self.map_lighting();
        let quality = self.quality();
        let mut r = dx_vk::renderer::Renderer::with_quality(&mut self.view, Some(&lighting), vk_validation(), instance_extensions, quality).map_err(|e| e.to_string())?;
        self.vk_quality = Some(r.quality());
        if r.quality() != dx_vk::Quality::ORIGINAL {
            eprintln!("picture options: {:?}", r.quality());
        }
        self.wants_world_light = true;
        r.world.use_lightmaps = self.lightmaps && r.world.lightmap_info.is_some();
        r.world.time = self.level_time();
        r.time = self.viewport_time();
        r.ui.flash = self.screen_flash();
        Ok(r)
    }

    /// Takes the snapshots the scripts asked for (`GenerateSnapshot`) from the last frame drawn, before the next one is,
    /// then hands the renderer every run-time texture whose pixels changed (snapshots, saved games' pictures).
    pub(crate) fn take_snapshots(&mut self, renderer: &mut dx_vk::renderer::Renderer) {
        self.read_snapshots(renderer);
        self.publish_runtime_textures();
    }

    /// Textures the scripts draw into (computer screens...) handed to the map view when they changed.
    pub(crate) fn publish_runtime_textures(&mut self) {
        let changed: Vec<(u32, u64)> = self.vm.runtime_textures.iter().filter(|(id, t)| self.runtime_published.get(*id) != Some(&t.version)).map(|(id, t)| (*id, t.version)).collect();
        for (tex, version) in changed {
            let Some(t) = self.vm.runtime_textures.get(&tex) else { continue };
            let (w, h, rgba) = (t.usize, t.vsize, t.rgba());
            let path = self.vm.reg.obj_path(ue_registry::ObjId(tex)).to_string();
            self.view.set_runtime_texture(&path, w, h, rgba);
            self.runtime_published.insert(tex, version);
        }
    }

    /// One frame of the window with the renderer behind `rt` (`dx_vk::render_thread`): this thread builds it and does
    /// the part that reads the map, then hands the rest (recording, presentation) over and returns. False when there is
    /// no frame now (the swapchain is being made).
    pub fn render_vk_window_thread(&mut self, rt: &mut dx_vk::render_thread::RenderThread, window_size: (u32, u32)) -> Result<bool, String> {
        // the frame is built while the frame before is recorded; the renderer is taken only for its part (and before, for
        // a save game picture: rare)
        if !self.vm.snapshot_requests.is_empty() {
            self.read_snapshots(&mut *rt.renderer()?);
        }
        let (w, h) = rt.render_size().unwrap_or(window_size);
        let (cam, actors, p, brushes) = self.build_vk_packet((w, h), window_size);
        let job = {
            let mut r = rt.renderer()?;
            self.finish_vk_packet(&mut r, p, brushes);
            // (the frame before's count: this one is drawn on the other thread)
            self.meshes_drawn = r.actors.drawn;
            if !r.begin_window_frame(&mut self.view, &actors, window_size).map_err(|e| e.to_string())? {
                return Ok(false);
            }
            dx_vk::render_thread::Job { cam, actors, brightness: self.brightness, crosshair: false, window_size, offscreen: false }
        };
        rt.submit(job)?;
        Ok(true)
    }

    /// One frame as the window draws it, offscreen (no presentation, no read back): for measurements.
    /// `prep_ms` gets the session's preparation phases (milliseconds); the renderer's own are in `renderer.cpu_ms`,
    /// the GPU time in `renderer.gpu_ms`.
    /// `render_vk_bench` with the renderer behind `rt` (on its own thread unless made inline): the first half here, the
    /// recording and submission handed over. Returns the frame before's renderer phases and GPU time (read when this
    /// frame takes the renderer, so as not to wait for the one in hand).
    pub fn render_vk_bench_thread(&mut self, rt: &mut dx_vk::render_thread::RenderThread, size: (u32, u32), prep_ms: &mut Vec<(&'static str, f64)>) -> Result<BenchFrame, String> {
        if !self.vm.snapshot_requests.is_empty() {
            self.read_snapshots(&mut *rt.renderer()?);
        }
        self.prep_ms.clear();
        let (cam, actors, p, brushes) = self.build_vk_packet(size, size);
        *prep_ms = std::mem::take(&mut self.prep_ms);
        let (job, stats) = {
            let mut r = rt.renderer()?;
            let stats = (r.cpu_ms.clone(), r.gpu_ms);
            self.finish_vk_packet(&mut r, p, brushes);
            if std::env::var_os("DX_BENCH_SYNC").is_some() {
                r.render_offscreen(&mut self.view, &cam, &actors, size.0, size.1).map_err(|e| e.to_string())?;
                self.meshes_drawn = r.actors.drawn;
                return Ok((r.cpu_ms.clone(), r.gpu_ms));
            }
            self.meshes_drawn = r.actors.drawn;
            r.begin_queued_frame(&mut self.view, &actors, size.0, size.1).map_err(|e| e.to_string())?;
            (dx_vk::render_thread::Job { cam, actors, brightness: self.brightness, crosshair: false, window_size: size, offscreen: true }, stats)
        };
        rt.submit(job)?;
        Ok(stats)
    }

    pub fn render_vk_bench(&mut self, renderer: &mut dx_vk::renderer::Renderer, size: (u32, u32), prep_ms: &mut Vec<(&'static str, f64)>) -> Result<(), String> {
        self.prep_ms.clear();
        let (cam, actors) = self.prepare_vk_frame(renderer, size, size);
        *prep_ms = std::mem::take(&mut self.prep_ms);
        // as the window draws (frames in flight), unless `DX_BENCH_SYNC` asks for each frame to be waited for
        if std::env::var_os("DX_BENCH_SYNC").is_some() {
            renderer.render_offscreen(&mut self.view, &cam, &actors, size.0, size.1).map_err(|e| e.to_string())?;
        } else {
            renderer.render_queued(&mut self.view, &cam, &actors, size.0, size.1).map_err(|e| e.to_string())?;
        }
        self.meshes_drawn = renderer.actors.drawn;
        Ok(())
    }

    /// The session's part of a window frame rendered at `(w, h)` in a `window_size` window: the camera, the actors and
    /// everything the renderer reads (child frames, details, movers, the window system's draw list, uploads). Each
    /// phase's time goes to `prep_ms`.
    pub(crate) fn prepare_vk_frame(&mut self, renderer: &mut dx_vk::renderer::Renderer, (w, h): (u32, u32), window_size: (u32, u32)) -> (Camera, Vec<dx_soft::ActorDraw>) {
        self.read_snapshots(renderer);
        let (cam, actors, p, brushes) = self.build_vk_packet((w, h), window_size);
        self.finish_vk_packet(renderer, p, brushes);
        (cam, actors)
    }

    /// `prepare_vk_frame` without the renderer: the frame's camera, actors and packet, and the movers' brushes to check
    /// (`finish_vk_packet`). A save game picture is read back before (`read_snapshots`).
    pub(crate) fn build_vk_packet(&mut self, (w, h): (u32, u32), window_size: (u32, u32)) -> (Camera, Vec<dx_soft::ActorDraw>, dx_vk::renderer::FramePacket, Vec<MoverBrush>) {
        let mut t = std::time::Instant::now();
        let mut lap = |s: &mut Self, name: &'static str| {
            let e = t.elapsed().as_secs_f64() * 1000.0;
            s.prep_ms.push((name, e));
            t = std::time::Instant::now();
        };
        // what the renderer is given this frame, applied at the end (`FramePacket`)
        let mut p = dx_vk::renderer::FramePacket::default();
        self.frame_clock(&mut p);
        self.publish_runtime_textures();
        self.set_vis_size(w, h);
        lap(self, "snapshots/vis size");
        let (cam, rect) = self.scene_camera();
        p.main_rect = rect;
        let r = rect.map(|r| [r[0] as i32, r[1] as i32, r[2] as i32, r[3] as i32]).unwrap_or([0, 0, w as i32, h as i32]);
        p.coronas = self.corona_quads(&cam, r);
        lap(self, "camera/coronas");
        // between simulation steps the frame's camera is not the step pass's: the frame draws what its own pass sees
        let own = if rect != Some([0; 4]) { self.frame_walk(&cam, r[2], r[3]) } else { None };
        lap(self, "frame walk");
        let lists = |s: &mut Self, p: &mut dx_vk::renderer::FramePacket| {
            let actors = if s.draw_meshes && rect != Some([0; 4]) { s.actor_draws(&cam) } else { Vec::new() };
            p.child_views = if s.draw_meshes { s.child_views(&cam) } else { None };
            (p.details, p.details_blended) = if rect != Some([0; 4]) { s.detail_polys(&cam) } else { Default::default() };
            let brushes = s.sync_movers(p);
            (actors, brushes)
        };
        let (actors, brushes) = match own {
            Some(frames) => {
                let (out, frames) = self.with_walk(frames, |s| lists(s, &mut p));
                if let Some(children) = p.child_views.as_mut() {
                    self.match_child_fog(&frames, children);
                }
                out
            }
            None => lists(self, &mut p),
        };
        lap(self, "actors/child views/details/movers");
        p.plain_textures = !self.lit_view();
        let [rx, ry, rw, rh] = dx_vk::present::fit_rect((w, h), window_size);
        let (ww, wh) = (window_size.0.max(1) as f32, window_size.1.max(1) as f32);
        self.view_rect = Some([rx / ww, ry / wh, rw / ww, rh / wh]);
        p.ui_quads = if self.show_ui { self.ui_quads(w, h) } else { Vec::new() };
        lap(self, "window system paint");
        p.ui_views = if self.show_ui { self.ui_subviews() } else { Vec::new() };
        p.ui_actors = if self.show_ui { self.ui_actor_draws() } else { Vec::new() };
        lap(self, "window views/actors");
        p.anim_frames = self.anim_frames.iter().map(|(k, i)| (k.clone(), *i)).collect();
        self.take_map_updates(&mut p);
        lap(self, "light/fog map updates");
        (cam, actors, p, brushes)
    }

    /// What a window frame of `size` drawn now shows of the level: its camera and the main view's level nodes
    /// (`build_vk_packet` without a renderer; the packet's light and fog map updates are dropped). For tests.
    pub fn frame_solid_nodes(&mut self, size: (u32, u32)) -> (Camera, Option<Vec<u32>>) {
        let (cam, _, p, _) = self.build_vk_packet(size, size);
        (cam, p.main_solid)
    }

    /// The lightmap and fog map rectangles redone since the last frame, into the packet.
    pub(crate) fn take_map_updates(&mut self, p: &mut dx_vk::renderer::FramePacket) {
        p.lightmap_updates = self.take_lightmap_updates();
        p.mover_lightmap_updates = self.take_mover_lightmap_updates();
        p.mover_fog_updates = self.take_mover_fog_updates();
        p.child_fog_updates = self.take_child_fog_updates();
        p.fog_updates = self.take_fog_updates();
    }

    /// Renders the same view with the Vulkan renderer (offscreen, read back as RGBA8). `renderer` is made on first use.
    pub fn render_vk(&mut self, renderer: &mut Option<dx_vk::renderer::Renderer>, w: u32, h: u32) -> Result<Image, String> {
        if let Some(r) = renderer.as_mut() {
            self.take_snapshots(r);
        }
        self.set_vis_size(w, h);
        let (cam, rect) = self.scene_camera();
        let actors = if self.draw_meshes && rect != Some([0; 4]) { self.actor_draws(&cam) } else { Vec::new() };
        if renderer.is_none() {
            self.wants_world_light = true;
            let lighting = self.map_lighting();
            let quality = self.quality();
            let r = dx_vk::renderer::Renderer::with_quality(&mut self.view, Some(&lighting), vk_validation(), &[], quality).map_err(|e| e.to_string())?;
            self.vk_quality = Some(r.quality());
            if r.quality() != dx_vk::Quality::ORIGINAL {
                eprintln!("picture options: {:?}", r.quality());
            }
            *renderer = Some(r);
        }
        let corona_rect = rect.map(|r| [r[0] as i32, r[1] as i32, r[2] as i32, r[3] as i32]).unwrap_or([0, 0, w as i32, h as i32]);
        let coronas = self.corona_quads(&cam, corona_rect);
        let r = renderer.as_mut().unwrap();
        let mut p = dx_vk::renderer::FramePacket { main_rect: rect, coronas, ..Default::default() };
        self.frame_clock(&mut p);
        p.light_scale = std::env::var("DX_LIGHT_SCALE").ok().and_then(|v| v.parse().ok());
        p.child_views = if self.draw_meshes { self.child_views(&cam) } else { None };
        (p.details, p.details_blended) = if rect != Some([0; 4]) { self.detail_polys(&cam) } else { Default::default() };
        let brushes = self.sync_movers(&mut p);
        p.plain_textures = !self.lit_view();
        p.ui_quads = if self.show_ui { self.ui_quads(w, h) } else { Vec::new() };
        p.ui_views = if self.show_ui { self.ui_subviews() } else { Vec::new() };
        p.ui_actors = if self.show_ui { self.ui_actor_draws() } else { Vec::new() };
        p.anim_frames = self.anim_frames.iter().map(|(k, i)| (k.clone(), *i)).collect();
        self.take_map_updates(&mut p);
        self.finish_vk_packet(r, p, brushes);
        let rgba = r.render(&mut self.view, &cam, &actors, w, h).map_err(|e| e.to_string())?;
        self.meshes_drawn = r.actors.drawn;
        let mut rgba = rgba;
        dx_vk::apply_brightness(&mut rgba, self.brightness);
        let mut img = Image { width: w, height: h, rgba };
        if self.show_markers {
            self.draw_markers(&cam, &mut img);
        }
        Ok(img)
    }
}
