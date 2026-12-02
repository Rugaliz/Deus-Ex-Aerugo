//! A game controller in the game's screens (`dx_play::pad`) and its sticks in play. Set `DEUSEX_DIR` to the game folder.

use dx_input::key_code;
use dx_play::pad::PadUi;
use dx_play::Session;
use std::path::PathBuf;
use ue_vm::Value;

const DT: f32 = 1.0 / 60.0;

fn open(map: &str) -> Option<Session> {
    let g = PathBuf::from(std::env::var_os("DEUSEX_DIR")?);
    let mut s = Session::open(&g, map).unwrap();
    run(&mut s, 30);
    Some(s)
}

/// Frames of the game as the window runs them: a step and the window system's paint (it lays the windows out).
fn run(s: &mut Session, frames: usize) {
    for _ in 0..frames {
        s.step_bound(DT);
        let _ = s.ui_quads(800, 600);
    }
}

fn tap(s: &mut Session, p: &mut PadUi, name: &'static str) {
    p.button(s, name, true);
    run(s, 2);
    p.button(s, name, false);
    run(s, 10);
}

fn obj(s: &Session, w: u32, prop: &str) -> u32 {
    match s.vm.get_prop(w, prop, 0) {
        Ok(Value::Obj(o)) => o,
        _ => 0,
    }
}

fn focus(s: &Session) -> u32 {
    obj(s, s.vm.ui_root(s.player), "focusWindow")
}

/// A button's text, in small letters ("" for other windows).
fn button_text(s: &Session, w: u32) -> String {
    match s.vm.get_prop(w, "buttonText", 0) {
        Ok(Value::Str(t)) => t.replace(['|', '&'], "").to_ascii_lowercase(),
        _ => String::new(),
    }
}

/// The topmost window's class, as the root's window stack has it.
fn top(s: &mut Session) -> String {
    let root = s.vm.ui_root(s.player);
    match s.vm.call_by_name(root, "GetTopWindow", vec![]) {
        Ok(Value::Obj(w)) if w != 0 => {
            let c = s.vm.class_of(w).unwrap();
            s.vm.reg.class(c).path.rsplit('.').next().unwrap_or("").to_string()
        }
        _ => String::new(),
    }
}

/// Moves the cursor onto the middle of window `w` with the left stick, as a player would.
fn point_at(s: &mut Session, p: &mut PadUi, w: u32) {
    let (ox, oy) = s.vm.ui_window_origin(w);
    let [_, _, ww, wh] = s.vm.ui_geometry(w);
    let (tx, ty) = (ox + ww * 0.5, oy + wh * 0.5);
    for _ in 0..600 {
        let (x, y) = s.ui_cursor();
        let (dx, dy) = (tx - x, ty - y);
        if dx.abs() < 3.0 && dy.abs() < 3.0 {
            break;
        }
        let len = (dx * dx + dy * dy).sqrt();
        let tilt = 0.45 + 0.55 * (len / 120.0).min(1.0);
        p.set_sticks([dx / len * tilt, dy / len * tilt, 0.0, 0.0]);
        p.tick(s, DT);
    }
    p.set_sticks([0.0; 4]);
    p.tick(s, DT);
    let (x, y) = s.ui_cursor();
    assert!((tx - x).abs() < 5.0 && (ty - y).abs() < 5.0, "the cursor is at {x},{y}, not at {tx},{ty}");
}

