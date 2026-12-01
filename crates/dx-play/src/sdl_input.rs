//! SDL3 events -> the engine's key/axis events (`dx_input::InputProcessor`): keyboard, mouse buttons, wheel, relative
//! mouse motion and game controllers.

use dx_input::key_code;
use dx_play::Session;
use sdl3::event::Event;
use sdl3::gamepad::{Axis, Button, Gamepad};
use sdl3::keyboard::Scancode;
use sdl3::mouse::MouseButton;
use std::collections::HashMap;

/// Names of the engine key(s) a physical key stands for. Shift, control and alt send the specific key and the generic one,
/// so a binding on either works.
fn scancode_names(sc: Scancode) -> Vec<String> {
    use Scancode::*;
    let one = |s: &str| vec![s.to_string()];
    match sc {
        LShift => vec!["LShift".into(), "Shift".into()],
        RShift => vec!["RShift".into(), "Shift".into()],
        LCtrl => vec!["LControl".into(), "Ctrl".into()],
        RCtrl => vec!["RControl".into(), "Ctrl".into()],
        LAlt | RAlt => one("Alt"),
        Space => one("Space"),
        Return => one("Enter"),
        Tab => one("Tab"),
        Backspace => one("Backspace"),
        CapsLock => one("CapsLock"),
        Up => one("Up"),
        Down => one("Down"),
        Left => one("Left"),
        Right => one("Right"),
        PageUp => one("PageUp"),
        PageDown => one("PageDown"),
        Home => one("Home"),
        End => one("End"),
        Insert => one("Insert"),
        Delete => one("Delete"),
        Pause => one("Pause"),
        PrintScreen => one("PrintScrn"),
        KpPlus => one("GreyPlus"),
        KpMinus => one("GreyMinus"),
        KpMultiply => one("GreyStar"),
        KpDivide => one("GreySlash"),
        KpPeriod => one("NumPadPeriod"),
        Semicolon => one("Semicolon"),
        Equals => one("Equals"),
        Comma => one("Comma"),
        Minus => one("Minus"),
        Period => one("Period"),
        Slash => one("Slash"),
        Grave => one("Tilde"),
        LeftBracket => one("LeftBracket"),
        RightBracket => one("RightBracket"),
        Backslash => one("Backslash"),
        Apostrophe => one("SingleQuote"),
        other => {
            // letters, digits, F-keys and the keypad digits are named like SDL names them
            let n = format!("{other:?}");
            let n = if let Some(d) = n.strip_prefix("Kp").filter(|d| d.len() == 1 && d.chars().all(|c| c.is_ascii_digit())) {
                format!("NumPad{d}")
            } else if let Some(d) = n.strip_prefix("Num").or_else(|| n.strip_prefix('_')).filter(|d| d.len() == 1 && d.chars().all(|c| c.is_ascii_digit())) {
                // the number row (the SDL binding calls them `_1`..`_0`)
                d.to_string()
            } else {
                n
            };
            vec![n]
        }
    }
}

/// The key the window system sees for a physical key: WinDrv passes the generic virtual key for the modifiers
/// (`IK_Shift` 0x10, `IK_Ctrl` 0x11, `IK_Alt` 0x12), not the left/right ones.
fn ui_key_code(names: &[String]) -> Option<u8> {
    for generic in ["Shift", "Ctrl", "Alt"] {
        if names.iter().any(|n| n == generic) {
            return key_code(generic);
        }
    }
    names.first().and_then(|n| key_code(n))
}

pub struct SdlInput {
    gamepad_subsystem: Option<sdl3::GamepadSubsystem>,
    pads: HashMap<u32, Gamepad>,
    /// Raw stick positions (left x/y, right x/y) in -1..1.
    sticks: [f32; 4],
    triggers: [bool; 2],
    /// The pad in the window system's screens.
    ui: dx_play::pad::PadUi,
}

