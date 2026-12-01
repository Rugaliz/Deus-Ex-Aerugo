//! Input for menus, the console and the HUD (keys, characters, the mouse) through the window system, the window
//! system's draw list, console commands, and the engine requests scripts make.

use crate::Session;
use ue_vm::level::LoadIssue;
use ue_vm::Value;

impl Session {
    /// The window system's draw list for a `w` x `h` screen: the HUD and whatever windows are open, as rectangles for the
    /// Vulkan renderer. Also gives the windows the current camera (for `ConvertVectorToCoordinates`).
    pub fn ui_quads(&mut self, w: u32, h: u32) -> Vec<dx_vk::ui::UiQuad> {
        self.vm.ui_enable_views(true);
        let cam = self.render_camera();
        // the root window's frame is the main view's master frame (the scene frame's size)
        let frame = self.scene_view(&cam).map(|(c, r)| ue_vm::ui::ViewInfo { pos: c.pos, rot: [c.pitch, c.yaw, c.roll], fov_deg: c.fov, width: r[2] as f32, height: r[3] as f32 });
        self.vm.ui_set_view(frame);
        let t = self.viewport_time();
        self.vm.ui_set_time(t);
        let mut list = self.vm.ui_paint(self.player, w as f32, h as f32);
        // the canvas draws of the engine frame (the console's `PostRender`) come after the windows
        list.extend(self.vm.canvas_list.iter().cloned());
        list.iter()
            .filter_map(|c| {
                let path = self.vm.reg.obj_path(ue_registry::ObjId(c.tex)).to_string();
                (!path.is_empty()).then_some(dx_vk::ui::UiQuad { texture: path, rect: [c.x, c.y, c.w, c.h], uv: [c.u, c.v, c.ul, c.vl], color: c.color, poly_flags: c.poly_flags })
            })
            .collect()
    }

    /// The player's screen flash as the engine hands it to the renderer: `FlashFog` and half of `FlashScale`, each
    /// component clamped to 0..1 (`UGameEngine::Draw`).
    pub fn screen_flash(&mut self) -> Option<([f32; 3], [f32; 3])> {
        let vec = |s: &mut Session, name: &str| match s.vm.get_prop(s.player, name, 0) {
            Ok(ue_vm::Value::Vector(v)) => Some(v),
            _ => None,
        };
        let scale = vec(self, "FlashScale")?;
        let fog = vec(self, "FlashFog")?;
        let c = |v: f32| v.clamp(0.0, 1.0);
        Some(([c(fog[0]), c(fog[1]), c(fog[2])], [c(scale[0] * 0.5), c(scale[1] * 0.5), c(scale[2] * 0.5)]))
    }

    /// The level's `TimeSeconds` (drives auto-panning surfaces and light effects).
    pub fn level_time(&mut self) -> f32 {
        let l = self.vm.level;
        self.vm.get_prop(l, "TimeSeconds", 0).ok().and_then(|v| v.as_f32()).unwrap_or(0.0)
    }

    /// Does the window system have the mouse (a menu or screen is open)? Then mouse input goes to it, not to the view.
    pub fn ui_wants_mouse(&self) -> bool {
        self.vm.ui_wants_mouse(self.player)
    }

    /// Does the window system have the keyboard? Then keys go to it, not to the player's bindings.
    pub fn ui_wants_keyboard(&self) -> bool {
        self.vm.ui_wants_keyboard(self.player)
    }

    /// The viewport's console (`UViewport::Console`), 0 without one.
    pub(crate) fn console(&mut self) -> u32 {
        let viewport = self.vm.op(self.player, "Player");
        if viewport == 0 { 0 } else { self.vm.op(viewport, "Console") }
    }

