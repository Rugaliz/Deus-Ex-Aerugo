//! An interactive session on the headless engine: a map loaded into the VM with all its actors running, a walking player
//! pawn driven by input, and the software renderer's view from the player's eyes with simple markers for pawns.
//! No window code lives here (see `main.rs`), so the whole loop can run and be tested without a display.
#![forbid(unsafe_code)]

pub mod audio;
pub mod clock;
pub mod corona;
pub mod detail;
pub mod display;
pub mod language;
pub mod mods;
mod mover_light;
mod savegame;
mod visibility;
mod world_light;
mod canvas;
mod draw_lists;
mod lighting;
mod markers;
pub mod pad;
mod subviews;
mod texture_anim;
mod third_person;
mod travel;
mod ui;
mod view;
mod vulkan;

pub use dx_input;
pub use visibility::ListedMovers;
use third_person::ClipFrame;

use dx_soft::MapView;
use std::path::Path;
use ue_registry::Registry;
use ue_vm::level::LoadIssue;
use ue_vm::{Value, Vm};

/// One frame of player input.
#[derive(Debug, Clone, Copy, Default)]
pub struct Input {
    /// -1..1, positive forward.
    pub forward: f32,
    /// -1..1, positive to the right.
    pub strafe: f32,
    pub jump: bool,
    pub run: bool,
    /// The use key (frob): opens the door in front of the player.
    pub use_key: bool,
    /// Look change in rotator units (65536 per turn); positive yaw turns left, positive pitch looks up.
    pub yaw: i32,
    pub pitch: i32,
}