/// The character the original's window procedure gets for a key that SDL gives no text for: with Alt held (and not
/// Ctrl) the key's own character (`WM_SYSCHAR`, Shift and Caps Lock applied; Alt+Enter is the fullscreen switch, no
/// character), with Ctrl a letter's control character (1..26), and Backspace, Tab and Escape (8, 9, 27).
fn synthesized_char(sc: Scancode, keymod: sdl3::keyboard::Mod) -> Option<char> {
    use sdl3::keyboard::Mod;
    let alt = keymod.intersects(Mod::LALTMOD | Mod::RALTMOD);
    let ctrl = keymod.intersects(Mod::LCTRLMOD | Mod::RCTRLMOD);
    match sc {
        Scancode::Backspace => return Some('\u{8}'),
        Scancode::Tab => return Some('\t'),
        Scancode::Escape => return Some('\u{1b}'),
        Scancode::Return | Scancode::KpEnter => return None,
        _ => {}
    }
    let plain = keymod - (Mod::LALTMOD | Mod::RALTMOD | Mod::LCTRLMOD | Mod::RCTRLMOD | Mod::LGUIMOD | Mod::RGUIMOD);
    let k = sdl3::keyboard::Keycode::from_scancode(sc, sdl3::sys::keycode::SDL_Keymod(plain.bits()), true)?.to_ll().0;
    let ch = char::from_u32(k)?;
    if ctrl && !alt {
        let l = ch.to_ascii_lowercase();
        return l.is_ascii_lowercase().then(|| char::from(l as u8 - b'a' + 1));
    }
    (alt && !ctrl && !ch.is_control() && (ch as u32) < 0x4000_0000).then_some(ch)
}

impl SdlInput {
    pub fn new(sdl: &sdl3::Sdl) -> SdlInput {
        let gamepad_subsystem = sdl.gamepad().ok();
        let mut s = SdlInput { gamepad_subsystem, pads: HashMap::new(), sticks: [0.0; 4], triggers: [false; 2], ui: Default::default() };
        if let Some(g) = &s.gamepad_subsystem {
            for id in g.gamepads().unwrap_or_default() {
                if let Ok(p) = g.open(id) {
                    s.pads.insert(id.into(), p);
                }
            }
        }
        s
    }