#[test]
fn the_d_pad_and_a_go_through_the_menus_and_b_goes_back() {
    let Some(mut s) = open("00_Training") else { return };
    let mut p = PadUi::default();
    // nothing open: the button is the bindings'
    assert!(!p.button(&mut s, "Joy1", true));
    assert!(!p.button(&mut s, "Joy1", false));
    s.exec("ShowMainMenu");
    run(&mut s, 30);
    assert_eq!(top(&mut s), "MenuMain");
    let mut seen = std::collections::HashSet::new();
    for _ in 0..12 {
        tap(&mut s, &mut p, "JoyPovDown");
        let f = focus(&s);
        assert!(f != 0, "the d-pad gave nothing the focus");
        seen.insert(f);
    }
    assert!(seen.len() > 3, "the focus does not move: {seen:?}");
    // down to Settings
    let settings = (0..20).any(|_| {
        let on = button_text(&s, focus(&s)).contains("setting");
        if !on {
            tap(&mut s, &mut p, "JoyPovDown");
        }
        on
    });
    if settings {
        tap(&mut s, &mut p, "Joy1");
        run(&mut s, 20);
        assert_eq!(top(&mut s), "MenuSettings");
        tap(&mut s, &mut p, "Joy2");
        run(&mut s, 20);
        assert_eq!(top(&mut s), "MenuMain");
    } else {
        panic!("no Settings button reached");
    }
    tap(&mut s, &mut p, "Joy8");
    run(&mut s, 20);
    assert!(!PadUi::active(&s), "Start closes the menu");
}

#[test]
fn a_held_direction_repeats() {
    let Some(mut s) = open("00_Training") else { return };
    let mut p = PadUi::default();
    s.exec("ShowMainMenu");
    run(&mut s, 30);
    p.button(&mut s, "JoyPovDown", true);
    let first = focus(&s);
    let mut changes = 0;
    let mut last = first;
    for _ in 0..60 {
        p.tick(&mut s, DT);
        if focus(&s) != last {
            changes += 1;
            last = focus(&s);
        }
    }
    p.button(&mut s, "JoyPovDown", false);
    assert!((4..=7).contains(&changes), "{changes} repeats in a second");
    let at = focus(&s);
    for _ in 0..60 {
        p.tick(&mut s, DT);
    }
    assert_eq!(focus(&s), at, "it went on after the release");
}

#[test]
fn the_stick_points_and_a_clicks() {
    let Some(mut s) = open("00_Training") else { return };
    let mut p = PadUi::default();
    s.exec("ShowMainMenu");
    run(&mut s, 30);
    let root = s.vm.ui_root(s.player);
    let menu = s.vm.ui_find_child(root, "MenuMain");
    // the button that opens the settings
    let mut button = 0;
    let mut stack = vec![menu];
    while let Some(w) = stack.pop() {
        if button_text(&s, w).contains("setting") {
            button = w;
        }
        let mut c = obj(&s, w, "firstChild");
        while c != 0 {
            stack.push(c);
            c = obj(&s, c, "nextSibling");
        }
    }
    assert!(button != 0, "no Settings button");
    point_at(&mut s, &mut p, button);
    tap(&mut s, &mut p, "Joy1");
    run(&mut s, 20);
    assert_eq!(top(&mut s), "MenuSettings");
}

#[test]
fn the_bumpers_go_through_the_data_vault() {
    let Some(mut s) = open("00_Training") else { return };
    let mut p = PadUi::default();
    s.exec("ShowInventoryWindow");
    run(&mut s, 30);
    let order = ["Inventory", "Health", "Augmentations", "Skills", "Goals", "Conversations", "Images", "Logs"];
    assert_eq!(top(&mut s), "PersonaScreenInventory");
    for k in 1..=order.len() {
        tap(&mut s, &mut p, "Joy6");
        run(&mut s, 20);
        assert_eq!(top(&mut s), format!("PersonaScreen{}", order[k % order.len()]));
    }
    tap(&mut s, &mut p, "Joy5");
    run(&mut s, 20);
    assert_eq!(top(&mut s), "PersonaScreenLogs");
    tap(&mut s, &mut p, "Joy2");
    run(&mut s, 20);
    assert!(!PadUi::active(&s), "B closes the screen");
}