/// An axis-aligned box: minimum and maximum corner.
type Aabb = ([f32; 3], [f32; 3]);
/// A visibility pass's actor candidates and mesh boxes (`Session::step_vis`).
type StepVis = (Option<std::rc::Rc<Vec<(u32, u8)>>>, ue_registry::FxHashMap<u32, Option<Aabb>>);
/// Render bounds per node, with the model they were made for (movers filtered in, model generation, map package).
type RenderBounds = ((bool, u64, usize), Vec<Option<Aabb>>);
/// The mover tracker of a level model: the model it was made for (generation, address, surface count), the tracker
/// and the movers filtered into it.
type BrushTracker = ((u32, usize, usize), dx_vis::dynbsp::Tracker, Vec<u32>);
/// The model's light list it was made for, its distinct lights, and each list entry's index among them.
type VolumetricIndex = (Vec<u32>, Vec<u32>, std::rc::Rc<[u32]>);
/// A surface whose texture heads an animation chain: the texture's key and id.
type AnimSurface = ((String, usize), u32);
/// What a visibility pass drew: the actors, and the particles (generator, index).
type Picked = (ue_registry::FxHashSet<u32>, ue_registry::FxHashSet<(u32, usize)>);
/// `render_vk_bench_thread`'s answer: the frame before's renderer phases and its GPU time.
pub type BenchFrame = (Vec<(&'static str, f64)>, Option<f64>);

pub struct Session {
    /// The levels of the running mission left for another of its maps, by lower-case map name: the original's
    /// `<Save>\Current\<map>.dxs` files (`DDeusExGameEngine::Browse`, `SaveCurrentLevel`). Kept in memory here and
    /// written into each saved game.
    pub current_levels: std::collections::HashMap<String, ue_vm::save::Snapshot>,
    pub vm: Vm,
    pub view: MapView,
    pub player: u32,
    pub pitch: i32,
    pub yaw: i32,
    /// Script errors met while ticking (the world keeps running past them).
    pub issues: Vec<LoadIssue>,
    pub frames: u64,
    pub fov: f32,
    /// Draw outlines around pawns in sight (on top of their meshes).
    pub show_markers: bool,
    /// Draw actor meshes (on by default).
    pub draw_meshes: bool,
    /// Sprites and decals (the CPU renderer draws neither, so comparisons with it turn them off).
    pub draw_sprites: bool,
    /// Draw the window system (HUD) over the Vulkan view.
    pub show_ui: bool,
    /// Set when the game asked to quit (`quit`/`exit` console command).
    pub quit: bool,
    /// Number of actor meshes drawn in the last frame.
    pub meshes_drawn: usize,
    /// Mouse counts are multiplied by this before they reach the game: 400 / the mouse's DPI (`AerugoSettings`).
    pub mouse_scale: f32,
    /// `brightness` was given on the command line: the ini's setting does not replace it.
    pub brightness_fixed: bool,
    /// Renderers use the player's picture options (`quality`); off for headless pictures and tests (the original's).
    pub settings_quality: bool,
    /// The picture options the Vulkan renderer has in effect (what the device can do of `quality`); `None` before one.
    pub vk_quality: Option<dx_vk::Quality>,
    /// How many of the newest decals (`DeusExDecal`: blood, bullet holes, scorch marks) are kept however long they are
    /// out of sight (`AerugoSettings.MaxDecals`, read by `follow_settings`); 0: as the original, where a decal not
    /// drawn within the last second goes some 20 s after it appeared.
    pub max_decals: usize,
    /// The decals in the order they appeared (for `max_decals`).
    decal_order: Vec<u32>,
    /// The game was paused by `focus_changed` (and is unpaused when the window has the focus again).
    focus_paused: bool,
    /// The last frame's preparation phases (`prepare_vk_frame`), in milliseconds.
    prep_ms: Vec<(&'static str, f64)>,
    /// Mesh actors' world bounding boxes during one visibility pass (`compute_visibility` empties it).
    vis_boxes: ue_registry::FxHashMap<u32, Option<Aabb>>,
    /// The actors that may give a light item or a sprite in this visibility pass (`vis_candidates`).
    vis_cands: Option<std::rc::Rc<Vec<(u32, u8)>>>,
    /// The main view's step pass's `vis_cands` and `vis_boxes`, set aside for the frame walks until the next step
    /// (`frame_walk`; the viewport windows' passes after it start their own).
    step_vis: Option<StepVis>,
    /// The next `compute_visibility` is a frame walk: it keeps `vis_cands` and `vis_boxes` and leaves the brush tracker
    /// as the step's pass left it.
    vis_reuse: bool,
    /// Package index of the map in the VM's registry.
    map_pkg: usize,
    /// Draw the Vulkan view with the map's lightmaps (default) or with the flat shading of the CPU renderer.
    pub lightmaps: bool,
    /// Brightness (gamma) as in `DeusEx.ini`; 0.6 as shipped, 0.5 = untouched. Applied to the Vulkan view only.
    pub brightness: f32,
    world_lighting: Option<dx_light::MapLighting>,
    prev_use: bool,
    /// Key bindings and the state of held keys; feed it key/axis events, then call `step_bound`.
    pub input: dx_input::InputProcessor,
    game: std::path::PathBuf,
    pub audio: Option<audio::Audio>,
    /// Name of the map being played.
    pub map_name: String,
    map_changed: bool,
    /// Key bindings shared with the scripts' `KEYNAME`/`KEYBINDING`/`SET INPUT` console commands; `bool` = changed.
    shared_bindings: std::rc::Rc<std::cell::RefCell<(dx_input::Bindings, bool)>>,
    /// Resolution and fullscreen, shared with the console commands of the Display menu (`display.rs`).
    pub display: std::rc::Rc<std::cell::RefCell<display::Display>>,
    /// Where the scene shows inside the window, as fractions `[x, y, w, h]` (black bars around it), for mouse positions.
    pub view_rect: Option<[f32; 4]>,
    /// The root's cursor position after the last host mouse event (root units): a script move changes it.
    ui_mouse_last: Option<(f32, f32)>,
    /// The viewport time of the console's last `PreRender` (its `Tick` gets the time since).
    console_time: Option<f64>,
    /// The last step that had mouse movement turned the view by it (the player's scripts apply mouse look): only then
    /// does `render_camera` show the pending mouse turn ahead of the simulation.
    pub(crate) mouse_turns_view: bool,
    /// The version of each run-time texture the renderer was last given.
    runtime_published: std::collections::HashMap<u32, u64>,
    /// Fixed-step simulation and the blend of the drawn frame between steps (`advance`, `render_camera`).
    pub clock: clock::FrameClock,
    /// The view the game's `PlayerCalcView` chose after the last step: (view actor, camera location, camera rotation,
    /// first person). `None` before the first step or when the event failed.
    pub calc_view: Option<(u32, [f32; 3], [i32; 3], bool)>,
    /// Per-surface poly flags with texture flags merged, for the visibility pass (map package, flags).
    vis_flags: Option<(usize, Vec<u32>)>,
    /// The moving-brush tracker of the current level (`ULevel::BrushTracker`; it filters the movers into the VM's level
    /// model) and the poly flags of the movers' surfaces, keyed by the level's `LevelInfo` actor, map package and the
    /// model's surface count (a reloaded model needs a new tracker).
    brush_tracker: Option<BrushTracker>,
    /// Model-space polygons of each mover brush (by export of the map package).
    brush_polys: std::collections::HashMap<usize, Vec<dx_vis::dynbsp::Poly>>,
    /// The tracker generation the level's collision was last given.
    brush_tracker_synced: u64,
    /// The walk's repaired render bounds (`dx_vis::bound::repaired_render_bounds`) and the model they were made for
    /// (movers filtered in, the VM model's generation, the map package).
    render_bounds: Option<RenderBounds>,
    /// `brush_export`'s answers by brush object id (registry ids stay for the session).
    brush_exports: ue_registry::FxHashMap<u32, Option<(usize, usize)>>,
    /// The stored level model's subtree polygon boxes (`dx_vis::bound::static_subtree_bounds`) and its map package.
    static_subtree_bounds: Option<(usize, Vec<Option<Aabb>>)>,
    /// The model's light list (`Vm::model_light_actors`) it was made for, its distinct lights, and each entry's index
    /// among them (the visibility walk's volumetric lights read each light once).
    vol_index: Option<VolumetricIndex>,
    /// Filter the movers into the BSP the visibility walk sees (default on; off for comparisons).
    pub vis_movers: bool,
    /// The last visibility pass (one per simulation step, after the actors tick) for the map it ran on: what the main
    /// view draws.
    vis_cache: Option<(usize, Vec<dx_vis::walk::FrameVis>)>,
    /// The camera and screen size of that pass (`frame_walk` compares a window frame's camera with it).
    vis_cam: Option<(dx_soft::Camera, i32, i32)>,
    /// False for the simulation steps of a window frame before its last: they skip the frame's drawing work.
    draw_this_step: bool,
    /// Size in pixels of the main view last drawn (the visibility pass works on that screen; 800x600 until drawn).
    vis_size: (i32, i32),
    /// The per-frame part of the world lightmaps (made once a Vulkan renderer with lightmaps exists).
    world_light: Option<world_light::WorldLight>,
    wants_world_light: bool,
    /// The light manager's persistent "ray misses the fog volume" shortcut flag (a global in the original).
    fog_skip: bool,
    /// Actor lighting per drawn frame: frame counter, last viewport time and fade step (`SetupForActor`).
    light_frame: u32,
    light_time: f64,
    light_step: i32,
    /// The `Canvas` object the engine hands `RenderOverlays` (made on first use, again after a level change).
    canvas: u32,
    /// Third-person items of the pawns drawn in the last engine frame (pawn, item, the item's pose):
    /// `DrawActorSprite` draws them on the pawn's weapon triangle.
    third_person: Vec<(u32, u32, ue_vm::animation::MeshDraw)>,
    /// Per map: the surfaces whose texture heads an animation chain (surface index -> texture key and id).
    anim_surfs: Option<(usize, std::collections::HashMap<usize, AnimSurface>)>,
    /// The chain index each animated surface texture shows (set once per engine frame, read by the renderer).
    anim_frames: std::collections::HashMap<(String, usize), usize>,
    /// The engine's corona table (light, brightness) and the real time of the last corona pass.
    coronas: [(u32, f32); corona::MAX_CORONAS],
    corona_time: Option<f64>,
    /// Per viewport-window view of the last paint: the actors and particles its own visibility pass drew.
    subview_vis: Vec<Option<Picked>>,
    /// Surface texture (map object reference) -> its detail texture and size (`MapView::surface_detail`), cached.
    surface_details: std::collections::HashMap<i32, Option<(String, [f32; 2])>>,
    /// Per viewport window of the last paint: the coronas its frame drew (`DrawFrame` corona pass), as screen tiles.
    subview_coronas: Vec<Vec<dx_vk::ui::UiQuad>>,
    /// Each view's whole visibility pass (its frames), for drawing it through its own lists.
    subview_frames: Vec<Option<Vec<dx_vis::walk::FrameVis>>>,
}

/// Full deflection of a movement axis (what the input layer feeds `aForward`/`aStrafe`).
const AXIS: f32 = 6400.0;

fn set(vm: &mut Vm, a: u32, name: &str, v: Value) {
    let _ = vm.set_prop(a, name, 0, v);
}

/// A mover whose brush the renderer must have before the frame is drawn (`sync_movers`, `finish_vk_packet`): where it
/// stands now (its lightmaps are baked there), and whether it is in this frame's list of movers drawn whole.
struct MoverBrush {
    actor: u32,
    export: usize,
    location: [f32; 3],
    rotation: [i32; 3],
    drawn: bool,
}

impl Session {
    /// The window lost (`false`) or got back (`true`) the keyboard focus. With the Aerugo option `PauseOnFocusLoss`
    /// (`[Aerugo.AerugoSettings]` in `Aerugo.ini`, 0 by default) the game pauses as a menu pauses it (the player's
    /// `SetPause`) and goes on when the focus comes back, unless something else paused it. The original runs on: its
    /// window driver sends `SETPAUSE 1` on `WM_KILLFOCUS` (WinDrv `ViewportWndProc`), which no exec function answers.
    pub fn focus_changed(&mut self, focused: bool) {
        if focused {
            if std::mem::take(&mut self.focus_paused) && self.player != 0 && self.vm.is_live(self.player) {
                let _ = self.vm.call_by_name(self.player, "SetPause", vec![Value::Bool(false)]);
            }
            return;
        }
        let on = self.vm.reg.config_value("Aerugo", "Aerugo.AerugoSettings", "PauseOnFocusLoss").is_some_and(|v| {
            let v = v.trim();
            v == "1" || v.eq_ignore_ascii_case("true")
        });
        if on && self.player != 0 && self.vm.is_live(self.player) && !self.vm.is_paused() {
            let _ = self.vm.call_by_name(self.player, "SetPause", vec![Value::Bool(true)]);
            self.focus_paused = self.vm.is_paused();
        }
    }
}

impl Session {
    /// Loads the map into the VM (running its start-up events) and drops the player at the first `PlayerStart`.
    pub fn open(game: &Path, map: &str) -> Result<Session, String> {
        let mut reg = Registry::load_game(game).map_err(|e| e.to_string())?;
        let mods = ue_package::mods::current();
        if !mods.names.is_empty() {
            eprintln!("mods: {} ({} packages, {} replacement textures, {} replacement meshes, {} replacement texts)", mods.names.join(", "), mods.packages.len(), mods.textures.len(), mods.meshes.len(), mods.texts.len());
        }
        // class defaults come from the game's ini files and the port's own per-user layer, localised text from the .int files
        reg.set_config(ue_config::Config::new(&game.join("System"), config_dir().as_deref()));
        let mut vm = Vm::new(reg);
        // the port's menus: settings of today's hardware instead of 2000's (`Aerugo`)
        vm.apply_port_menus();
        // the engine's entry level first, as `UGameEngine::Init` does (no bootstrap world: its objects would draw names)
        vm.load_entry_level(&game.join("Maps")).map_err(|e| e.to_string())?;
        // the map as browsed (`DX.dx` from `[URL] LocalMap`, or a bare name); the file is `<name>.dx`
        let url_map = map.to_string();
        let map = map.strip_suffix(".dx").or_else(|| map.strip_suffix(".DX")).unwrap_or(map);
        vm.url_map = url_map;
        let pi = vm.reg.add_package(&game.join("Maps").join(format!("{map}.dx")), map).map_err(|e| e.to_string())?;
        let load = vm.load_level(pi).map_err(|e| e.to_string())?;
        let view = MapView::open(game, map)?;
        let rot = view.find_actor("PlayerStart").map(|(_, r)| r).unwrap_or([0.0; 3]);
        let player = vm.login_player("JCDentonMale").map_err(|e| e.to_string())?;
        vm.save_dir = Session::default_save_dir();
        let mut s = Session { current_levels: Default::default(), vm, view, player, pitch: 0, yaw: rot[1] as i32, issues: load.issues, frames: 0, fov: 90.0, show_markers: false, draw_meshes: true, draw_sprites: true, show_ui: true, quit: false, meshes_drawn: 0, map_pkg: pi, lightmaps: true, brightness: 0.6, world_lighting: None, prev_use: false, input: dx_input::InputProcessor::new(load_bindings()), game: game.to_path_buf(), audio: None, map_name: map.to_string(), map_changed: false, shared_bindings: Default::default(), display: Default::default(), view_rect: None, clock: Default::default(), calc_view: None, vis_flags: None, brush_tracker: None, brush_polys: Default::default(), vis_movers: true, brush_tracker_synced: 0, render_bounds: None, brush_exports: Default::default(), static_subtree_bounds: None, vol_index: None, vis_cache: None, vis_cam: None, vis_size: (800, 600), world_light: None, wants_world_light: false, fog_skip: false, light_frame: 0, light_time: 0.0, light_step: 0, canvas: 0, third_person: Vec::new(), anim_surfs: None, anim_frames: Default::default(), coronas: [(0, 0.0); corona::MAX_CORONAS], corona_time: None, subview_vis: Vec::new(), subview_coronas: Vec::new(), subview_frames: Vec::new(), surface_details: Default::default(), draw_this_step: true, ui_mouse_last: None, console_time: None, mouse_turns_view: true, runtime_published: Default::default(), prep_ms: Vec::new(), vis_boxes: Default::default(), vis_cands: None, step_vis: None, vis_reuse: false, mouse_scale: 0.5, brightness_fixed: false, settings_quality: false, vk_quality: None, max_decals: 0, decal_order: Vec::new(), focus_paused: false };
        s.shade_filled_faces();
        s.install_key_commands();
        s.apply_yaw();
        s.vm.ui_after_browse(s.player);
        Ok(s)
    }

    /// The host's part of the console command chain (`ue_vm::console`): the input system (`KEYNAME <n>`, `KEYBINDING
    /// <key>`, the button and axis commands, aliases), its key bindings (`GET`/`SET INPUT <key> [command]`, saved to
    /// the user's `Input.ini`) and the window's display commands.
    fn install_key_commands(&mut self) {
        use ue_vm::console::HostExec;
        *self.shared_bindings.borrow_mut() = (self.input.bindings.clone(), false);
        let shared = self.shared_bindings.clone();
        let display = self.display.clone();
        self.vm.host_console = Some(Box::new(move |_vm: &mut ue_vm::Vm, stage: HostExec, cmd: &str| {
            let words: Vec<&str> = cmd.split_whitespace().collect();
            let verb = words.first().map(|w| w.to_ascii_lowercase()).unwrap_or_default();
            match stage {
                HostExec::Window => display.borrow_mut().console(cmd),
                HostExec::Alias => shared.borrow().0.alias(cmd).map(str::to_string),
                HostExec::Input => match verb.as_str() {
                    // `KEYNAME n`: `appAtoi`, the name of that key number ("" for none)
                    "keyname" => {
                        let n = words.get(1).map(|w| w.trim_start_matches('-').chars().take_while(char::is_ascii_digit).collect::<String>()).and_then(|d| d.parse::<i32>().ok()).unwrap_or(0);
                        Some(u8::try_from(n).ok().and_then(dx_input::key_name).unwrap_or("").to_string())
                    }
                    // `KEYBINDING key`: an unknown key name is taken with no output
                    "keybinding" => Some(words.get(1).and_then(|k| dx_input::key_code(k)).map(|c| shared.borrow().0.binding(c).unwrap_or("").to_string()).unwrap_or_default()),
                    // the input layer keeps buttons and axes itself (`dx_input`); typed ones are taken
                    "button" | "pulse" | "toggle" | "axis" => Some(String::new()),
                    _ => None,
                },
                HostExec::InputConfig => {
                    let code = dx_input::key_code(words.get(2)?)?;
                    if verb == "get" {
                        return Some(shared.borrow().0.binding(code).unwrap_or("").to_string());
                    }
                    let rest = cmd.trim_start().splitn(4, char::is_whitespace).nth(3).unwrap_or("").trim().trim_matches('"').to_string();
                    let mut sh = shared.borrow_mut();
                    sh.0.bind(code, &rest);
                    sh.1 = true;
                    Some(String::new())
                }
            }
        }));
    }

    /// Takes over key bindings the scripts changed and saves them.
    fn sync_bindings(&mut self) {
        let changed = std::mem::take(&mut self.shared_bindings.borrow_mut().1);
        if changed {
            let b = self.shared_bindings.borrow().0.clone();
            if let Some(dir) = config_dir() {
                let path = dir.join("Input.ini");
                if let Err(e) = std::fs::create_dir_all(&dir).and_then(|_| ue_config::write_atomic(&path, b.to_ini().as_bytes())) {
                    eprintln!("config: cannot write {}: {e}", path.display());
                }
            }
            self.input.bindings = b;
        }
    }

    /// Writes the host-owned look angles into the pawn (`Rotation` has no pitch for the player, `ViewRotation` has).
    fn apply_yaw(&mut self) {
        set(&mut self.vm, self.player, "Rotation", Value::Rotator([0, self.yaw & 0xFFFF, 0]));
        set(&mut self.vm, self.player, "ViewRotation", Value::Rotator([self.pitch & 0xFFFF, self.yaw & 0xFFFF, 0]));
    }

    /// Connects the session to an audio mixer (the device's, or an offline one) and starts the level's music.
    pub fn attach_audio(&mut self, mixer: std::sync::Arc<std::sync::Mutex<dx_audio::Mixer>>) {
        // the volumes of the audio section of the ini (0-255)
        {
            let vol = |vm: &mut Vm, key: &str| vm.reg.config_value("System", "Galaxy.GalaxyAudioSubsystem", key).and_then(|v| v.trim().parse::<f32>().ok()).map(|v| (v / 255.0).clamp(0.0, 1.0));
            let mut m = mixer.lock().unwrap();
            if let Some(v) = vol(&mut self.vm, "MusicVolume") {
                m.music_volume = v;
            }
            if let Some(v) = vol(&mut self.vm, "SoundVolume") {
                m.sound_volume = (v * 255.0).round() as u8;
            }
            if let Some(v) = vol(&mut self.vm, "SpeechVolume") {
                m.speech_volume = (v * 255.0).round() as u8;
            }
            // Galaxy's effect channels: 128 (the original's ini setting allowed 4 to 16, for 2000's processors; a busy
            // scene then dropped sounds)
            m.set_effects_channels(EFFECTS_CHANNELS);
        }
        let mut a = audio::Audio::new(&self.game, mixer);
        a.read_settings(&mut self.vm);
        self.audio = Some(a);
    }

    /// Moves the player (a hard teleport) and turns it to `yaw_deg`.
    /// The shadows of the faces `ue_bsp::fill` added to the map's model (an Aerugo repair), made once the map's light
    /// actors can be read.
    pub(crate) fn shade_filled_faces(&mut self) {
        let range = self.view.filled_light_maps.clone();
        if range.is_empty() {
            return;
        }
        let lighting = dx_light::collect(&mut self.vm.reg, self.map_pkg, &self.view.model);
        let at = |k: usize| lighting.lights.get(k).copied().flatten().map(|l| (l.pos, l.radius()));
        ue_bsp::fill::shade_filled_faces(&mut self.view.model, range, &at);
    }

    pub fn teleport(&mut self, loc: [f32; 3], yaw_deg: f32) {
        let _ = self.vm.call_by_name(self.player, "SetLocation", vec![Value::Vector(loc)]);
        self.yaw = (yaw_deg / 360.0 * 65536.0) as i32 & 0xFFFF;
        self.apply_yaw();
    }

    /// Turns the view to `yaw_deg` without moving.
    pub fn set_yaw(&mut self, yaw_deg: f32) {
        self.yaw = (yaw_deg / 360.0 * 65536.0) as i32 & 0xFFFF;
        self.apply_yaw();
    }

    /// The step phases gathered since the last call (`DX_STEP_PROFILE` set; `quiet` keeps them from being printed), in
    /// seconds, largest first.
    pub fn take_step_profile() -> Vec<(&'static str, f64)> {
        STEP_PROFILE.with(|p| {
            let mut v: Vec<_> = p.borrow_mut().drain().collect();
            v.sort_by(|a, b| b.1.total_cmp(&a.1));
            v
        })
    }

    /// Sets the view pitch in degrees (up positive; the view keeps it within the player's +-15000 units).
    pub fn set_pitch(&mut self, deg: f32) {
        self.pitch = ((deg / 360.0 * 65536.0) as i32).clamp(-15000, 15000);
        self.apply_yaw();
    }

    pub fn player_location(&mut self) -> [f32; 3] {
        self.vm.location(self.player)
    }

    pub fn on_ground(&mut self) -> bool {
        self.vm.get_prop(self.player, "Physics", 0).ok().and_then(|v| v.as_i32()) == Some(1)
    }

    /// Advances the world by `dt` seconds with a simple direct input (tests, headless runs): movement axes go straight to
    /// the pawn and `PlayerTick`, look changes are added to the view, `PlayerInput` is not run.
    pub fn step(&mut self, input: &Input, dt: f32) {
        self.yaw = (self.yaw + input.yaw) & 0xFFFF;
        self.pitch = (self.pitch + input.pitch).clamp(-15000, 15000);
        self.apply_yaw();
        set(&mut self.vm, self.player, "bIsWalking", Value::Bool(!input.run));
        if input.jump {
            set(&mut self.vm, self.player, "bPressedJump", Value::Bool(true));
        }
        if let Err(e) = self.vm.player_tick(self.player, dt, input.forward * AXIS, input.strafe * AXIS) {
            self.issues.push(LoadIssue { actor: self.player, class: "player".into(), event: "PlayerTick".into(), error: e.to_string() });
        }
        if input.use_key && !self.prev_use {
            self.frob();
        }
        self.prev_use = input.use_key;
        self.tick_world(dt);
    }

    /// Advances the world by `dt` seconds with the events collected by `self.input` (key bindings, mouse, sticks): the
    /// engine's per-frame order: input variables, exec commands, `PlayerInput`, `PlayerTick`, then the actors.
    pub fn step_bound(&mut self, dt: f32) {
        self.sync_bindings();
        // `XGameEngineExt::Tick` (100266a0): the windows tick before `UGameEngine::Tick` (the level, then the frame)
        self.vm.ui_tick_player(self.player, dt);
        let f = self.input.end_frame(dt);
        let view_before = self.vm.get_prop(self.player, "ViewRotation", 0).ok();
        let mouse = f.axes.iter().any(|(n, v)| (n == "aMouseX" || n == "aMouseY") && *v != 0.0);
        match self.vm.player_frame(self.player, dt, &f.buttons, &f.axes, &f.execs) {
            Ok(problems) => {
                for p in problems {
                    self.issues.push(LoadIssue { actor: self.player, class: "input".into(), event: "Exec".into(), error: p });
                }
            }
            Err(e) => self.issues.push(LoadIssue { actor: self.player, class: "player".into(), event: "PlayerFrame".into(), error: e.to_string() }),
        }
        if mouse {
            self.mouse_turns_view = self.vm.get_prop(self.player, "ViewRotation", 0).ok() != view_before;
        }
        self.tick_world(dt);
    }

    /// The rest of a frame: the actors tick, the look angles are read back from the pawn, audio follows the camera.
    fn tick_world(&mut self, dt: f32) {
        // a game draws every frame: what the camera sees counts as rendered (`LastRenderTime`, zone render times)
        // even when nothing is drawn (headless runs), so stasis and the "not seen for a while" rules behave as in play
        let prof = step_profile() != 0;
        let mut t = std::time::Instant::now();
        let lap = |name: &'static str, t: &mut std::time::Instant| {
            if prof {
                let e = t.elapsed().as_secs_f64();
                STEP_PROFILE.with(|p| *p.borrow_mut().entry(name).or_insert(0.0) += e);
                *t = std::time::Instant::now();
            }
        };
        let mut issues = Vec::new();
        self.ensure_brush_tracker();
        lap("brush tracker", &mut t);
        self.vm.tick_report(dt, &mut issues);
        lap("level tick", &mut t);
        if self.issues.len() < 1000 {
            self.issues.extend(issues);
        }
        // then the frame is drawn (`UGameEngine::Tick`: the level ticks, then the viewports render): what the camera
        // sees counts as rendered (`LastRenderTime`, zone render times) even when nothing is drawn (headless runs), so
        // stasis and the "not seen for a while" rules behave as in play
        // `XRootWindow::PreRender` first sizes the root window to the canvas (`ResizeRoot`), then the world is drawn
        let (w, h) = self.vis_size;
        self.vm.ui_set_screen(self.player, w as f32, h as f32);
        // `UGameEngine::Draw` asks `PlayerCalcView` for the camera after the level tick, and the visibility pass and the
        // frame both use it: computed here, so the walk does not run one step behind the view
        self.calc_view = self.player_calc_view();
        if self.draw_this_step {
            let cam = self.camera();
            self.mark_rendered(&cam);
            lap("mark rendered", &mut t);
            self.engine_draw();
            lap("engine draw", &mut t);
            self.update_subview_visibility();
            lap("subview visibility", &mut t);
        }
        self.perform_engine_requests();
        lap("engine requests", &mut t);
        // volumes the options screens set (`SetInstantMusicVolume`...)
        if let Some(a) = &self.audio {
            let v = std::mem::take(&mut self.vm.ai.instant_volumes);
            let mut m = a.mixer.lock().unwrap();
            if let Some(x) = v[0] {
                m.music_volume = x as f32 / 255.0;
            }
            if let Some(x) = v[1] {
                m.sound_volume = x;
            }
            if let Some(x) = v[2] {
                m.speech_volume = x;
            }
        }
        let level_before = (self.map_pkg, self.player);
        self.perform_save_requests();
        if std::mem::take(&mut self.vm.clear_current_levels) {
            self.current_levels.clear();
        }
        if let Some(req) = self.vm.travel_request.take() {
            self.handle_travel(req);
        }
        if let Ok(Value::Rotator(r)) = self.vm.get_prop(self.player, "ViewRotation", 0) {
            self.yaw = r[1] & 0xFFFF;
            self.pitch = if r[0] & 0xFFFF > 32768 { (r[0] & 0xFFFF) - 65536 } else { r[0] & 0xFFFF };
        }
        if (self.map_pkg, self.player) != level_before {
            // a new level (travel, loaded game): the camera of the new player
            self.calc_view = self.player_calc_view();
        }
        self.frames += 1;
        lap("misc", &mut t);
        if self.audio.is_some() {
            let cam = self.camera();
            let mut a = self.audio.take().unwrap();
            a.update(&mut self.vm, &cam, self.player);
            self.audio = Some(a);
        }
        lap("audio", &mut t);
        if prof && self.frames.is_multiple_of(120) && step_profile() == 1 {
            STEP_PROFILE.with(|p| {
                let mut v: Vec<_> = p.borrow().iter().map(|(k, v)| (*k, *v)).collect();
                v.sort_by(|a, b| b.1.total_cmp(&a.1));
                eprintln!("step profile over 120 frames (ms/frame): {}", v.iter().map(|(k, v)| format!("{k} {:.2}", v * 1000.0 / 120.0)).collect::<Vec<_>>().join(", "));
                p.borrow_mut().clear();
            });
        }
    }

    /// Uses the door in front of the player: the nearest `DeusExMover` within reach and roughly in the view direction gets `Frob`.
    /// Returns whether one was found.
    pub fn frob(&mut self) -> bool {
        let Some(door_class) = self.vm.reg.class_by_name("DeusExMover") else { return false };
        let cam = self.camera();
        let ang = |u: i32| (u & 0xFFFF) as f32 * std::f32::consts::TAU / 65536.0;
        let (sp, cp) = ang(cam.pitch).sin_cos();
        let (sy, cy) = ang(cam.yaw).sin_cos();
        let fwd = [cp * cy, cp * sy, sp];
        let mut best: Option<(f32, u32)> = None;
        for a in self.vm.live_actors() {
            let Some(c) = self.vm.class_of(a) else { continue };
            if !self.vm.is_a(c, door_class) {
                continue;
            }
            // the brush's centre: its location plus the middle of the model's bounds is not known here, so use the actor's origin
            let l = self.vm.location(a);
            let d = [l[0] - cam.pos[0], l[1] - cam.pos[1], l[2] - cam.pos[2]];
            let dist = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt().max(1e-3);
            let facing = (d[0] * fwd[0] + d[1] * fwd[1] + d[2] * fwd[2]) / dist;
            if dist < 220.0 && facing > 0.3 && best.map(|(bd, _)| dist < bd).unwrap_or(true) {
                best = Some((dist, a));
            }
        }
        let Some((_, door)) = best else { return false };
        let _ = self.vm.call_by_name(door, "Frob", vec![Value::Obj(self.player), Value::Obj(0)]);
        true
    }
}

/// `DDeusExGameEngine::GetNextMissionNumber` (DeusEx.dll 10011ef0): the number a map's name starts with
/// (`01_NYC_UNATCOIsland`: 1), none when it does not start with a digit.
pub fn mission_of_map(map: &str) -> Option<i32> {
    let digits: String = map.chars().take_while(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() {
        return None;
    }
    digits.parse().ok()
}

/// The port's version line for the main menu: `Aerugo <tag or commit>` as `build.rs` found it (`Aerugo v0.4.2` for a
/// release build, `Aerugo 56fba9` otherwise, `+` for uncommitted changes); the crate version without git.
pub fn port_version() -> String {
    match env!("AERUGO_BUILD") {
        "" => format!("Aerugo {}", menu_version(env!("CARGO_PKG_VERSION"))),
        build => format!("Aerugo {}", menu_version(build)),
    }
}

/// A version as the main menu shows it, short enough for the room left of the original's version text: a release
/// tag or version without the `v` and a zero patch, its pre-release part in capitals (`v1.0.0-rc.1` -> `1.0 RC1`,
/// `v0.5.1` -> `0.5.1`); anything else (a commit) as it is.
pub fn menu_version(v: &str) -> String {
    let s = v.strip_prefix('v').unwrap_or(v);
    let (num, pre) = s.split_once('-').map_or((s, None), |(a, b)| (a, Some(b)));
    let parts: Vec<&str> = num.split('.').collect();
    if parts.len() != 3 || !parts.iter().all(|p| !p.is_empty() && p.bytes().all(|c| c.is_ascii_digit())) {
        return v.to_string();
    }
    let mut out = if parts[2] == "0" { format!("{}.{}", parts[0], parts[1]) } else { num.to_string() };
    if let Some(pre) = pre {
        out += " ";
        out += &pre.replace('.', "").to_ascii_uppercase();
    }
    out
}

/// The per-user configuration directory of this port (see `ue_config::user_config_dir`).
/// A cargo test harness (`target/<profile>/deps/<name>-<hash>`) gets a directory of its own under the system's
/// temporary directory instead, so tests neither read the player's settings nor write over them.
pub fn config_dir() -> Option<std::path::PathBuf> {
    let in_test_harness = std::env::current_exe().ok().is_some_and(|e| e.parent().and_then(|p| p.file_name()).is_some_and(|n| n == "deps"));
    if in_test_harness {
        return Some(std::env::temp_dir().join(format!("deus-ex-aerugo-test-config-{}", std::process::id())));
    }
    ue_config::user_config_dir()
}

/// The player's bindings: `Input.ini` in the configuration directory when it exists (same format as the game's
/// `[Engine.Input]` section), else the port's modern defaults.
pub fn load_bindings() -> dx_input::Bindings {
    config_dir()
        .and_then(|d| std::fs::read_to_string(d.join("Input.ini")).ok())
        .map(|t| dx_input::Bindings::from_ini(&t))
        .unwrap_or_else(dx_input::Bindings::defaults)
}

/// The Khronos validation layer is a development aid that costs a large part of every frame: on only when
/// `DX_VALIDATION=1` is set.
pub fn vk_validation() -> bool {
    std::env::var_os("DX_VALIDATION").is_some_and(|v| v != "0")
}

/// Step profiling: 0 off, 1 gathered and printed every 120 frames, 2 gathered quietly (`take_step_profile` reads
/// it). Starts from `DX_STEP_PROFILE` (`quiet` for 2, anything else for 1) on first use.
static STEP_PROFILE_MODE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(u8::MAX);

/// The step profiling mode (see `STEP_PROFILE_MODE`).
pub(crate) fn step_profile() -> u8 {
    use std::sync::atomic::Ordering;
    let m = STEP_PROFILE_MODE.load(Ordering::Relaxed);
    if m != u8::MAX {
        return m;
    }
    let m = match std::env::var_os("DX_STEP_PROFILE") {
        None => 0,
        Some(v) if v == "quiet" => 2,
        Some(_) => 1,
    };
    STEP_PROFILE_MODE.store(m, Ordering::Relaxed);
    m
}

/// Gathers the step phases without printing them (the bench reads them with `take_step_profile`).
pub fn set_step_profile_quiet() {
    STEP_PROFILE_MODE.store(2, std::sync::atomic::Ordering::Relaxed);
}

thread_local! {
    /// With step profiling on: seconds per phase of `tick_world`.
    pub(crate) static STEP_PROFILE: std::cell::RefCell<std::collections::HashMap<&'static str, f64>> = std::cell::RefCell::new(std::collections::HashMap::new());
}

/// Effect sound channels mixed (the port's fixed number; see `attach_audio`).
pub const EFFECTS_CHANNELS: usize = 128;

/// The port's own settings (`Aerugo.AerugoSettings`; see `Session::aerugo_settings`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AerugoSettings {
    /// 0 off (immediate), 1 on (FIFO), 2 adaptive (relaxed FIFO), 3 fast (mailbox).
    pub vsync: i32,
    /// Frames per second; 0 none, -1 the display's refresh rate minus 3.
    pub frame_limit: i32,
    /// Sound output rate in Hz; 0 the system's.
    pub output_rate: i32,
    /// The mouse's counts per inch.
    pub mouse_dpi: i32,
    /// The picture options of the Advanced Graphics screen.
    pub quality: dx_vk::Quality,
    /// The newest decals kept out of sight (0: as the original).
    pub max_decals: i32,
    /// The loudness control on the sound effects (`dx_audio::Mixer::loudness`): 1 on, 0 the original's mix.
    pub loudness: i32,
    /// The widescreen rule (`ue_bsp::scene::set_wide_view`): 0 the field of view spans the screen width (the
    /// original), 1 it is meant for 4:3 and wider screens see more at the sides ("Hor+").
    pub wide_view: i32,
}


#[cfg(test)]
mod menu_version_tests {
    #[test]
    fn release_tags_are_shortened_for_the_menu() {
        assert_eq!(super::menu_version("v1.0.0-rc.1"), "1.0 RC1");
        assert_eq!(super::menu_version("1.0.0-rc.1"), "1.0 RC1");
        assert_eq!(super::menu_version("v1.0.0"), "1.0");
        assert_eq!(super::menu_version("v0.5.1"), "0.5.1");
        assert_eq!(super::menu_version("026e44e+"), "026e44e+");
    }
}
