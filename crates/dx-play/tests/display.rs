//! Resolutions and aspect ratios: the game's Display menu lists and switches resolutions through the console commands
//! the port answers (`display.rs`), and the game draws at 4:3 to 32:9. Set `DEUSEX_DIR` to the game folder.
mod common;

use dx_play::display::resolution_list;
use dx_play::Session;
use std::path::PathBuf;
use ue_vm::Value;

const DT: f32 = 1.0 / 60.0;

fn obj(s: &mut Session, o: u32, name: &str) -> u32 {
    match s.vm.get_prop(o, name, 0) {
        Ok(Value::Obj(r)) => r,
        _ => 0,
    }
}

fn class_name(s: &Session, o: u32) -> String {
    s.vm.class_of(o).map(|c| s.vm.reg.class(c).path.rsplit('.').next().unwrap_or("").to_string()).unwrap_or_default()
}

fn find_window(s: &mut Session, w: u32, class: &str) -> u32 {
    let mut c = obj(s, w, "firstChild");
    while c != 0 {
        if class_name(s, c) == class {
            return c;
        }
        let f = find_window(s, c, class);
        if f != 0 {
            return f;
        }
        c = obj(s, c, "nextSibling");
    }
    0
}

/// The Display menu's resolution choice lists what `GetRes` answers (for a 5120x1440 display) and selects the current
/// resolution; saving the menu asks for the new one with `SetRes`.
#[test]
fn the_display_menu_lists_and_sets_resolutions() {
    let Some(mut s) = common::new_game(DT) else { return };
    let modes = resolution_list((5120, 1440), &[(5120, 1440), (2560, 1440)]);
    {
        let mut d = s.display.borrow_mut();
        d.native = (5120, 1440);
        d.modes = modes.clone();
        d.fullscreen = true;
        d.resolution = (3840, 1080);
    }
    assert!(s.open_menu_screen("MenuScreenDisplay"));
    s.step_bound(DT);
    let root = s.vm.ui_root(s.player);
    let choice = find_window(&mut s, root, "MenuChoice_Resolution");
    assert_ne!(choice, 0, "the resolution choice");
    let listed: Vec<String> = (0..40).filter_map(|i| match s.vm.get_prop(choice, "enumText", i) {
        Ok(Value::Str(t)) if !t.is_empty() => Some(t),
        _ => None,
    }).collect();
    let want: Vec<String> = modes.iter().map(|(w, h)| format!("{w}x{h}")).collect();
    assert_eq!(listed, want);
    assert_eq!(s.vm.get_prop(choice, "CurrentRes", 0).ok(), Some(Value::Str("3840x1080".into())));
    // pick 2560x1440 and save: the menu sends SetRes
    let idx = want.iter().position(|r| r == "2560x1440").unwrap() as i32;
    s.vm.call_by_name(choice, "SetValue", vec![Value::Int(idx)]).expect("SetValue");
    s.vm.call_by_name(choice, "SaveSetting", vec![]).expect("SaveSetting");
    assert_eq!(s.display.borrow().pending, Some(((2560, 1440), None)));
}

/// The HUD and the Display menu at 4:3, 16:9, 21:9 and 32:9 (`../out/screenshots/s13_res_*.png`), for a human to look
/// at; needs a Vulkan device.
#[test]
#[ignore]
fn shots_at_every_aspect_ratio() {
    let Some(mut s) = common::new_game(DT) else { return };
    s.display.borrow_mut().modes = resolution_list((3840, 2160), &[]);
    let mut r = None;
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../out/screenshots");
    std::fs::create_dir_all(&dir).unwrap();
    for (w, h) in [(1024, 768), (1920, 1080), (2560, 1080), (3840, 1080)] {
        s.display.borrow_mut().resolution = (w, h);
        let img = s.render_vk(&mut r, w, h).expect("render");
        std::fs::write(dir.join(format!("s13_res_{w}x{h}.png")), dx_soft::png(img.width, img.height, &img.rgba)).unwrap();
    }
    assert!(s.open_menu_screen("MenuScreenDisplay"));
    s.step_bound(DT);
    let img = s.render_vk(&mut r, 3840, 1080).expect("render");
    std::fs::write(dir.join("s13_res_menu_3840x1080.png"), dx_soft::png(img.width, img.height, &img.rgba)).unwrap();
    r.take().unwrap().destroy();
}

