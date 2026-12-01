//! A game controller in the window system's screens (menus, inventory, conversations, keypads, computers). The
//! original's windows know keyboard and mouse only, so while one of them has the input the pad stands in for both:
//! the left stick moves the cursor, the d-pad is the arrow keys (they move the keyboard focus), A presses what either
//! of them is on, B goes back, the right stick scrolls, the bumpers go through the data vault's screens (elsewhere
//! through a screen's groups, as Tab) and in a text field the d-pad picks letters. Everything goes in as key, button,
//! wheel and cursor events, on the path of the real ones. Outside the screens the pad is the engine's `Joy` keys and
//! axes (`sdl_input`), and the player's bindings decide.

use crate::Session;
use dx_input::key_code;

/// Stick travel ignored around the middle, as a share of the whole.
const DEAD_ZONE: f32 = 0.18;
/// The cursor's speed at full tilt, in heights of the screen per second.
const CURSOR_SPEED: f32 = 1.1;
/// Seconds until a held d-pad direction repeats, and between its repeats.
const REPEAT_FIRST: f32 = 0.4;
const REPEAT_NEXT: f32 = 0.11;
/// Wheel notches per second with the right stick at full tilt.
const SCROLL_SPEED: f32 = 14.0;
/// The characters the d-pad goes through in a text field.
const LETTERS: &str = "abcdefghijklmnopqrstuvwxyz0123456789 .-_@:/";

/// A stick's position after the dead zone: the direction kept, the length 0 at the dead zone's edge and 1 at the rim,
/// raised to `curve` (above 1: finer near the middle).
pub fn stick_response(x: f32, y: f32, curve: f32) -> (f32, f32) {
    let len = (x * x + y * y).sqrt();
    if len <= DEAD_ZONE {
        return (0.0, 0.0);
    }
    let out = ((len - DEAD_ZONE) / (1.0 - DEAD_ZONE)).min(1.0).powf(curve);
    (x / len * out, y / len * out)
}

/// What a press in a screen was sent as: its release goes the same way, whatever has opened or closed since.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Sent {
    /// A key or mouse button of the window system.
    Key(u8),
    /// Done at the press; nothing to release.
    Done,
}