#[test]
fn the_d_pad_writes_in_a_text_field() {
    let Some(mut s) = open("00_Training") else { return };
    let mut p = PadUi::default();
    s.exec("ShowMainMenu");
    run(&mut s, 30);
    let root = s.vm.ui_root(s.player);
    let menu = s.vm.ui_find_child(root, "MenuMain");
    let ew_class = s.vm.reg.obj_id("Extension.EditWindow").0;
    let Ok(Value::Obj(ew)) = s.vm.call_by_name(menu, "NewChild", vec![Value::Obj(ew_class)]) else { panic!() };
    s.vm.call_by_name(ew, "SetSize", vec![Value::Float(200.0), Value::Float(20.0)]).unwrap();
    s.vm.call_by_name(menu, "SetFocusWindow", vec![Value::Obj(ew)]).unwrap();
    run(&mut s, 2);
    let text = |s: &mut Session| match s.vm.call_by_name(ew, "GetText", vec![]) {
        Ok(Value::Str(t)) => t,
        e => panic!("{e:?}"),
    };
    // "a", on to "c", a new letter, back from "a" to the end of the list, taken away
    tap(&mut s, &mut p, "JoyPovRight");
    assert_eq!(text(&mut s), "a");
    tap(&mut s, &mut p, "JoyPovDown");
    tap(&mut s, &mut p, "JoyPovDown");
    assert_eq!(text(&mut s), "c");
    tap(&mut s, &mut p, "JoyPovRight");
    assert_eq!(text(&mut s), "ca");
    tap(&mut s, &mut p, "JoyPovUp");
    assert_eq!(text(&mut s), "c/");
    tap(&mut s, &mut p, "JoyPovLeft");
    assert_eq!(text(&mut s), "c");
}

/// The key screen takes the pad's own buttons while it waits for a key.
#[test]
fn a_pad_button_can_be_bound_in_the_key_screen() {
    let Some(mut s) = open("00_Training") else { return };
    let mut p = PadUi::default();
    s.exec("ShowMainMenu");
    run(&mut s, 30);
    assert!(s.open_menu_screen("MenuScreenCustomizeKeys"));
    run(&mut s, 30);
    let root = s.vm.ui_root(s.player);
    let screen = s.vm.ui_find_child(root, "MenuScreenCustomizeKeys");
    let list = obj(&s, screen, "lstKeys");
    let Ok(Value::Int(row)) = s.vm.call_by_name(list, "IndexToRowId", vec![Value::Int(0)]) else { panic!() };
    s.vm.call_by_name(list, "SelectRow", vec![Value::Int(row), Value::Bool(true)]).unwrap();
    s.vm.call_by_name(screen, "SetFocusWindow", vec![Value::Obj(list)]).unwrap();
    s.vm.call_by_name(screen, "ListRowActivated", vec![Value::Obj(list), Value::Int(row)]).unwrap();
    run(&mut s, 5);
    assert!(s.vm.ui_waits_for_binding(s.player));
    let before = s.vm.get_prop(screen, "Pending", 0).unwrap().as_i32().unwrap();
    tap(&mut s, &mut p, "Joy3");
    assert!(!s.vm.ui_waits_for_binding(s.player), "the screen still waits");
    let after = s.vm.get_prop(screen, "Pending", 0).unwrap().as_i32().unwrap();
    assert!(after > before, "nothing was bound");
    let commands: Vec<String> = (before..after).filter_map(|i| match s.vm.get_prop(screen, "PendingCommands", i as u32) { Ok(Value::Str(c)) => Some(c), _ => None }).collect();
    assert!(commands.iter().any(|c| c.contains("Joy3")), "{commands:?}");
}