/// The port's menus (`Aerugo`, `Vm::apply_port_menus`): the Display screen lists brightness, full screen, resolution,
/// vertical sync, frame rate limit, mouse DPI, field of view and the Advanced Graphics button (its screen: the picture
/// options), the Sound screen no sample format, channel or 3D hardware choice,
/// the Controls screen the half-step sensitivity slider. What the choices save is what the host reads
/// (`Session::aerugo_settings`, `follow_settings`): vertical sync, frame limit, mouse DPI (the mouse scale), output rate,
/// the sensitivity, and the brightness the Brightness screen saves.
#[test]
fn the_port_menus_set_what_the_host_reads() {
    let Some(mut s) = common::new_game(DT) else { return };
    let choices = |s: &mut Session, screen: &str| -> Vec<(String, u32)> {
        assert!(s.open_menu_screen(screen), "{screen}");
        s.step_bound(DT);
        let root = s.vm.ui_root(s.player);
        let screen_win = find_window(s, root, screen);
        assert_ne!(screen_win, 0, "{screen} window");
        let mut out = Vec::new();
        let mut stack = vec![obj(s, screen_win, "firstChild")];
        while let Some(mut c) = stack.pop() {
            while c != 0 {
                let n = class_name(s, c);
                if n.starts_with("MenuChoice_") {
                    out.push((n, c));
                }
                stack.push(obj(s, c, "firstChild"));
                c = obj(s, c, "nextSibling");
            }
        }
        out.sort_by_key(|(_, c)| s.vm.ui_window_origin(*c).1 as i32);
        out
    };
    let names = |v: &[(String, u32)]| v.iter().map(|(n, _)| n.trim_start_matches("MenuChoice_").to_string()).collect::<Vec<_>>();
    let display = choices(&mut s, "MenuScreenDisplay");
    assert_eq!(names(&display), ["Brightness", "FullScreen", "Resolution", "AerugoVSync", "AerugoFrameLimit", "AerugoMouseDPI", "AerugoFOV", "AerugoGraphics"]);
    let set = |s: &mut Session, c: u32, v: i32| {
        s.vm.call_by_name(c, "SetValue", vec![Value::Int(v)]).unwrap();
        s.vm.call_by_name(c, "SaveSetting", vec![]).unwrap();
    };
    set(&mut s, display[3].1, 3);
    set(&mut s, display[4].1, 1);
    set(&mut s, display[5].1, 4);
    let st = s.aerugo_settings();
    assert_eq!((st.vsync, st.frame_limit, st.mouse_dpi), (3, -1, 1600));
    s.follow_settings();
    assert_eq!(s.mouse_scale, 0.25, "1600 DPI moves a quarter of a 400 DPI count");
    // the field of view: the game's own DefaultFOV, and the class default a scope restores
    set(&mut s, display[6].1, 3);
    assert_eq!(s.vm.get_prop(s.player, "DefaultFOV", 0).ok(), Some(Value::Float(90.0)));
    assert_eq!(s.vm.default_value_of("JCDentonMale", "DefaultFOV", 0), Some(Value::Float(90.0)));
    s.exec("ShowMainMenu");
    let sound = choices(&mut s, "MenuScreenSound");
    assert_eq!(names(&sound), ["MusicVolume", "SoundVolume", "SpeechVolume", "AerugoLoudness", "AerugoOutputRate", "ReverseStereo", "SurroundSound"]);
    set(&mut s, sound[4].1, 2);
    assert_eq!(s.aerugo_settings().output_rate, 48000);
    // the loudness control: on by default, the original's mix one choice away
    assert_eq!(s.aerugo_settings().loudness, 1);
    set(&mut s, sound[3].1, 0);
    assert_eq!(s.aerugo_settings().loudness, 0);
    set(&mut s, sound[3].1, 1);
    assert_eq!(s.aerugo_settings().loudness, 1);
    s.exec("ShowMainMenu");
    let controls = choices(&mut s, "MenuScreenControls");
    let (_, speed) = controls.iter().find(|(n, _)| n == "MenuChoice_AerugoMouseSpeed").expect("the sensitivity slider").clone();
    s.vm.call_by_name(speed, "SetValue", vec![Value::Float(9.0)]).unwrap();
    s.vm.call_by_name(speed, "ScalePositionChanged", vec![Value::Obj(0), Value::Int(8), Value::Float(9.0), Value::Bool(true)]).unwrap();
    assert_eq!(s.vm.get_prop(s.player, "MouseSensitivity", 0).ok(), Some(Value::Float(4.5)));
    // the brightness the Brightness screen saves (`set ini:Engine.Engine.ViewportManager Brightness`)
    s.exec("set ini:Engine.Engine.ViewportManager Brightness 0.8");
    s.follow_settings();
    assert!((s.brightness - 0.8).abs() < 1e-4, "brightness {}", s.brightness);
    // the Advanced Graphics screen, through its button: the picture options the renderer gets (the root's window
    // stack holds six screens: emptied first, as the menus' back buttons would)
    let root = s.vm.ui_root(s.player);
    s.vm.call_by_name(root, "ClearWindowStack", vec![]).unwrap();
    s.exec("ShowMainMenu");
    let display = choices(&mut s, "MenuScreenDisplay");
    s.vm.call_by_name(display[7].1, "ButtonActivated", vec![Value::Obj(0)]).unwrap();
    s.step_bound(DT);
    let root = s.vm.ui_root(s.player);
    assert_ne!(find_window(&mut s, root, "MenuScreenAerugoGraphics"), 0, "the button opens the screen");
    s.vm.call_by_name(root, "ClearWindowStack", vec![]).unwrap();
    s.exec("ShowMainMenu");
    let gfx = choices(&mut s, "MenuScreenAerugoGraphics");
    assert_eq!(names(&gfx), ["AerugoTextureFilter", "AerugoAntiAliasing", "AerugoColorDepth", "AerugoLightmaps", "AerugoMeshLighting", "AerugoRTShadows", "AerugoRTAO", "AerugoMaxDecals", "AerugoWideView", "AerugoBloom"]);
    s.settings_quality = true;
    let enhanced = dx_vk::Quality { filter: 5, msaa: 4, deep_color: true, smooth_lightmaps: true, pixel_lighting: true, rt_shadows: true, rt_ao: true, bloom: false, fine_lighting: true };
    assert_eq!(s.quality(), enhanced, "the defaults");
    // Color Precision: Modern (the default) is the 10-bit scene with fine lighting, Original neither; a settings file
    // of 1.0.1 with "16-bit HQ" (2) is Modern
    set(&mut s, gfx[2].1, 0);
    assert_eq!((s.quality().deep_color, s.quality().fine_lighting), (false, false));
    s.vm.set_class_default("AerugoSettings", "DeepColor", 0, Value::Int(2)).unwrap();
    assert_eq!((s.quality().deep_color, s.quality().fine_lighting), (true, true));
    set(&mut s, gfx[2].1, 1);
    assert_eq!((s.quality().deep_color, s.quality().fine_lighting), (true, true));
    for (i, v) in [(0, 1), (1, 3), (2, 0), (3, 0), (4, 0), (5, 0), (6, 0)] {
        set(&mut s, gfx[i].1, v);
    }
    assert_eq!(s.quality(), dx_vk::Quality { filter: 1, msaa: 8, deep_color: false, smooth_lightmaps: false, pixel_lighting: false, rt_shadows: false, rt_ao: false, bloom: false, fine_lighting: false });
    // kept decals: 1000 by default, "Original" (0) and 5000 from the menu
    s.follow_settings();
    assert_eq!(s.max_decals, 1000, "the default");
    for (v, n) in [(0, 0), (5, 5000)] {
        set(&mut s, gfx[7].1, v);
        s.follow_settings();
        assert_eq!(s.max_decals, n);
    }
    // the widescreen rule: the original's by default (the angle spans the screen width), "Wider" from the menu
    s.follow_settings();
    assert!(!ue_bsp::scene::wide_view(), "the default");
    set(&mut s, gfx[8].1, 1);
    s.follow_settings();
    assert!(ue_bsp::scene::wide_view());
    set(&mut s, gfx[8].1, 0);
    s.follow_settings();
    assert!(!ue_bsp::scene::wide_view());
    // bloom: off by default (the original's picture), "Subtle" from the menu
    assert!(!s.quality().bloom);
    set(&mut s, gfx[9].1, 1);
    assert!(s.quality().bloom);
}