/// The pad's state in the window system's screens.
#[derive(Debug, Default)]
pub struct PadUi {
    /// Buttons down in a screen (by their `Joy` name) and what they were sent as.
    down: Vec<(&'static str, Sent)>,
    /// The raw sticks: left x, y, right x, y (-1..1, down positive).
    sticks: [f32; 4],
    /// The cursor was used last (A clicks), not the arrow keys (A presses the window with the focus).
    pointing: bool,
    /// Where the cursor is, with the fraction of a unit the window system does not keep.
    cursor: (f32, f32),
    /// A held d-pad direction and the time until it repeats.
    repeat: Option<(&'static str, f32)>,
    /// Wheel notches not sent yet.
    scroll: f32,
}

impl PadUi {
    /// Does a screen have the input (the pad drives it, not the player)?
    pub fn active(session: &Session) -> bool {
        session.ui_wants_mouse() || session.ui_wants_keyboard()
    }

    /// A pad button (its `Joy` name) went down or up. True when a screen had it: the bindings must not see it.
    pub fn button(&mut self, session: &mut Session, name: &'static str, down: bool) -> bool {
        if !down {
            if self.repeat.is_some_and(|r| r.0 == name) {
                self.repeat = None;
            }
            let Some(i) = self.down.iter().position(|d| d.0 == name) else { return false };
            if let Sent::Key(code) = self.down.remove(i).1 {
                send_key(session, code, false);
            }
            return true;
        }
        if !PadUi::active(session) {
            return false;
        }
        // the key screen waits for a key to bind: the pad's own
        if session.vm.ui_waits_for_binding(session.player) {
            let Some(code) = key_code(name) else { return false };
            send_key(session, code, true);
            self.down.push((name, Sent::Key(code)));
            return true;
        }
        let sent = self.press(session, name);
        if name.starts_with("JoyPov") {
            self.repeat = Some((name, REPEAT_FIRST));
        }
        self.down.push((name, sent));
        session.input.release_all();
        true
    }

    /// What button `name` does in the screen on top.
    fn press(&mut self, session: &mut Session, name: &'static str) -> Sent {
        let key = |session: &mut Session, k: &str| {
            let code = key_code(k).expect("an engine key");
            send_key(session, code, true);
            Sent::Key(code)
        };
        match name {
            // A: a click at the cursor, or the window with the focus pressed
            "Joy1" => {
                if self.pointing && session.ui_wants_mouse() {
                    key(session, "LeftMouse")
                } else if session.vm.ui_button_has_focus(session.player) {
                    // (Enter is OK for the whole dialog in the settings' screens; Space presses the button there too)
                    key(session, "Space")
                } else {
                    key(session, "Enter")
                }
            }
            // B, Start and Back: the screen closes, or the menu goes a step back
            "Joy2" | "Joy7" | "Joy8" => {
                let sent = key(session, "Escape");
                session.type_char('\u{1b}');
                sent
            }
            "Joy3" => key(session, "RightMouse"),
            "Joy4" => key(session, "Tab"),
            "Joy11" => {
                self.pointing = true;
                key(session, "LeftMouse")
            }
            "Joy12" => key(session, "RightMouse"),
            "Joy5" | "Joy6" => {
                let dir = if name == "Joy6" { 1 } else { -1 };
                if !session.vm.ui_data_vault_step(session.player, dir) {
                    // the next or previous group of the screen (`RootWindow` moves with Tab and Shift+Tab)
                    let shift = key_code("Shift").expect("an engine key");
                    let tab = key_code("Tab").expect("an engine key");
                    if dir < 0 {
                        send_key(session, shift, true);
                    }
                    send_key(session, tab, true);
                    send_key(session, tab, false);
                    if dir < 0 {
                        send_key(session, shift, false);
                    }
                    self.pointing = false;
                }
                Sent::Done
            }
            "JoyPovUp" | "JoyPovDown" | "JoyPovLeft" | "JoyPovRight" => {
                self.direction(session, name);
                Sent::Done
            }
            // (the sticks' own buttons do nothing here)
            _ => Sent::Done,
        }
    }

    /// A d-pad direction pressed or repeated: an arrow key, or in a text field the letter before the insertion point.
    fn direction(&mut self, session: &mut Session, name: &str) {
        self.pointing = false;
        if session.vm.ui_text_field_has_focus(session.player) {
            let backspace = key_code("Backspace").expect("an engine key");
            let last = session.vm.ui_text_before_insertion(session.player);
            match name {
                "JoyPovRight" => {
                    session.type_char('a');
                }
                "JoyPovLeft" => tap(session, backspace),
                _ => {
                    let letters: Vec<char> = LETTERS.chars().collect();
                    let n = letters.len();
                    let at = last.and_then(|c| letters.iter().position(|&l| l == c.to_ascii_lowercase()));
                    let next = match (at, name) {
                        (Some(i), "JoyPovDown") => (i + 1) % n,
                        (Some(i), _) => (i + n - 1) % n,
                        (None, _) => 0,
                    };
                    if last.is_some() {
                        tap(session, backspace);
                    }
                    session.type_char(letters[next]);
                }
            }
            return;
        }
        let arrow = name.trim_start_matches("JoyPov");
        tap(session, key_code(arrow).expect("an engine key"));
    }

    /// The sticks' raw positions (left x, y, right x, y).
    pub fn set_sticks(&mut self, sticks: [f32; 4]) {
        self.sticks = sticks;
    }

    /// Once a frame of `dt` seconds: the cursor, the scrolling and the d-pad's repeats.
    pub fn tick(&mut self, session: &mut Session, dt: f32) {
        if !PadUi::active(session) {
            self.repeat = None;
            self.scroll = 0.0;
            return;
        }
        // (a stutter must not throw the cursor across the screen)
        let dt = dt.min(0.1);
        if let Some((name, left)) = self.repeat {
            let left = left - dt;
            if left <= 0.0 {
                self.direction(session, name);
                self.repeat = Some((name, REPEAT_NEXT));
            } else {
                self.repeat = Some((name, left));
            }
        }
        if !session.ui_wants_mouse() {
            return;
        }
        let (x, y) = stick_response(self.sticks[0], self.sticks[1], 2.0);
        if x != 0.0 || y != 0.0 {
            self.pointing = true;
            self.cursor = session.ui_move_cursor(self.cursor, (x * CURSOR_SPEED * dt, y * CURSOR_SPEED * dt));
        }
        let (_, scroll) = stick_response(0.0, self.sticks[3], 1.5);
        if scroll == 0.0 {
            self.scroll = 0.0;
        } else {
            self.scroll += scroll * SCROLL_SPEED * dt;
            while self.scroll.abs() >= 1.0 {
                let code = key_code(if self.scroll < 0.0 { "MouseWheelUp" } else { "MouseWheelDown" }).expect("an engine key");
                tap(session, code);
                self.scroll -= self.scroll.signum();
            }
        }
    }
}

/// A key or button event as the keyboard's and mouse's go: the console first, then the window system.
fn send_key(session: &mut Session, code: u8, down: bool) {
    if !session.console_key_event(code, if down { 1 } else { 3 }, 0.0) {
        session.ui_key(code, down);
    }
}

fn tap(session: &mut Session, code: u8) {
    send_key(session, code, true);
    send_key(session, code, false);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_dead_zone_is_round_and_the_rim_is_full_tilt() {
        assert_eq!(stick_response(0.1, 0.1, 1.0), (0.0, 0.0));
        let (x, y) = stick_response(1.0, 0.0, 2.0);
        assert!((x - 1.0).abs() < 1e-6 && y == 0.0);
        // a diagonal keeps its direction, also where one axis alone would be inside the dead zone
        let (x, y) = stick_response(0.9, 0.12, 1.0);
        assert!(x > 0.8 && (y / x - 0.12 / 0.9).abs() < 1e-5);
        // finer near the middle
        assert!(stick_response(0.5, 0.0, 2.0).0 < stick_response(0.5, 0.0, 1.0).0);
    }
}
