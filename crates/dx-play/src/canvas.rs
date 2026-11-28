//! The engine's canvas around the world (`UGameEngine::Draw`): the console's `PreRender`, the HUD and the viewing pawn's
//! `RenderOverlays`, and the first-person overlays they draw.

use crate::Session;
use dx_soft::Camera;
use ue_vm::level::LoadIssue;
use ue_vm::Value;

impl Session {
    /// The main view's scene frame on the current screen (`XRootWindow::PreRender`, `Vm::ui_render_rect`) and the
    /// camera for it: `ComputeRenderSize` keeps the horizontal field of view across the frame's own width, so a render
    /// viewport (conversations, cinematics) shows a band with the full screen's horizontal angle (Hor+ as the port
    /// draws), centred on the band. `None` when the world is not drawn (menus over a snapshot).
    pub fn scene_view(&self, cam: &Camera) -> Option<(Camera, [i32; 4])> {
        let (w, h) = self.vis_size;
        let r = self.vm.ui_render_rect(self.player, w, h);
        if r[2] <= 0 || r[3] <= 0 {
            return None;
        }
        if r == [0, 0, w, h] {
            return Some((*cam, r));
        }
        let ht = dx_vk::world::hor_plus_tan(cam.fov, w as f32 / h.max(1) as f32);
        let aspect = r[2] as f32 / r[3] as f32;
        let fov = 2.0 * (ht / ue_bsp::scene::widening(aspect, ue_bsp::scene::wide_view())).atan().to_degrees();
        Some((Camera { fov, ..*cam }, r))
    }

    /// The engine's canvas (made on first use, again after a level change).
    pub(crate) fn ensure_canvas(&mut self) -> Option<u32> {
        let cls = self.vm.reg.class_by_name("Canvas")?;
        if self.canvas == 0 || !self.vm.is_live(self.canvas) {
            self.canvas = self.vm.new_object(cls).ok()?;
        }
        Some(self.canvas)
    }

    pub(crate) fn draw_event(&mut self, obj: u32, event: &str, args: Vec<Value>) {
        if let Err(e) = self.vm.send_event(obj, event, args) {
            self.issues.push(LoadIssue { actor: obj, class: "draw".into(), event: event.into(), error: e.to_string() });
        }
    }

    /// `UCanvas::SetClip` (10303305): the pen at 0, 0, the origin and the clip size.
    pub(crate) fn canvas_set_clip(&mut self, c: u32, x: i32, y: i32, w: i32, h: i32) {
        for (n, v) in [("CurX", 0.0), ("CurY", 0.0), ("OrgX", x as f32), ("OrgY", y as f32), ("ClipX", w as f32), ("ClipY", h as f32)] {
            let _ = self.vm.set_prop(c, n, 0, Value::Float(v));
        }
    }

    /// `UConsole::PreRender` (103031ed): the console's `Tick` with the viewport time since its last frame, then
    /// `ConsoleLines` (the slid-down part of the frame) and the borders `BorderSize` asks for, which shrink the frame.
    pub(crate) fn console_pre_render(&mut self, console: u32, frame: &mut ue_vm::canvas::CanvasFrame) {
        let now = self.viewport_time();
        let delta = self.console_time.map_or(0.0, |t| (now - t) as f32);
        self.console_time = Some(now);
        self.draw_event(console, "Tick", vec![Value::Float(delta)]);
        let ftol = |v: f64| if v.is_nan() || v.abs() >= 2_147_483_648.0 { 0 } else { v.trunc() as i32 };
        let pos = self.vm.fp(console, "ConsolePos") as f64;
        let fy = frame.y as f64;
        let lines = if pos > 0.0 { ftol((fy * pos).min(fy)) } else { 0 };
        let (mut border_lines, mut border_pixels) = (0, 0);
        let size = self.vm.ip(console, "BorderSize");
        if size > 1 {
            let k = (size - 1) as f64 * 0.2f32 as f64;
            border_lines = ftol((fy * k * 0.25).min(fy)).max(0);
            frame.y -= 2 * border_lines;
            let fx = frame.x as f64;
            border_pixels = ftol((fx * k * 0.25).min(fx)) & !3;
            frame.x -= 2 * border_pixels;
        }
        frame.xb += border_pixels;
        frame.yb += border_lines;
        for (n, v) in [("ConsoleLines", lines), ("BorderLines", border_lines), ("BorderPixels", border_pixels)] {
            let _ = self.vm.set_prop(console, n, 0, Value::Int(v));
        }
    }