/// The game's main menu shows the port's version line (`Aerugo <tag or commit>`) beside the original's version text,
/// at the bottom left of the same row; without it (tests, probes) the menu is the original's.
#[test]
fn the_main_menu_shows_the_port_version_beside_the_original() {
    let Some(g) = std::env::var_os("DEUSEX_DIR").map(PathBuf::from) else { return };
    let texts = |s: &mut Session| -> Vec<(String, f32, f32)> {
        let root = s.vm.ui_root(s.player);
        let menu = find_window(s, root, "MenuMain");
        assert_ne!(menu, 0, "the main menu is open");
        let mut out = Vec::new();
        let mut c = obj(s, menu, "firstChild");
        while c != 0 {
            if class_name(s, c) == "TextWindow" {
                let t = match s.vm.call_by_name(c, "GetText", vec![]) { Ok(Value::Str(t)) => t, _ => String::new() };
                let f = |n: &str| s.vm.get_prop(c, n, 0).ok().and_then(|v| v.as_f32()).unwrap_or(-1.0);
                out.push((t, f("x"), f("width")));
            }
            c = obj(s, c, "nextSibling");
        }
        out
    };
    let mut s = Session::open(&g, "DX").unwrap();
    s.exec("ShowMainMenu");
    s.step_bound(DT);
    let plain = texts(&mut s);
    assert_eq!(plain.len(), 1, "only the original's version text: {plain:?}");
    let mut s = Session::open(&g, "DX").unwrap();
    s.vm.port_version = Some(dx_play::port_version());
    s.exec("ShowMainMenu");
    s.step_bound(DT);
    let both = texts(&mut s);
    let original = both.iter().find(|t| t.0.contains("v1.112fm")).expect("the original's version text").clone();
    let port = both.iter().find(|t| t.0.starts_with("Aerugo ")).expect("the port's version line").clone();
    eprintln!("{both:?}");
    assert_eq!(original, plain[0], "the original's text and place unchanged");
    assert!(port.1 + port.2 <= original.1, "the port's line overlaps the original's: {port:?} {original:?}");
}