    /// `UEngine::InputEvent`: the console's `KeyEvent(Key, Action, Delta)` sees every key, button and axis event before
    /// the window system and the bindings; true = it took the event (a taken release still reaches the bindings, as
    /// the engine's `PreProcess` does). Actions: 1 press, 3 release, 4 axis.
    pub fn console_key_event(&mut self, code: u8, action: u8, delta: f32) -> bool {
        let c = self.console();
        if c == 0 {
            return false;
        }
        match self.vm.send_event(c, "KeyEvent", vec![Value::Byte(code), Value::Byte(action), Value::Float(delta)]) {
            Ok(Some(Value::Bool(b))) => b,
            Ok(_) => false,
            Err(e) => {
                self.issues.push(LoadIssue { actor: c, class: "console".into(), event: "KeyEvent".into(), error: e.to_string() });
                false
            }
        }
    }

    /// `UEngine::Key`: a typed character goes to the console's `KeyType` first; true = it took it.
    pub fn console_key_type(&mut self, ch: char) -> bool {
        let c = self.console();
        if c == 0 {
            return false;
        }
        // the console gets the character's low byte (`UEngine::Key` truncates it), the window system all of it
        let code = ch as u32 & 0xFF;
        match self.vm.send_event(c, "KeyType", vec![Value::Byte(code as u8)]) {
            Ok(Some(Value::Bool(b))) => b,
            Ok(_) => false,
            Err(e) => {
                self.issues.push(LoadIssue { actor: c, class: "console".into(), event: "KeyType".into(), error: e.to_string() });
                false
            }
        }
    }

    /// A key or button for the window system (engine key code). True when it took the event.
    pub fn ui_key(&mut self, code: u8, down: bool) -> bool {
        self.vm.ui_process_key(self.player, code as i32, if down { 1 } else { 3 })
    }

    /// An axis event (`IST_Axis`, action 4) of a mouse axis through `XRootWindow::Process` (`HandleButtons`: the
    /// windows under the cursor get `RawMouseButtonPressed` with action 4). True when the window system took it.
    pub fn ui_axis(&mut self, code: u8) -> bool {
        self.vm.ui_process_key(self.player, code as i32, 4)
    }

    /// A typed character for the window system. True when it took it.
    pub fn ui_char(&mut self, c: char) -> bool {
        self.vm.ui_process_char(self.player, c)
    }

    /// The mouse is at pixel `(x, y)` of a `w` x `h` window; the cursor of the window system follows.
    pub fn ui_mouse_abs(&mut self, x: f32, y: f32, w: f32, h: f32) -> bool {
        let root = self.vm.ui_root(self.player);
        if root == 0 {
            return false;
        }
        let [_, _, rw, rh] = self.vm.ui_geometry(root);
        if w <= 0.0 || h <= 0.0 {
            return false;
        }
        // the scene may sit inside black bars
        let (mut fx, mut fy) = (x / w, y / h);
        if let Some([rx, ry, rwf, rhf]) = self.view_rect {
            fx = ((fx - rx) / rwf).clamp(0.0, 1.0);
            fy = ((fy - ry) / rhf).clamp(0.0, 1.0);
        }
        let took = self.vm.ui_mouse_position(self.player, fx * rw, fy * rh);
        self.ui_mouse_last = Some(self.ui_cursor());
        took
    }

    /// A typed character through `UEngine::Key`: the console's `KeyType`, then the root when it handles the keyboard.
    /// True when either took it.
    pub fn type_char(&mut self, ch: char) -> bool {
        if self.console_key_type(ch) {
            return true;
        }
        if self.ui_wants_keyboard() {
            self.ui_char(ch);
            return true;
        }
        false
    }

    /// Moves the window system's cursor by `step` (screen heights) from where it is; `at` is where this left it last,
    /// with the fraction the window system does not keep. Returns the new place.
    pub fn ui_move_cursor(&mut self, at: (f32, f32), step: (f32, f32)) -> (f32, f32) {
        let root = self.vm.ui_root(self.player);
        if root == 0 {
            return at;
        }
        let [_, _, rw, rh] = self.vm.ui_geometry(root);
        // moved by something else meanwhile (the mouse, a script): on from there
        let now = self.ui_cursor();
        let (x, y) = if (at.0.trunc(), at.1.trunc()) == now { at } else { now };
        let (x, y) = ((x + step.0 * rh).clamp(0.0, (rw - 1.0).max(0.0)), (y + step.1 * rh).clamp(0.0, (rh - 1.0).max(0.0)));
        self.vm.ui_mouse_position(self.player, x, y);
        for code in [0xE4u8, 0xE5] {
            self.ui_axis(code);
        }
        // (the pointer of the system stays where it is until the mouse moves)
        self.ui_mouse_last = Some(self.ui_cursor());
        (x, y)
    }

