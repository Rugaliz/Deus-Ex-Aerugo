//! The small pieces of engine maths that many crates need, kept in one place so that every copy computes the
//! same bits.
//!
//! Parity matters more than elegance here. The vector helpers are plain `f32` arithmetic in the engine's operand
//! order (`x*x' + y*y' + z*z'`, summed left to right, never fused), which is what the original's x87 code gives
//! wherever it stores its results as floats. Code that keeps values in extended precision (roots, normalisation,
//! coordinate transforms) has its own `f64` helpers next to the port of that function, because those differ
//! from one engine routine to the next.
//!
//! Every function is `#[inline]`: they are called in the physics, collision and visibility inner loops of other
//! crates, and the release profile has no LTO.
#![forbid(unsafe_code)]

/// A location or direction in world units (`FVector`).
pub type Vec3 = [f32; 3];

/// `a + b`.
#[inline]
pub fn add(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

/// `a - b`.
#[inline]
pub fn sub(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

/// `a * s`.
#[inline]
pub fn scale(a: Vec3, s: f32) -> Vec3 {
    [a[0] * s, a[1] * s, a[2] * s]
}

/// `a | b` (dot product), summed `(x + y) + z`.
#[inline]
pub fn dot(a: Vec3, b: Vec3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// `a ^ b` (cross product).
#[inline]
pub fn cross(a: Vec3, b: Vec3) -> Vec3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

/// `FVector::SizeSquared`.
#[inline]
pub fn size_sq(a: Vec3) -> f32 {
    dot(a, a)
}

/// MSVC's `_ftol` (`fistp QWORD` with truncation, the low 32 bits returned), which the engine uses for every
/// float-to-int conversion. Outside the 64-bit range (and NaN, the infinities) the FPU stores the "integer
/// indefinite" 0x8000000000000000, whose low half is 0 (probes `vm.cast.float.int.*`).
#[inline]
pub fn ftol(x: f64) -> i32 {
    if x.is_nan() || x >= 9_223_372_036_854_775_808.0 || x < -9_223_372_036_854_775_808.0 {
        0
    } else {
        x.trunc() as i64 as i32
    }
}

/// `FGlobalMath::TrigFLOAT`: the sines of `i * 2pi / 16384`, computed in double and stored as float.
fn trig_table() -> &'static [f32; 16384] {
    static T: std::sync::OnceLock<Box<[f32; 16384]>> = std::sync::OnceLock::new();
    T.get_or_init(|| {
        let mut t = Box::new([0.0f32; 16384]);
        for (i, x) in t.iter_mut().enumerate() {
            *x = (i as f64 * 0.000_383_495_196_971_410_3).sin() as f32;
        }
        t
    })
}

/// `GMath.SinTab(angle)`: the table sine of a rotator angle (65536 units per turn), in steps of 4 units.
#[inline]
pub fn sin_tab(a: i32) -> f32 {
    trig_table()[((a >> 2) & 16383) as usize]
}

/// `GMath.CosTab(angle)`: the sine table a quarter turn on.
#[inline]
pub fn cos_tab(a: i32) -> f32 {
    trig_table()[((a.wrapping_add(16384) >> 2) & 16383) as usize]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sine_table_steps_and_quarter_turns() {
        assert_eq!(sin_tab(0), 0.0);
        assert_eq!(sin_tab(16384), 1.0);
        assert_eq!(cos_tab(0), 1.0);
        // steps of 4 units: 1..3 read the same entry as 0
        assert_eq!(sin_tab(3), sin_tab(0));
        assert_eq!(sin_tab(-16384), -1.0);
        assert_eq!(sin_tab(65536 + 100), sin_tab(100));
        for a in [0, 400, 9000, 30000, -1234] {
            let want = ((((a >> 2) & 16383) as f64) * std::f64::consts::TAU / 16384.0).sin() as f32;
            assert!((sin_tab(a) - want).abs() <= f32::EPSILON, "{a}");
        }
    }

    #[test]
    fn ftol_truncates_and_keeps_the_low_half() {
        assert_eq!(ftol(3.9), 3);
        assert_eq!(ftol(-3.9), -3);
        assert_eq!(ftol(4_294_967_301.0), 5);
        assert_eq!(ftol(-2_147_483_649.0), 2_147_483_647);
        for x in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 9.3e18, -9.3e18] {
            assert_eq!(ftol(x), 0, "{x}");
        }
        // -2^63 itself is representable: its low half is 0 too
        assert_eq!(ftol(-9_223_372_036_854_775_808.0), 0);
    }

    #[test]
    fn vector_helpers() {
        let (a, b) = ([1.0, 2.0, 3.0], [4.0, -5.0, 6.0]);
        assert_eq!(add(a, b), [5.0, -3.0, 9.0]);
        assert_eq!(sub(a, b), [-3.0, 7.0, -3.0]);
        assert_eq!(scale(a, 2.0), [2.0, 4.0, 6.0]);
        assert_eq!(dot(a, b), 12.0);
        assert_eq!(cross([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]), [0.0, 0.0, 1.0]);
        assert_eq!(size_sq(a), 14.0);
    }
}