/// Issue #2: a key bound in the key screen is kept once the screen saves (`SET InputExt <key> <alias>`).
#[test]
fn a_binding_made_in_the_key_screen_is_saved() {
    let Some(mut s) = open("00_Training") else { return };
    let mut p = PadUi::default();
    s.exec("ShowMainMenu");
    run(&mut s, 30);
    assert!(s.open_menu_screen("MenuScreenCustomizeKeys"));
    run(&mut s, 30);
    let root = s.vm.ui_root(s.player);
    let screen = s.vm.ui_find_child(root, "MenuScreenCustomizeKeys");
    let list = obj(&s, screen, "lstKeys");
    let Ok(Value::Int(row)) = s.vm.call_by_name(list, "IndexToRowId", vec![Value::Int(0)]) else { panic!() };
    s.vm.call_by_name(list, "SelectRow", vec![Value::Int(row), Value::Bool(true)]).unwrap();
    s.vm.call_by_name(screen, "SetFocusWindow", vec![Value::Obj(list)]).unwrap();
    s.vm.call_by_name(screen, "ListRowActivated", vec![Value::Obj(list), Value::Int(row)]).unwrap();
    run(&mut s, 5);
    tap(&mut s, &mut p, "Joy3");
    let Ok(Value::Str(alias)) = s.vm.get_prop(screen, "AliasNames", 0) else { panic!() };
    s.vm.call_by_name(screen, "SaveSettings", vec![]).unwrap();
    run(&mut s, 5);
    let joy3 = dx_input::key_code("Joy3").unwrap();
    assert_eq!(s.input.bindings.binding(joy3), Some(alias.as_str()));
    assert_eq!(dx_play::load_bindings().binding(joy3), Some(alias.as_str()));
}

#[test]
fn a_screen_that_closes_does_not_keep_the_button() {
    let Some(mut s) = open("00_Training") else { return };
    let mut p = PadUi::default();
    s.exec("ShowMainMenu");
    run(&mut s, 30);
    // pressed in the menu, let go in the game: the release is the menu's, and the next press the bindings'
    p.button(&mut s, "Joy2", true);
    run(&mut s, 30);
    assert!(!PadUi::active(&s));
    assert!(p.button(&mut s, "Joy2", false));
    assert!(!p.button(&mut s, "Joy2", true));
}

#[test]
fn a_changes_a_setting_and_the_dialog_stays() {
    let Some(mut s) = open("00_Training") else { return };
    let mut p = PadUi::default();
    s.exec("ShowMainMenu");
    run(&mut s, 30);
    assert!(s.open_menu_screen("MenuScreenOptions"));
    run(&mut s, 30);
    // a choice button with the focus (a setting that toggles)
    let class = s.vm.reg.class_by_name("MenuUIChoiceButton").unwrap();
    let on_choice = (0..30).any(|_| {
        tap(&mut s, &mut p, "JoyPovDown");
        s.vm.class_of(focus(&s)).is_some_and(|c| s.vm.is_a(c, class))
    });
    assert!(on_choice, "no setting reached");
    let choice = obj(&s, focus(&s), "winParent");
    let value = |s: &Session| s.vm.get_prop(choice, "currentValue", 0).ok().and_then(|v| v.as_i32());
    let before = value(&s);
    assert!(before.is_some());
    tap(&mut s, &mut p, "Joy1");
    assert_ne!(value(&s), before, "the setting did not change");
    assert_eq!(top(&mut s), "MenuScreenOptions", "the dialog closed");
}

/// What the default layout's right stick turns and looks at full tilt, in degrees per second.
#[test]
fn the_right_stick_turns_at_a_playable_speed() {
    let Some(mut s) = open("00_Training") else { return };
    let yaw0 = s.yaw;
    s.input.analog(key_code("JoyZ").unwrap(), 1.0);
    run(&mut s, 30);
    s.input.analog(key_code("JoyZ").unwrap(), 0.0);
    let turn = (s.yaw.wrapping_sub(yaw0)) as f32 * 360.0 / 65536.0 / 0.5;
    run(&mut s, 5);
    let pitch0 = s.pitch;
    s.input.analog(key_code("JoyR").unwrap(), -1.0);
    run(&mut s, 12);
    s.input.analog(key_code("JoyR").unwrap(), 0.0);
    let look = (s.pitch - pitch0) as f32 * 360.0 / 65536.0 / 0.2;
    eprintln!("turn {turn} deg/s, look {look} deg/s");
    assert!((120.0..260.0).contains(&turn.abs()), "turn {turn}");
    assert!((70.0..200.0).contains(&look), "look {look}");
}