/// The main menu's Multiplayer button is greyed out (Aerugo plays the single player game only); every other button
/// is as the original's (on the logo map the original itself greys Save Game and Back to Game, buttons 1 and 7).
#[test]
fn the_main_menu_greys_out_multiplayer() {
    let Some(g) = std::env::var_os("DEUSEX_DIR").map(PathBuf::from) else { return };
    let mut s = Session::open(&g, "DX").unwrap();
    s.exec("ShowMainMenu");
    s.step_bound(DT);
    let root = s.vm.ui_root(s.player);
    let menu = find_window(&mut s, root, "MenuMain");
    assert_ne!(menu, 0, "the main menu is open");
    let mut found = Vec::new();
    for i in 0..10 {
        let b = match s.vm.get_prop(menu, "winButtons", i) { Ok(Value::Obj(r)) => r, _ => 0 };
        if b == 0 {
            continue;
        }
        let label = match s.vm.get_prop(menu, "ButtonNames", i) { Ok(Value::Str(t)) => t, _ => String::new() };
        let sensitive = matches!(s.vm.call_by_name(b, "IsSensitive", vec![Value::Bool(false)]), Ok(Value::Bool(true)));
        found.push((i, label, sensitive));
    }
    eprintln!("{found:?}");
    let mp: Vec<_> = found.iter().filter(|b| b.1.to_ascii_lowercase().contains("multiplayer")).map(|b| b.0).collect();
    assert_eq!(mp.len(), 1, "one Multiplayer button: {found:?}");
    for (i, label, sensitive) in &found {
        assert_eq!(*sensitive, !(*i == 1 || *i == 7 || *i == mp[0]), "{i} {label}");
    }
}

