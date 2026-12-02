//! Frames with every picture option on under the Khronos validation layer: no errors. Needs `DEUSEX_DIR`, the
//! validation layer and a Vulkan device with ray queries (skipped otherwise; lavapipe has none). Its own test binary:
//! `DX_VALIDATION` and `DX_QUALITY` are process-wide.

use dx_play::Session;
use std::path::PathBuf;

const DT: f32 = 1.0 / 30.0;

/// Multisampling, ray-traced shadows and ambient occlusion, bloom and modern colour together: the scene stops twice a
/// frame (the ray-traced passes, then the bloom). The bloom's stop must not touch the depth: with multisampling the
/// ray-traced passes leave its resolved copy read-only (WORKLOG 3.289: a barrier claimed it was still an attachment).
#[test]
fn every_option_at_once_draws_without_validation_errors() {
    let Some(g) = std::env::var_os("DEUSEX_DIR").map(PathBuf::from) else { return };
    std::env::set_var("DX_VALIDATION", "1");
    // filter, msaa, 10-bit scene, smooth lightmaps, pixel lighting, rt shadows, rt ao, bloom, fine lighting
    std::env::set_var("DX_QUALITY", "5,4,1,1,1,1,1,1,1");
    let mut s = Session::open(&g, "02_NYC_Street").unwrap();
    for _ in 0..10 {
        s.step(&dx_play::Input::default(), DT);
    }
    let mut r = None;
    let Ok(_) = s.render_vk(&mut r, 960, 540) else { return };
    let renderer = r.as_ref().unwrap();
    if !renderer.cx.validating() || renderer.cx.rt.is_none() {
        eprintln!("skipped: needs the validation layer and ray queries");
        r.take().unwrap().destroy();
        return;
    }
    let q = renderer.quality();
    assert!(q.msaa > 1 && q.rt_shadows && q.rt_ao && q.bloom && q.deep_color && q.fine_lighting, "{q:?}");
    for _ in 0..3 {
        let cam = s.render_camera();
        s.mark_rendered(&cam);
        s.step(&dx_play::Input::default(), DT);
        s.render_vk(&mut r, 960, 540).unwrap();
    }
    r.take().unwrap().destroy();
    assert_eq!(dx_vk::validation_errors(), 0, "the validation layer reported errors (see stderr)");
}