    /// Feeds one SDL event. Returns false for events that are not input.
    pub fn event(&mut self, session: &mut Session, window_size: (f32, f32), e: &Event) -> bool {
        // the window system gets every key and button first (`XInputExt::Process`, 1002d0b0): the root keeps its
        // key-down map from all of them and takes them only while it handles the keyboard or mouse; an event it takes
        // never reaches the bindings, and every key the bindings have down is released (as a real release)
        match e {
            Event::KeyDown { scancode: Some(sc), .. } | Event::KeyUp { scancode: Some(sc), .. } => {
                let down = matches!(e, Event::KeyDown { .. });
                let repeat = matches!(e, Event::KeyDown { repeat: true, .. });
                // the character Windows sends after the key (`WM_CHAR`/`WM_SYSCHAR`) that SDL does not: Alt+letter and
                // the control characters; it reaches `UEngine::Key` whatever happens to the key event
                let typed = match e {
                    Event::KeyDown { keymod, .. } => synthesized_char(*sc, *keymod),
                    _ => None,
                };
                // the console's `KeyEvent` first (`UEngine::InputEvent`, autorepeats included): an event it takes goes
                // no further (`XInputExt::PreProcess` does nothing: not the window system, not the bindings)
                let code = ui_key_code(&scancode_names(*sc));
                let mut handled = false;
                if let Some(c) = code {
                    handled = session.console_key_event(c, if down { 1 } else { 3 }, 0.0);
                }
                if !handled {
                    if let Some(c) = code {
                        if session.ui_key(c, down) {
                            session.input.release_all();
                            handled = true;
                        }
                    }
                }
                if let Some(ch) = typed {
                    session.type_char(ch);
                }
                // a held key's repeats are for the console and the window system only (the bindings ignore a press of
                // a key that is down)
                if handled || repeat {
                    return true;
                }
            }
            Event::TextInput { text, .. } => {
                // `UEngine::Key`: the console's `KeyType` first, then the window system
                let mut any = false;
                for ch in text.chars() {
                    any |= session.type_char(ch);
                }
                if any || session.ui_wants_keyboard() {
                    return true;
                }
            }
            Event::MouseButtonDown { mouse_btn, .. } | Event::MouseButtonUp { mouse_btn, .. } => {
                let down = matches!(e, Event::MouseButtonDown { .. });
                let code = match mouse_btn {
                    MouseButton::Left => Some("LeftMouse"),
                    MouseButton::Right => Some("RightMouse"),
                    MouseButton::Middle => Some("MiddleMouse"),
                    _ => None,
                };
                if let Some(c) = code.and_then(key_code) {
                    let took = session.console_key_event(c, if down { 1 } else { 3 }, 0.0);
                    if took {
                        return true;
                    }
                    if session.ui_key(c, down) {
                        session.input.release_all();
                        return true;
                    }
                }
            }
            Event::MouseWheel { y, .. } => {
                // WinDrv: the wheel's axis (`IK_MouseW`, 120 a notch) and one press and release per notch; each through
                // the console's `KeyEvent` first, then the window system while it has the mouse
                let name = if *y > 0.0 { "MouseWheelUp" } else { "MouseWheelDown" };
                let notches = y.abs().round().max(1.0) as u32;
                let mut took = session.console_key_event(0xE6, 4, *y * 120.0);
                if !took && session.ui_wants_mouse() {
                    session.ui_axis(0xE6);
                }
                if let Some(c) = key_code(name) {
                    for _ in 0..notches {
                        for down in [true, false] {
                            if session.console_key_event(c, if down { 1 } else { 3 }, 0.0) {
                                took = true;
                            } else if session.ui_wants_mouse() {
                                session.ui_key(c, down);
                            }
                        }
                    }
                }
                if session.ui_wants_mouse() {
                    session.input.release_all();
                    return true;
                }
                if took {
                    return true;
                }
            }
            Event::MouseMotion { x, y, xrel, yrel, .. } => {
                // the mouse axes (`IK_MouseX`, `IK_MouseY`, up positive) through the console's `KeyEvent`, then the root
                // (`RawMouseButtonPressed` with action 4) while it has the mouse: taken, they release the held keys
                let mut took = false;
                for (code, d) in [(0xE4u8, *xrel), (0xE5u8, -*yrel)] {
                    if d != 0.0 && session.console_key_event(code, 4, d) {
                        took = true;
                    }
                }
                if session.ui_wants_mouse() {
                    session.ui_mouse_abs(*x, *y, window_size.0, window_size.1);
                    for (code, d) in [(0xE4u8, *xrel), (0xE5u8, -*yrel)] {
                        if d != 0.0 {
                            session.ui_axis(code);
                        }
                    }
                    session.input.release_all();
                    return true;
                }
                if took {
                    return true;
                }
            }
            _ => {}
        }
        // mouse counts scaled to the 400 DPI mice the game was tuned for (`AerugoSettings.MouseDPI`)
        let mouse_scale = session.mouse_scale;
        let input = &mut session.input;
        let key = |input: &mut dx_input::InputProcessor, name: &str, down: bool| {
            if let Some(c) = key_code(name) {
                input.key(c, down);
            }
        };
        match e {
            Event::KeyDown { scancode: Some(sc), repeat: false, .. } | Event::KeyUp { scancode: Some(sc), .. } => {
                let down = matches!(e, Event::KeyDown { .. });
                for n in scancode_names(*sc) {
                    key(input, &n, down);
                }
            }
            Event::MouseButtonDown { mouse_btn, .. } | Event::MouseButtonUp { mouse_btn, .. } => {
                let down = matches!(e, Event::MouseButtonDown { .. });
                match mouse_btn {
                    MouseButton::Left => key(input, "LeftMouse", down),
                    MouseButton::Right => key(input, "RightMouse", down),
                    MouseButton::Middle => key(input, "MiddleMouse", down),
                    _ => {}
                }
            }
            Event::MouseWheel { y, .. } => {
                // each notch is a press and release of the wheel "key" (press runs the binding)
                let name = if *y > 0.0 { "MouseWheelUp" } else { "MouseWheelDown" };
                for _ in 0..y.abs().round().max(1.0) as u32 {
                    key(input, name, true);
                    key(input, name, false);
                }
            }
            Event::MouseMotion { xrel, yrel, .. } => {
                // the engine's mouse axes: right and up are positive
                if let Some(c) = key_code("MouseX") {
                    input.axis(c, *xrel * mouse_scale);
                }
                if let Some(c) = key_code("MouseY") {
                    input.axis(c, -*yrel * mouse_scale);
                }
            }
            Event::GamepadAdded { which, .. } => {
                if let Some(g) = &self.gamepad_subsystem {
                    if let Ok(p) = g.open(*which) {
                        self.pads.insert((*which).into(), p);
                    }
                }
            }
            Event::GamepadRemoved { which, .. } => {
                self.pads.remove(&(*which).into());
                self.sticks = [0.0; 4];
            }
            Event::GamepadButtonDown { button, .. } | Event::GamepadButtonUp { button, .. } => {
                let down = matches!(e, Event::GamepadButtonDown { .. });
                let name = match button {
                    Button::South => "Joy1",
                    Button::East => "Joy2",
                    Button::West => "Joy3",
                    Button::North => "Joy4",
                    Button::LeftShoulder => "Joy5",
                    Button::RightShoulder => "Joy6",
                    Button::Back => "Joy7",
                    Button::Start => "Joy8",
                    Button::LeftStick => "Joy9",
                    Button::RightStick => "Joy10",
                    Button::DPadUp => "JoyPovUp",
                    Button::DPadDown => "JoyPovDown",
                    Button::DPadLeft => "JoyPovLeft",
                    Button::DPadRight => "JoyPovRight",
                    _ => return true,
                };
                self.pad_button(session, name, down);
            }
            Event::GamepadAxisMotion { axis, value, .. } => match axis {
                Axis::LeftX => self.sticks[0] = *value as f32 / 32767.0,
                Axis::LeftY => self.sticks[1] = *value as f32 / 32767.0,
                Axis::RightX => self.sticks[2] = *value as f32 / 32767.0,
                Axis::RightY => self.sticks[3] = *value as f32 / 32767.0,
                // triggers press the digital buttons Joy11 (right) and Joy12 (left) past half travel
                Axis::TriggerRight => self.trigger(session, 0, "Joy11", *value),
                Axis::TriggerLeft => self.trigger(session, 1, "Joy12", *value),
            },
            _ => return false,
        }
        true
    }