/// The credits (`DeusExPlayer.ShowCredits`, from the main menu and the endings) are Aerugo's version of the game's
/// window: the original's text, then a section for Deus Ex Aerugo, then the team photo that ends them.
#[test]
fn the_credits_end_with_a_section_for_aerugo() {
    let Some(mut s) = common::new_game(DT) else { return };
    let p = s.player;
    s.vm.call_by_name(p, "ShowCredits", vec![Value::Bool(false)]).unwrap();
    s.step_bound(DT);
    let root = s.vm.ui_root(p);
    let credits = find_window(&mut s, root, "AerugoCreditsWindow");
    assert_ne!(credits, 0, "the credits window is Aerugo's");
    // the scrolled lines in order (text windows of the scroll area)
    fn texts(s: &mut Session, w: u32, out: &mut Vec<String>) {
        let mut c = obj(s, w, "firstChild");
        while c != 0 {
            if class_name(s, c) == "TextWindow" {
                if let Ok(Value::Str(t)) = s.vm.call_by_name(c, "GetText", vec![]) {
                    out.push(t);
                }
            }
            texts(s, c, out);
            c = obj(s, c, "nextSibling");
        }
    }
    let mut lines = Vec::new();
    texts(&mut s, credits, &mut lines);
    let at = |t: &str| lines.iter().position(|l| l == t).unwrap_or_else(|| panic!("{t:?} not in the credits ({} lines)", lines.len()));
    let (ours, dev, test) = (at("Deus Ex Aerugo"), at("Ricardo Rugaliz Fernandes"), at("Leandro Orochi Fernandes"));
    assert!(ours > 50, "after the original's credits (line {ours} of {})", lines.len());
    assert_eq!((lines[dev - 1].as_str(), lines[test - 1].as_str()), ("Developed by", "Playtested by"));
    assert!(ours < dev && dev < test);
}

/// For a human to look at: the credits scrolled to Aerugo's section (`out/screenshots/credits_aerugo.png`).
#[test]
#[ignore]
fn shot_of_the_aerugo_credits() {
    let Some(mut s) = common::new_game(DT) else { return };
    let p = s.player;
    s.vm.call_by_name(p, "ShowCredits", vec![Value::Bool(false)]).unwrap();
    s.step_bound(DT);
    let root = s.vm.ui_root(p);
    let credits = find_window(&mut s, root, "AerugoCreditsWindow");
    fn find_text(s: &mut Session, w: u32, text: &str) -> u32 {
        let mut c = obj(s, w, "firstChild");
        while c != 0 {
            if class_name(s, c) == "TextWindow" && matches!(s.vm.call_by_name(c, "GetText", vec![]), Ok(Value::Str(t)) if t == text) {
                return c;
            }
            let f = find_text(s, c, text);
            if f != 0 {
                return f;
            }
            c = obj(s, c, "nextSibling");
        }
        0
    }
    let target = find_text(&mut s, credits, "Developed by");
    let abs_y = |s: &mut Session, mut w: u32| -> f32 {
        let mut y = 0.0;
        while w != 0 {
            y += s.vm.get_prop(w, "y", 0).ok().and_then(|v| v.as_f32()).unwrap_or(0.0);
            w = obj(s, w, "winParent");
        }
        y
    };
    let mut r = None;
    s.render_vk(&mut r, 800, 600).unwrap();
    for _ in 0..60 * 600 {
        s.step_bound(DT);
        if abs_y(&mut s, target) < 300.0 {
            break;
        }
    }
    let img = s.render_vk(&mut r, 800, 600).unwrap();
    let out = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../out/screenshots");
    std::fs::create_dir_all(&out).unwrap();
    std::fs::write(out.join("credits_aerugo.png"), dx_soft::png(img.width, img.height, &img.rgba)).unwrap();
    r.take().unwrap().destroy();
}


