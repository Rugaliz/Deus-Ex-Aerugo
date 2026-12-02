//! The player's view and the picture options: the camera the scripts place, the software picture, the port's
//! settings and the renderer quality they select.

use crate::{AerugoSettings, Session};
use dx_soft::{Camera, Image};
use ue_vm::level::LoadIssue;
use ue_vm::Value;

impl Session {
    /// The camera the player sees through: where the scripts' `PlayerCalcView` put it, else the pawn's eye; the
    /// pawn's own field of view.
    pub fn camera(&mut self) -> Camera {
        // the pawn's own field of view (75 degrees as shipped; scopes, binoculars and the `FOV` command change it)
        let fov = self.vm.get_prop(self.player, "FovAngle", 0).ok().and_then(|v| v.as_f32()).filter(|f| *f >= 1.0 && *f <= 170.0).unwrap_or(self.fov);
        if let Some((_, pos, rot, _)) = self.calc_view {
            let pitch = if rot[0] & 0xFFFF > 32768 { (rot[0] & 0xFFFF) - 65536 } else { rot[0] & 0xFFFF };
            return Camera { pos, pitch, yaw: rot[1] & 0xFFFF, fov, roll: rot[2] };
        }
        let p = self.player_location();
        let eye = self.vm.get_prop(self.player, "EyeHeight", 0).ok().and_then(|v| v.as_f32()).unwrap_or(30.0);
        Camera { pos: [p[0], p[1], p[2] + eye], pitch: self.pitch, yaw: self.yaw, fov, roll: 0 }
    }

    /// The camera as the game's scripts place it (`PlayerCalcView`, asked with the player itself, its location and
    /// view rotation, as the engine does before drawing): eye height and head bob in first person, the conversation
    /// cameras, the spy drone, a view target. First person = the player's own view, not from behind.
    pub(crate) fn player_calc_view(&mut self) -> Option<(u32, [f32; 3], [i32; 3], bool)> {
        let p = self.player;
        let loc = self.player_location();
        let rot = match self.vm.get_prop(p, "ViewRotation", 0) {
            Ok(Value::Rotator(r)) => r,
            _ => return None,
        };
        let out = match self.vm.call_event_out(p, "PlayerCalcView", vec![Value::Obj(p), Value::Vector(loc), Value::Rotator(rot)]) {
            Ok(Some(out)) => out,
            Ok(None) => return None,
            Err(e) => {
                if self.issues.len() < 1000 {
                    self.issues.push(LoadIssue { actor: p, class: "player".into(), event: "PlayerCalcView".into(), error: e.to_string() });
                }
                return None;
            }
        };
        let (Some(Value::Obj(actor)), Some(Value::Vector(cl)), Some(Value::Rotator(cr))) = (out.first(), out.get(1), out.get(2)) else { return None };
        let behind = matches!(self.vm.get_prop(p, "bBehindView", 0), Ok(Value::Bool(true)));
        let actor = if *actor == 0 { p } else { *actor };
        Some((actor, *cl, *cr, actor == p && !behind))
    }

    /// The actor whose body is not drawn: the player in first person.
    pub fn hidden_actor(&self) -> u32 {
        match self.calc_view {
            Some((_, _, _, false)) => 0,
            _ => self.player,
        }
    }

    /// Renders the world from the player's eyes and marks the pawns that are in sight.
    pub fn render(&mut self, w: u32, h: u32) -> Image {
        self.set_vis_size(w, h);
        let cam = self.camera();
        let mut frame = self.view.render_frame(&cam, w, h);
        self.meshes_drawn = if self.draw_meshes { self.draw_actors(&cam, &mut frame) } else { 0 };
        let mut img = frame.into_image();
        if self.show_markers {
            self.draw_markers(&cam, &mut img);
        }
        img
    }