    /// Once a frame, after its events: the pad's sticks go to the open screen (`pad::PadUi`) or to the engine's axes.
    pub fn frame(&mut self, session: &mut Session, dt: f32) {
        let in_ui = dx_play::pad::PadUi::active(session);
        self.ui.set_sticks(self.sticks);
        self.ui.tick(session, dt);
        // the player does not walk or look while a screen has the input
        let [lx, ly, rx, ry] = if in_ui { [0.0; 4] } else { self.sticks };
        let (lx, ly) = dx_play::pad::stick_response(lx, ly, 1.0);
        // (finer aim near the middle)
        let (rx, ry) = dx_play::pad::stick_response(rx, ry, 1.6);
        for (name, v) in [("JoyX", lx), ("JoyY", ly), ("JoyZ", rx), ("JoyR", ry)] {
            if let Some(c) = key_code(name) {
                session.input.analog(c, v);
            }
        }
    }

    /// The window lost the focus: the sticks count as let go until they move again.
    pub fn focus_lost(&mut self) {
        self.sticks = [0.0; 4];
    }

    /// A pad button: the open screen's, else the console's, else a key of the bindings.
    fn pad_button(&mut self, session: &mut Session, name: &'static str, down: bool) {
        if self.ui.button(session, name, down) {
            return;
        }
        if let Some(c) = key_code(name) {
            if session.console_key_event(c, if down { 1 } else { 3 }, 0.0) {
                return;
            }
            // (the window system keeps every key's state)
            if session.ui_key(c, down) {
                session.input.release_all();
                return;
            }
            session.input.key(c, down);
        }
    }