    /// `UGameEngine::Draw` around the world (10303a71), once per engine frame after the visibility pass:
    /// * the console's `PreRender` (its `Tick`, `ConsoleLines`, borders);
    /// * `UCanvas::Update`: the canvas `Reset`s and takes the frame's size;
    /// * the player's `PreRender`; `PreRenderWindows` (`XRootWindow::PreRender`) clips the frame to the root's render
    ///   viewport (`SetClip(XB, YB, X, Y)`);
    /// * the world when that frame is not empty and the console draws it (`GetDrawWorld`: not `bNoDrawWorld`); it ends
    ///   with the pawn's `RenderOverlays`;
    /// * the player's `PostRenderFlash`; `PostRenderWindows` (`XRootWindow::PostRender`) puts the frame back and
    ///   `SetClip(0, 0, X, Y)` (the windows themselves are painted by `ui_quads`);
    /// * the player's `PostRender`, then the console's (`UConsole::PostRender`: `FrameX`/`FrameY` from the frame),
    ///   whose text and tiles land in `Vm::canvas_list`, drawn over the windows.
    pub(crate) fn engine_draw(&mut self) {
        let Some(c) = self.ensure_canvas() else { return };
        let (w, h) = self.vis_size;
        let mut frame = ue_vm::canvas::CanvasFrame { xb: 0, yb: 0, x: w, y: h };
        let console = self.console();
        if console != 0 {
            self.console_pre_render(console, &mut frame);
        }
        self.vm.canvas_frame = frame;
        self.vm.canvas_list.clear();
        let viewport = self.vm.op(self.player, "Player");
        let _ = self.vm.set_prop(c, "Viewport", 0, Value::Obj(viewport));
        self.draw_event(c, "Reset", Vec::new());
        for (n, v) in [("ClipX", Value::Float(frame.x as f32)), ("ClipY", Value::Float(frame.y as f32)), ("SizeX", Value::Int(frame.x)), ("SizeY", Value::Int(frame.y))] {
            let _ = self.vm.set_prop(c, n, 0, v);
        }
        let player = self.player;
        self.draw_event(player, "PreRender", vec![Value::Obj(c)]);
        let root = self.vm.op(player, "rootWindow");
        let mut scene = frame;
        if root != 0 {
            let r = self.vm.ui_render_rect(player, w, h);
            scene = ue_vm::canvas::CanvasFrame { xb: r[0], yb: r[1], x: r[2].max(0), y: r[3].max(0) };
            self.vm.canvas_frame = scene;
            for (n, v) in [("ClipX", Value::Float(scene.x as f32)), ("ClipY", Value::Float(scene.y as f32)), ("SizeX", Value::Int(scene.x)), ("SizeY", Value::Int(scene.y))] {
                let _ = self.vm.set_prop(c, n, 0, v);
            }
            self.canvas_set_clip(c, scene.xb, scene.yb, scene.x, scene.y);
        }
        self.vm.canvas_draws.clear();
        let draws_world = console == 0 || !self.vm.bp(console, "bNoDrawWorld");
        if scene.x > 0 && scene.y > 0 && draws_world {
            self.render_overlays(c);
        }
        self.draw_event(player, "PostRenderFlash", vec![Value::Obj(c)]);
        if root != 0 {
            self.vm.canvas_frame = frame;
            self.canvas_set_clip(c, 0, 0, frame.x, frame.y);
        }
        self.draw_event(player, "PostRender", vec![Value::Obj(c)]);
        if console != 0 {
            let _ = self.vm.set_prop(console, "FrameX", 0, Value::Float(frame.x as f32));
            let _ = self.vm.set_prop(console, "FrameY", 0, Value::Float(frame.y as f32));
            self.draw_event(console, "PostRender", vec![Value::Obj(c)]);
        }
    }