    /// The port's settings (`Aerugo.AerugoSettings`, written by its menu choices): their class defaults, which the
    /// menus set and save, so a change shows at once.
    pub fn aerugo_settings(&mut self) -> AerugoSettings {
        let mut get = |k: &str, d: i32| self.vm.default_value_of("AerugoSettings", k, 0).and_then(|v| v.as_i32()).unwrap_or(d);
        let quality = dx_vk::Quality {
            filter: get("TextureFilter", 5).clamp(0, 5) as u8,
            msaa: get("AntiAliasing", 4).clamp(1, 8) as u32,
            // Color Precision: 0 Original (8-bit scene, the engine's 7-bit lightmaps), else Modern (10-bit scene and
            // lightmaps without the engine's roundings; 2 was "16-bit HQ" and is Modern too)
            deep_color: get("DeepColor", 1) != 0,
            smooth_lightmaps: get("SmoothLightmaps", 1) != 0,
            pixel_lighting: get("PixelLighting", 1) != 0,
            rt_shadows: get("RTShadows", 1) != 0,
            rt_ao: get("RTAO", 1) != 0,
            bloom: get("Bloom", 0) != 0,
            fine_lighting: get("DeepColor", 1) != 0,
        };
        AerugoSettings { vsync: get("VSync", 1), frame_limit: get("FrameLimit", 0), output_rate: get("OutputRate", 0), mouse_dpi: get("MouseDPI", 800), quality, max_decals: get("MaxDecals", 1000), loudness: get("Loudness", 1), wide_view: get("WideView", 0) }
    }

    /// The picture options a renderer of this session uses: the player's settings in a window (`settings_quality`),
    /// the original's for headless pictures and tests unless asked otherwise.
    pub fn quality(&mut self) -> dx_vk::Quality {
        // `DX_QUALITY=filter,msaa,deep,lightmaps,pixel,rt_shadows,rt_ao,bloom,fine` (numbers): for comparing the options one
        // by one
        if let Ok(v) = std::env::var("DX_QUALITY") {
            let n: Vec<u32> = v.split(',').map(|x| x.trim().parse().unwrap_or(0)).collect();
            let g = |i: usize| n.get(i).copied().unwrap_or(0);
            return dx_vk::Quality { filter: g(0) as u8, msaa: g(1).max(1), deep_color: g(2) != 0, smooth_lightmaps: g(3) != 0, pixel_lighting: g(4) != 0, rt_shadows: g(5) != 0, rt_ao: g(6) != 0, bloom: g(7) != 0, fine_lighting: g(8) != 0 };
        }
        if self.settings_quality {
            self.aerugo_settings().quality
        } else {
            dx_vk::Quality::ORIGINAL
        }
    }

    /// Follows a change of the picture options: the renderer remakes its pipelines and targets, and gets the map again
    /// (with the world's lighting sent again in full).
    pub fn follow_quality(&mut self, r: &mut dx_vk::renderer::Renderer) -> Result<(), String> {
        let q = self.quality();
        let changed = r.set_quality(q).map_err(|e| e.to_string())?;
        self.vk_quality = Some(r.quality());
        if changed {
            self.reload_vk_world(r)?;
            self.world_light = None;
            self.wants_world_light = true;
            eprintln!("picture options: {:?}", r.quality());
        }
        Ok(())
    }

    /// Follows settings that can change while playing: the brightness (`[WinDrv.WindowsClient] Brightness`, which the
    /// Brightness screen and the `BRIGHTNESS` command save), the mouse DPI, and the sound options the Sound screen
    /// saves (reverse stereo, surround). Cheap: the host calls it a few times a second.
    pub fn follow_settings(&mut self) {
        if !self.brightness_fixed {
            if let Some(b) = self.vm.reg.config_value("System", "WinDrv.WindowsClient", "Brightness").and_then(|v| v.trim().parse::<f32>().ok()) {
                self.brightness = b.clamp(0.0, 1.0);
            }
        }
        let settings = self.aerugo_settings();
        let dpi = settings.mouse_dpi.clamp(100, 32000);
        self.mouse_scale = 400.0 / dpi as f32;
        self.max_decals = settings.max_decals.max(0) as usize;
        // headless pictures and tests draw as the original unless they ask for the player's settings
        ue_bsp::scene::set_wide_view(self.settings_quality && settings.wide_view != 0);
        if let Some(mut a) = self.audio.take() {
            a.read_settings(&mut self.vm);
            a.mixer.lock().unwrap().loudness = settings.loudness != 0;
            self.audio = Some(a);
        }
    }

    /// A boolean of the configured render device's ini section (`[Engine.Engine] GameRenderDevice`, e.g.
    /// `[D3DDrv.D3DRenderDevice] UseVSync`); `None` when absent.
    pub fn render_device_flag(&mut self, key: &str) -> Option<bool> {
        let dev = self.vm.reg.config_value("System", "Engine.Engine", "GameRenderDevice")?;
        let v = self.vm.reg.config_value("System", dev.trim(), key)?;
        Some(v.trim().eq_ignore_ascii_case("true") || v.trim() == "1")
    }
}