    fn trigger(&mut self, session: &mut Session, i: usize, name: &'static str, v: i16) {
        let down = v > 16000;
        if self.triggers[i] != down {
            self.triggers[i] = down;
            self.pad_button(session, name, down);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn number_row_and_keypad_keys_have_engine_names() {
        for (sc, name) in [(Scancode::_1, "1"), (Scancode::_0, "0"), (Scancode::Kp5, "NumPad5"), (Scancode::A, "A"), (Scancode::F1, "F1")] {
            let n = scancode_names(sc);
            assert_eq!(n, vec![name.to_string()], "{sc:?}");
            assert!(key_code(name).is_some(), "{name} is not an engine key");
        }
    }

    /// Pad events as SDL sends them: in play the stick walks the player; with a menu open it moves the cursor instead.
    #[test]
    fn the_left_stick_walks_or_points() {
        let Some(g) = std::env::var_os("DEUSEX_DIR") else { return };
        let mut s = Session::open(std::path::Path::new(&g), "00_Training").unwrap();
        let mut pad = SdlInput { gamepad_subsystem: None, pads: HashMap::new(), sticks: [0.0; 4], triggers: [false; 2], ui: Default::default() };
        let dt = 1.0 / 60.0;
        let run = |s: &mut Session, pad: &mut SdlInput, n: usize| {
            for _ in 0..n {
                pad.frame(s, dt);
                s.step_bound(dt);
                let _ = s.ui_quads(800, 600);
            }
        };
        let moved = |a: [f32; 3], b: [f32; 3]| ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt();
        run(&mut s, &mut pad, 60);
        // up on the stick is negative
        let axis = |axis, value| Event::GamepadAxisMotion { timestamp: 0, which: sdl3::sys::joystick::SDL_JoystickID(1).into(), axis, value };
        pad.event(&mut s, (800.0, 600.0), &axis(Axis::LeftY, -32767));
        let a = s.player_location();
        run(&mut s, &mut pad, 60);
        let b = s.player_location();
        assert!(moved(a, b) > 100.0, "the stick does not walk: {}", moved(a, b));
        // the menu, opened with Start while the stick is held: the player stays, the cursor moves
        let start = |down| {
            let (timestamp, which, button) = (0, sdl3::sys::joystick::SDL_JoystickID(1).into(), Button::Start);
            if down { Event::GamepadButtonDown { timestamp, which, button } } else { Event::GamepadButtonUp { timestamp, which, button } }
        };
        pad.event(&mut s, (800.0, 600.0), &start(true));
        pad.event(&mut s, (800.0, 600.0), &start(false));
        s.step_bound(dt);
        assert!(s.ui_wants_mouse(), "Start opens no menu");
        run(&mut s, &mut pad, 30);
        let (c0, p0) = (s.ui_cursor(), s.player_location());
        pad.event(&mut s, (800.0, 600.0), &axis(Axis::LeftY, 32767));
        run(&mut s, &mut pad, 20);
        assert!(s.ui_cursor().1 > c0.1 + 20.0, "the cursor did not move down: {c0:?} {:?}", s.ui_cursor());
        assert!(moved(p0, s.player_location()) < 1.0, "the player walks behind the menu");
        pad.focus_lost();
        let c1 = s.ui_cursor();
        run(&mut s, &mut pad, 20);
        assert_eq!(s.ui_cursor(), c1, "the stick goes on without the focus");
    }
}