    /// The window system's cursor, in root window units.
    pub fn ui_cursor(&self) -> (f32, f32) {
        let root = self.vm.ui_root(self.player);
        (self.vm.ui_float(root, "mouseX"), self.vm.ui_float(root, "mouseY"))
    }

    /// Where the OS pointer has to go (pixels of a `w` x `h` window) when a script moved the cursor (`SetCursorPos`)
    /// since the last host mouse event; `None` when it did not.
    pub fn ui_cursor_warp(&mut self, w: f32, h: f32) -> Option<(f32, f32)> {
        let root = self.vm.ui_root(self.player);
        if root == 0 || !self.ui_wants_mouse() {
            return None;
        }
        let now = self.ui_cursor();
        if self.ui_mouse_last == Some(now) || self.ui_mouse_last.is_none() {
            self.ui_mouse_last = Some(now);
            return None;
        }
        self.ui_mouse_last = Some(now);
        let [_, _, rw, rh] = self.vm.ui_geometry(root);
        if rw <= 0.0 || rh <= 0.0 {
            return None;
        }
        let (mut fx, mut fy) = ((now.0 + 0.5) / rw, (now.1 + 0.5) / rh);
        if let Some([rx, ry, rwf, rhf]) = self.view_rect {
            fx = fx * rwf + rx;
            fy = fy * rhf + ry;
        }
        Some((fx * w, fy * h))
    }

    /// Opens a menu screen by class name (`MenuScreenSound`) on the root window, for screenshots of screens.
    pub fn open_menu_screen(&mut self, class: &str) -> bool {
        let root = self.vm.ui_root(self.player);
        let Some(c) = self.vm.reg.class_by_name(class) else { return false };
        let path = self.vm.reg.class(c).path.clone();
        let cls = ue_vm::Value::Obj(self.vm.reg.obj_id(&path).0);
        root != 0 && self.vm.call_by_name(root, "InvokeMenuScreen", vec![cls, ue_vm::Value::Bool(true)]).is_ok()
    }

    /// Is the view lit (the viewing player's `RendMap` 5, `REN_DynLight`)? Render.dll sets up surface and actor lights
    /// only then; the `Matrix` cheat switches to `RMODE 6` (plain textures).
    pub fn lit_view(&mut self) -> bool {
        self.vm.ip(self.player, "RendMap") == 5
    }

    /// Runs a console command line as the console hands it to the viewport (`ShowMainMenu`, `RMODE 6`, `SetRes
    /// 1024x768`): the whole chain of `ue_vm::console`. Returns whether something took it.
    pub fn exec(&mut self, line: &str) -> bool {
        match self.vm.exec_viewport_line(self.player, line) {
            Ok((taken, _)) => {
                self.perform_engine_requests();
                taken
            }
            Err(e) => {
                self.issues.push(LoadIssue { actor: self.player, class: "input".into(), event: "Exec".into(), error: format!("{line}: {e}") });
                false
            }
        }
    }

    /// What console commands asked the engine to do after the frame.
    pub(crate) fn perform_engine_requests(&mut self) {
        use ue_vm::console::EngineRequest;
        for r in std::mem::take(&mut self.vm.engine_requests) {
            match r {
                EngineRequest::Exit => self.quit = true,
                // the port cannot start itself again: it leaves (Exit follows)
                EngineRequest::Relaunch(_) => {}
                EngineRequest::Reconnect => {
                    self.vm.travel_request = Some(ue_vm::travel::TravelRequest { url: self.map_name.clone(), items: false });
                }
                // screenshots of the running game are not written (the original writes ShotNNNN.bmp into the game
                // folder); the renderer keeps no caches a flush would drop
                EngineRequest::Shot | EngineRequest::Flush => {}
            }
        }
    }
}
