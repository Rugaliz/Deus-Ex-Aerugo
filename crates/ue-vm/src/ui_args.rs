//! Readers for the arguments of the window-system natives (Extension.dll's `XWindow` family). An optional parameter
//! the script left out arrives as `Value::Void`: `fl` and `bl` then give the native's own default, the others zero.
//! The names are short because the native tables call them on almost every line.

use crate::Value;

/// Float argument `i`, `d` when it was left out.
pub(crate) fn fl(a: &[Value], i: usize, d: f32) -> f32 {
    match a.get(i) {
        None | Some(Value::Void) => d,
        Some(v) => v.as_f32().unwrap_or(d),
    }
}

/// Int argument `i` (0 when left out).
pub(crate) fn iv(a: &[Value], i: usize) -> i32 {
    a.get(i).and_then(Value::as_i32).unwrap_or(0)
}

/// Bool argument `i`, `d` when it was left out.
pub(crate) fn bl(a: &[Value], i: usize, d: bool) -> bool {
    match a.get(i) {
        Some(Value::Void) | None => d,
        Some(v) => v.as_bool().unwrap_or(d),
    }
}

/// Object argument `i` (0, none, for anything else).
pub(crate) fn ob(a: &[Value], i: usize) -> u32 {
    match a.get(i) {
        Some(Value::Obj(r)) => *r,
        _ => 0,
    }
}

/// String argument `i` (empty for anything else).
pub(crate) fn st(a: &[Value], i: usize) -> String {
    match a.get(i) {
        Some(Value::Str(s)) => s.clone(),
        _ => String::new(),
    }
}

/// `Color` struct argument `i` as R, G, B, A (all 0 for anything else).
pub(crate) fn color_arg(a: &[Value], i: usize) -> [u8; 4] {
    match a.get(i) {
        Some(Value::Struct(_, b)) if b.len() >= 4 => [b[0], b[1], b[2], b[3]],
        _ => [0, 0, 0, 0],
    }
}
