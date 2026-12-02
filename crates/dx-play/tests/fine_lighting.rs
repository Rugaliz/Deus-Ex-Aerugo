//! Fine lighting (`dx_vk::Quality::fine_lighting`, Color Depth "16-bit HQ"): the lightmaps without the engine's roundings
//! in a 10-bit atlas, switched on and off on a running renderer as the menu does. Needs `DEUSEX_DIR` and a Vulkan
//! device. Its own test binary: `DX_QUALITY` is process-wide.

use dx_play::Session;
use std::path::PathBuf;

const DT: f32 = 1.0 / 30.0;

/// With `DX_QUALITY` set to `q`, the session follows the options (the renderer and the world's lighting are made again
/// when they change) and draws the same moment.
fn picture(s: &mut Session, r: &mut Option<dx_vk::renderer::Renderer>, q: &str) -> Option<dx_soft::Image> {
    std::env::set_var("DX_QUALITY", q);
    if let Some(r) = r.as_mut() {
        s.follow_quality(r).unwrap();
    }
    // twice: the first draw lets the world's per-frame lights (the street's flickering lamps) catch up
    let _ = s.render_vk(r, 960, 540).ok()?;
    let cam = s.render_camera();
    s.mark_rendered(&cam);
    s.render_vk(r, 960, 540).ok()
}

fn mean_abs(a: &dx_soft::Image, b: &dx_soft::Image) -> f64 {
    a.rgba.chunks(4).zip(b.rgba.chunks(4)).map(|(x, y)| (0..3).map(|c| (x[c] as f64 - y[c] as f64).abs()).sum::<f64>()).sum::<f64>() / (a.rgba.len() / 4 * 3) as f64
}

fn mean(a: &dx_soft::Image) -> f64 {
    a.rgba.chunks(4).map(|x| (0..3).map(|c| x[c] as f64).sum::<f64>()).sum::<f64>() / (a.rgba.len() / 4 * 3) as f64
}

/// NYC Street (flickering lamps: per-frame merges on top of the static maps). Switching fine lighting on changes the
/// picture only by the lighting's small steps, at the same brightness on average; switching it off again gives the
/// engine's picture back exactly.
#[test]
fn fine_lighting_switches_on_a_running_renderer() {
    let Some(g) = std::env::var_os("DEUSEX_DIR").map(PathBuf::from) else { return };
    let mut s = Session::open(&g, "02_NYC_Street").unwrap();
    for _ in 0..30 {
        s.step(&dx_play::Input::default(), DT);
    }
    // filter, msaa, 16-bit, lightmaps, pixel, rt shadows, rt ao, bloom, fine
    let (exact_q, fine_q) = ("0,1,1,0,0,0,0,0,0", "0,1,1,0,0,0,0,0,1");
    let mut r = None;
    let Some(exact) = picture(&mut s, &mut r, exact_q) else { return };
    assert!(!r.as_ref().unwrap().quality().fine_lighting);
    let fine = picture(&mut s, &mut r, fine_q).unwrap();
    assert!(r.as_ref().unwrap().quality().fine_lighting);
    let back = picture(&mut s, &mut r, exact_q).unwrap();
    std::env::remove_var("DX_QUALITY");
    let d = mean_abs(&exact, &fine);
    eprintln!("fine lighting: mean difference {d:.3} per channel, mean {:.2} -> {:.2}", mean(&exact), mean(&fine));
    assert!(d > 0.0, "fine lighting changes the lightmaps");
    assert!(d < 2.0, "only by small steps: {d}");
    assert!((mean(&exact) - mean(&fine)).abs() < 1.0, "the same brightness on average");
    assert_eq!(mean_abs(&exact, &back), 0.0, "switched off: the engine's picture again");
    r.take().unwrap().destroy();
}
