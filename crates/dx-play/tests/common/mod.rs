//! Helpers shared by the dx-play tests that load the game. Every test file is a crate of its own and uses only some
//! of them, hence the `dead_code` allowance.
#![allow(dead_code)]

use dx_play::Session;
use std::path::{Path, PathBuf};

/// A new game started from the menu map onto Liberty Island, after five steps of `dt`. `None` without
/// `DEUSEX_DIR` (the test then does nothing).
pub fn new_game(dt: f32) -> Option<Session> {
    let g = PathBuf::from(std::env::var_os("DEUSEX_DIR")?);
    let mut s = Session::open(&g, "DX").unwrap();
    s.exec("StartNewGame 01_NYC_UNATCOIsland");
    for _ in 0..5 {
        s.step_bound(dt);
    }
    assert_eq!(s.map_name, "01_NYC_UNATCOIsland");
    Some(s)
}

/// Draws the session at 800x600 with Vulkan and writes it as `name` into the workspace's `out/screenshots`.
pub fn shot(s: &mut Session, r: &mut Option<dx_vk::renderer::Renderer>, name: &str) {
    let img = s.render_vk(r, 800, 600).expect("vulkan render");
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../out/screenshots");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(name), dx_soft::png(img.width, img.height, &img.rgba)).unwrap();
}

/// Removes a probe run's link tree: the symbolic links in `dir` and `dir/System`, and the files the probe wrote.
pub fn unlink_tree(dir: &Path) {
    for sub in [dir.join("System"), dir.to_path_buf()] {
        for e in std::fs::read_dir(&sub).into_iter().flatten().flatten() {
            if e.path().symlink_metadata().map(|m| m.file_type().is_symlink()).unwrap_or(false) {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
    for f in ["System/DeusEx.ini", "System/DXProbe.ini", "System/DXProbe.u"] {
        let _ = std::fs::remove_file(dir.join(f));
    }
}