/// The HUD size of Game Options (issue #4, `AerugoSettings.HUDScale`): moving the slider shows the HUD over the
/// paused game at that size at once; Cancel puts the old size back; leaving the screen hides the HUD again. At 50% the HUD
/// is laid out in twice the root's area and drawn at half size, so it still reaches the screen's edges, and what it
/// projects (the frob display's brackets) lands in its own units.
#[test]
fn the_hud_size_slider_scales_the_hud_live() {
    let Some(mut s) = common::new_game(DT) else { return };
    let (sw, sh) = (1920, 1080);
    s.ui_quads(sw, sh);
    let root = s.vm.ui_root(s.player);
    let hud = obj(&mut s, root, "hud");
    let belt = obj(&mut s, hud, "belt");
    let frob = obj(&mut s, hud, "frobDisplay");
    let [_, _, rw, rh] = s.vm.ui_geometry(root);
    assert_eq!((rw, rh), (960.0, 540.0), "1920x1080: the root multiplier is 2");
    assert_eq!(s.vm.ui_geometry(hud), [0.0, 0.0, 960.0, 540.0], "100%: the original's HUD");
    // a point in front of the player, as the frob display projects it
    let eye = s.vm.location(s.player);
    let yaw = s.vm.rotation(s.player)[1];
    let fwd = ue_vm::rotate_vector([1.0, 0.0, 0.0], [0, yaw, 0], false);
    let spot = [eye[0] + fwd[0] * 300.0 + fwd[1] * 60.0, eye[1] + fwd[1] * 300.0 - fwd[0] * 60.0, eye[2]];
    let before = s.vm.ui_convert_vector(frob, spot);
    // Esc: the main menu pauses the game, then Settings > Game Options
    s.exec("ShowMainMenu");
    s.step_bound(DT);
    assert!(s.open_menu_screen("MenuScreenOptions"));
    s.step_bound(DT);
    s.ui_quads(sw, sh);
    assert!(!s.vm.ui_window_visible(hud), "the menu hides the HUD");
    let screen = find_window(&mut s, root, "MenuScreenOptions");
    let slider = find_window(&mut s, screen, "MenuChoice_AerugoHUDScale");
    assert_ne!(slider, 0, "the HUD size row");
    // the last row, and the slider inside the screen
    let client = find_window(&mut s, screen, "MenuUIClientWindow");
    let rows = s.vm.ui_geometry(slider);
    let bar_win = find_window(&mut s, slider, "MenuUISliderButtonWindow");
    let bar = s.vm.ui_geometry(bar_win);
    let inner = s.vm.ui_geometry(client);
    assert!(rows[0] + bar[0] + bar[2] <= inner[2] && rows[1] + rows[3] <= inner[3], "{rows:?} {bar:?} in {inner:?}");
    // the help line below it, inside the panel
    let help = find_window(&mut s, screen, "MenuUIHelpWindow");
    let h = s.vm.ui_geometry(help);
    assert!(h[1] >= inner[1] + rows[1] + rows[3] && h[1] + h[3] <= inner[1] + inner[3], "help {h:?}, row {rows:?}, client {inner:?}");
    s.vm.call_by_name(slider, "SetValue", vec![Value::Float(50.0)]).unwrap();
    s.vm.call_by_name(slider, "ScalePositionChanged", vec![Value::Obj(0), Value::Int(0), Value::Float(50.0), Value::Bool(false)]).unwrap();
    let quads = s.ui_quads(sw, sh);
    assert!(s.vm.ui_window_visible(hud), "the HUD shows over the paused game");
    assert_eq!(s.vm.default_value_of("AerugoSettings", "HUDScale", 0), Some(Value::Int(50)));
    assert_eq!(s.vm.ui_geometry(hud), [0.0, 0.0, 1920.0, 1080.0], "laid out in twice the root's area");
    let b = s.vm.ui_geometry(belt);
    assert_eq!((b[0] + b[2], b[1] + b[3]), (1920.0, 1080.0), "the belt still in the bottom right corner");
    assert!(quads.iter().all(|q| q.rect[0] >= -0.5 && q.rect[1] >= -0.5 && q.rect[0] + q.rect[2] <= sw as f32 + 0.5 && q.rect[1] + q.rect[3] <= sh as f32 + 0.5), "everything on screen");
    let half = s.vm.ui_convert_vector(frob, spot);
    assert_eq!(half.0, before.0);
    assert!((half.1 - 2.0 * before.1).abs() <= 2.0 && (half.2 - 2.0 * before.2).abs() <= 2.0, "{before:?} -> {half:?}");
    // Cancel: the size the screen opened with
    s.vm.call_by_name(slider, "CancelSetting", vec![]).unwrap();
    s.ui_quads(sw, sh);
    assert_eq!(s.vm.default_value_of("AerugoSettings", "HUDScale", 0), Some(Value::Int(100)));
    assert_eq!(s.vm.ui_geometry(hud), [0.0, 0.0, 960.0, 540.0]);
    // 75% kept: saved, and the HUD hidden again when the screen goes back to the previous one
    s.vm.call_by_name(slider, "SetValue", vec![Value::Float(75.0)]).unwrap();
    s.vm.call_by_name(slider, "ScalePositionChanged", vec![Value::Obj(0), Value::Int(5), Value::Float(75.0), Value::Bool(true)]).unwrap();
    s.vm.call_by_name(slider, "SaveSetting", vec![]).unwrap();
    s.vm.call_by_name(root, "PopWindow", vec![]).unwrap();
    s.ui_quads(sw, sh);
    assert!(!s.vm.ui_window_visible(hud), "hidden again over the menus");
    s.vm.call_by_name(root, "ClearWindowStack", vec![]).unwrap();
    s.step_bound(DT);
    s.ui_quads(sw, sh);
    assert!(s.vm.ui_window_visible(hud), "back in the game");
    assert_eq!(s.vm.ui_geometry(hud), [0.0, 0.0, 1280.0, 720.0], "75%");
    // saved (the session's config; the file is shared with the other tests of this binary, running at the same time)
    assert_eq!(s.vm.reg.config_value("Aerugo", "Aerugo.AerugoSettings", "HUDScale").as_deref(), Some("75"));
}