    /// `URender::DrawWorld` ends with the viewing pawn's `RenderOverlays(Canvas)` (after the depth clear): the scripts
    /// place the weapon and the item in hand at the eye (`SetLocation`/`SetRotation`), hide them when zoomed or
    /// `bHideWeapon`, and draw them with `Canvas.DrawActor` (recorded in `Vm::canvas_draws`).
    ///
    /// `URender::DrawWorld` (10b1ce37 on): none while the viewer is in `bBehindView` (dying, third-person
    /// conversations, behind view); otherwise the event goes to the viewer's `ViewTarget` (the viewer itself without
    /// one), and only while its `ShowFlags` has `SHOW_Actors` (8).
    pub(crate) fn render_overlays(&mut self, c: u32) {
        let viewer = self.player;
        if self.vm.bp(viewer, "bBehindView") {
            return;
        }
        let target = match self.vm.op(viewer, "ViewTarget") {
            0 => viewer,
            t => t,
        };
        if self.vm.ip(viewer, "ShowFlags") & 8 == 0 {
            return;
        }
        self.draw_event(target, "RenderOverlays", vec![Value::Obj(c)]);
    }

    /// What `RenderOverlays` drew with `Canvas.DrawActor` in the last engine frame (the weapon, the item in hand), each
    /// where its script put it, blended with the eye's movement since the last step and turned like the view drawn now;
    /// lit as itself (`URender::DrawActor`: its own light cache and the lights of its leaf, no leaf or fog lights).
    /// Where the items in hand are drawn this frame (location, rotation), for tests.
    pub fn hand_overlay_poses(&mut self) -> Vec<([f32; 3], [i32; 3])> {
        self.hand_overlays().into_iter().map(|d| (d.location, d.rotation)).collect()
    }

    pub(crate) fn hand_overlays(&mut self) -> Vec<dx_soft::ActorDraw> {
        let mut out = Vec::new();
        let draws = self.vm.canvas_draws.clone();
        if draws.is_empty() {
            return out;
        }
        // `RenderOverlays` placed the item against the view of the step (`CalcDrawOffset`: the eye plus an offset turned
        // by the view rotation, the view rotation with the hand's roll); the original runs it with the view it draws,
        // so the item is fixed in the view: keep its pose relative to the step's view and put it in the drawn one
        let step = self.camera();
        let cam = self.render_camera();
        let (step_rot, cam_rot) = ([step.pitch, step.yaw, step.roll], [cam.pitch, cam.yaw, cam.roll]);
        for cd in draws {
            if !self.vm.is_live(cd.actor) {
                continue;
            }
            let Some(mut d) = self.vm.mesh_draw_opts(cd.actor, true) else { continue };
            let rel = [d.location[0] - step.pos[0], d.location[1] - step.pos[1], d.location[2] - step.pos[2]];
            let w = ue_vm::rotate_vector(ue_vm::rotate_vector(rel, step_rot, true), cam_rot, false);
            d.location = [cam.pos[0] + w[0], cam.pos[1] + w[1], cam.pos[2] + w[2]];
            d.rotation = [d.rotation[0].wrapping_add(cam.pitch.wrapping_sub(step.pitch)) & 0xFFFF, d.rotation[1].wrapping_add(cam.yaw.wrapping_sub(step.yaw)) & 0xFFFF, d.rotation[2]];
            let unlit = d.unlit;
            let mut ad = Self::to_actor_draw(d, true);
            if !unlit {
                ad.lighting = Some(self.mesh_lighting(cd.actor, false));
            }
            out.push(ad);
        }
        out
    }

    /// Draws the meshes of the nearest visible actors into the frame; returns how many were drawn.
    pub(crate) fn draw_actors(&mut self, cam: &Camera, frame: &mut dx_soft::Frame) -> usize {
        let mut drawn = 0;
        for draw in self.actor_draws(cam) {
            if self.view.draw_actor(frame, cam, &draw) {
                drawn += 1;
            }
        }
        drawn
    }
}