/// Pictures of the HUD at 100%, 75% and 50% at 1920x1080, and of Game Options with the HUD shown at 75%; needs
/// a Vulkan device.
#[test]
#[ignore]
fn shots_of_the_hud_sizes() {
    let Some(mut s) = common::new_game(DT) else { return };
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../out/screenshots");
    std::fs::create_dir_all(&dir).unwrap();
    let mut r = None;
    for pct in [100, 75, 50] {
        s.vm.set_class_default("AerugoSettings", "HUDScale", 0, Value::Int(pct)).unwrap();
        s.step_bound(DT);
        let img = s.render_vk(&mut r, 1920, 1080).unwrap();
        std::fs::write(dir.join(format!("hud_scale_{pct}.png")), dx_soft::png(img.width, img.height, &img.rgba)).unwrap();
    }
    s.vm.set_class_default("AerugoSettings", "HUDScale", 0, Value::Int(100)).unwrap();
    s.exec("ShowMainMenu");
    s.step_bound(DT);
    assert!(s.open_menu_screen("MenuScreenOptions"));
    s.step_bound(DT);
    let root = s.vm.ui_root(s.player);
    let screen = find_window(&mut s, root, "MenuScreenOptions");
    let slider = find_window(&mut s, screen, "MenuChoice_AerugoHUDScale");
    s.vm.call_by_name(slider, "SetValue", vec![Value::Float(75.0)]).unwrap();
    s.vm.call_by_name(slider, "ScalePositionChanged", vec![Value::Obj(0), Value::Int(5), Value::Float(75.0), Value::Bool(false)]).unwrap();
    s.step_bound(DT);
    let img = s.render_vk(&mut r, 1920, 1080).unwrap();
    std::fs::write(dir.join("hud_scale_menu_75.png"), dx_soft::png(img.width, img.height, &img.rgba)).unwrap();
    r.take().unwrap().destroy();
}



/// `PauseOnFocusLoss`: off (the original), losing the focus changes nothing; on, the game pauses as a menu pauses it and
/// goes on when the focus comes back; a pause of the game's own (a menu) is left alone.
#[test]
fn losing_the_focus_pauses_only_with_the_option() {
    let Some(mut s) = common::new_game(DT) else { return };
    let set = |s: &mut Session, v: &str| {
        let _ = s.vm.reg.config_value("Aerugo", "Aerugo.AerugoSettings", "PauseOnFocusLoss");
        s.vm.reg.config.as_mut().unwrap().set("Aerugo", "Aerugo.AerugoSettings", "PauseOnFocusLoss", v);
    };
    s.focus_changed(false);
    assert!(!s.vm.is_paused(), "off by default: the game runs on, as the original's");
    s.focus_changed(true);

    set(&mut s, "1");
    s.focus_changed(false);
    assert!(s.vm.is_paused(), "paused as a menu pauses (Level.Pauser)");
    for _ in 0..30 {
        s.step_bound(DT);
    }
    assert!(s.vm.is_paused(), "it stays paused while the window is away");
    s.focus_changed(true);
    assert!(!s.vm.is_paused());

    // paused by the game itself: the focus coming back does not unpause it
    s.vm.call_by_name(s.player, "SetPause", vec![Value::Bool(true)]).unwrap();
    s.focus_changed(false);
    s.focus_changed(true);
    assert!(s.vm.is_paused(), "the game's own pause stays");
}
