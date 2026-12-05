//! `DrawFrame`'s lists from the visibility walk (`OccludeBsp` links each draw list into one of three frame lists and
//! each sprite into the frame's sprite list, both at the head). Set `DEUSEX_DIR` to the game folder.

use dx_play::Session;
use std::path::PathBuf;

const PF_SEE_THROUGH: u32 = 0x47;
const PF_FLAG_MIRROR_DRAWN: u32 = 0x8000_0000;

fn open(map: &str) -> Option<Session> {
    let g = PathBuf::from(std::env::var_os("DEUSEX_DIR")?);
    let mut s = Session::open(&g, map).unwrap();
    for _ in 0..3 {
        s.step_bound(1.0 / 30.0);
    }
    Some(s)
}

/// Engine rules (OccludeBsp 10b18208..10b195fc, 10b247ec): a surface's list is `(flags & 0x47 != 0) + 1` unless the
/// mirror path took it (lists 0 or 1); a sprite is linked once, on its first visible piece; `DrawFrame` walks the
/// sprite list from the head (the last linked first) and the third surface list from the head (newest piece first).
#[test]
fn frame_lists_follow_the_walk() {
    let mut blended = 0;
    let mut drawn_sprites = 0;
    for map in ["01_NYC_UNATCOIsland", "09_NYC_Dockyard", "14_OceanLab_Lab", "06_HongKong_TongBase"] {
        let Some(mut s) = open(map) else { return };
        let mut cam = s.camera();
        for k in 0..8 {
            cam.yaw = k * 8192;
            let (_, frames) = s.compute_visibility(&cam, 800, 600);
            for f in &frames {
                let v = &f.vis;
                assert_eq!(v.surfaces.len(), v.surface_lists.len());
                for (&(_, flags, _), &list) in v.surfaces.iter().zip(&v.surface_lists) {
                    if flags & PF_FLAG_MIRROR_DRAWN == 0 {
                        assert_eq!(list, (flags & PF_SEE_THROUGH != 0) as u8 + 1, "{map} flags {flags:#x}");
                    } else {
                        assert!(list <= 1, "{map} mirror flags {flags:#x} list {list}");
                    }
                }
                // the sprite list holds every drawn sprite once
                let mut order = v.sprite_order.clone();
                order.sort();
                order.dedup();
                assert_eq!(order.len(), v.sprite_order.len(), "{map}: a sprite linked twice");
                let drawn: Vec<usize> = (0..v.sprites.len()).filter(|&i| v.sprites[i]).collect();
                assert_eq!(order, drawn, "{map}");
            }
            let main = &frames[0];
            blended += main.vis.surface_lists.iter().filter(|&&l| l == 2).count();
            drawn_sprites += main.vis.sprite_order.len();
            // the last sprite linked is the first drawn
            let ranks = Session::sprite_ranks(main);
            if let Some(&last) = main.vis.sprite_order.last() {
                let sp = &main.sprites[last];
                assert_eq!(ranks[&(sp.id, sp.item)], 0);
            }
        }
        // the renderer's third list: the main frame's non-occluding pieces, newest first
        s.step_bound(1.0 / 30.0);
        let main = &s.vis_frames()[0];
        let want: Vec<u32> = main.vis.surfaces.iter().zip(&main.vis.surface_lists).filter(|(_, &l)| l == 2).map(|(&(n, _, _), _)| n).rev().collect();
        assert_eq!(s.blended_order().unwrap(), want);
    }
    println!("{blended} non-occluding pieces, {drawn_sprites} sprites in the main views");
    assert!(blended > 0 && drawn_sprites > 0);
}

/// Port-only (frames drawn between simulation steps): running along a wall at 144 frames a second, every frame draws
/// the level surfaces the walk of its own camera finds (the eye blended between steps), not those of the step's
/// camera, which left holes at the side of the picture next to the wall. The game's own pass (what counts as
/// rendered) stays the step's.
#[test]
fn a_frame_between_steps_draws_what_its_own_camera_sees() {
    let Some(g) = std::env::var_os("DEUSEX_DIR").map(PathBuf::from) else { return };
    let mut s = Session::open(&g, "DX").unwrap();
    s.exec("StartNewGame 01_NYC_UNATCOIsland");
    for _ in 0..5 {
        s.step_bound(1.0 / 60.0);
    }
    // run ahead until a wall stops the player (the first one from the start, ahead of the statue's dock)
    let mut last = s.player_location();
    let mut still = 0;
    for _ in 0..400 {
        s.step(&dx_play::Input { forward: 1.0, run: true, ..Default::default() }, 1.0 / 60.0);
        let p = s.player_location();
        still = if ((p[0] - last[0]).powi(2) + (p[1] - last[1]).powi(2)).sqrt() < 0.5 { still + 1 } else { 0 };
        last = p;
        if still > 10 {
            break;
        }
    }
    assert!(still > 10, "no wall ahead of the start");
    // the wall on the left, then run along it pressing into it (W + A), frames at 144 a second
    s.step(&dx_play::Input { yaw: -16384, ..Default::default() }, 1.0 / 60.0);
    let (w, a) = (dx_input::key_code("W").unwrap(), dx_input::key_code("A").unwrap());
    s.input.key(w, true);
    s.input.key(a, true);
    let level_surfs = s.view.model.surfs.len();
    let (mut between, mut moved) = (0, 0);
    let start = s.player_location();
    for frame in 0..288 {
        s.advance(1.0 / 144.0);
        let (cam, solid) = s.frame_solid_nodes((800, 600));
        let solid: std::collections::HashSet<u32> = solid.expect("a walk of this level").into_iter().collect();
        let (_, frames) = s.compute_visibility(&cam, 800, 600);
        let model = s.vm.world_model.clone().expect("the level model");
        let seen: std::collections::HashSet<u32> = frames[0]
            .vis
            .surfaces
            .iter()
            .map(|&(n, _, _)| n)
            .filter(|&n| model.nodes.get(n as usize).is_some_and(|nd| nd.i_surf >= 0 && (nd.i_surf as usize) < level_surfs))
            .collect();
        let missing: Vec<&u32> = seen.difference(&solid).collect();
        assert!(missing.is_empty(), "frame {frame}: {} level nodes seen from the drawn camera are not drawn: {missing:?}", missing.len());
        assert_eq!(seen.len(), solid.len(), "frame {frame}: nodes drawn that its camera does not see");
        if s.clock.alpha > 0.05 && s.clock.alpha < 0.95 {
            between += 1;
        }
        moved = frame;
    }
    s.input.key(w, false);
    s.input.key(a, false);
    let p = s.player_location();
    let run = ((p[0] - start[0]).powi(2) + (p[1] - start[1]).powi(2)).sqrt();
    assert!(run > 300.0, "the player did not run along the wall ({run} units in {moved} frames)");
    assert!(between > 100, "too few frames between steps ({between})");
}

/// A frame walk (`Session::frame_walk`: the step pass's actor candidates, mesh boxes and brush tracker kept) finds
/// exactly what a full pass from the same camera finds, in every frame (sky and mirrors too): surfaces and their lists,
/// sprites and their order, zones, lights. Cameras moved and turned a little from the step's, as between steps.
#[test]
fn a_frame_walk_finds_what_a_full_pass_finds() {
    let (mut checked, mut t_frame, mut t_full) = (0, 0.0, 0.0);
    for map in ["01_NYC_UNATCOIsland", "06_HongKong_WanChai_Market", "10_Paris_Chateau", "14_OceanLab_Lab", "15_Area51_Page"] {
        let Some(mut s) = open(map) else { return };
        let (w, h) = (1280, 720);
        s.frame_solid_nodes((w as u32, h as u32));
        s.step_bound(1.0 / 60.0);
        let base = s.camera();
        for k in 0..16 {
            let mut cam = base;
            cam.yaw = cam.yaw.wrapping_add(k * 4096 + 300);
            cam.pos[0] += (k % 3) as f32 * 4.0 - 4.0;
            cam.pos[1] += (k % 5) as f32 * 2.0 - 4.0;
            let t = std::time::Instant::now();
            let frame = s.frame_walk(&cam, w, h).expect("a camera other than the step's gets a frame walk");
            t_frame += t.elapsed().as_secs_f64();
            let t = std::time::Instant::now();
            let (_, full) = s.compute_visibility(&cam, w, h);
            t_full += t.elapsed().as_secs_f64();
            assert_eq!(frame.len(), full.len(), "{map} camera {k}: frame count");
            for (i, (a, b)) in frame.iter().zip(&full).enumerate() {
                // (leaf lights compared sorted: a hash map)
                let shown = |v: &dx_vis::walk::Visibility| {
                    let mut v = v.clone();
                    let leaves: std::collections::BTreeMap<i32, Vec<u32>> = std::mem::take(&mut v.leaf_lights).into_iter().collect();
                    format!("{v:?} {leaves:?}")
                };
                assert_eq!(shown(&a.vis), shown(&b.vis), "{map} camera {k} frame {i}: what the walk found");
                assert_eq!(format!("{:?}", a.sprites), format!("{:?}", b.sprites), "{map} camera {k} frame {i}: sprites");
                assert_eq!(format!("{:?}", a.lights), format!("{:?}", b.lights), "{map} camera {k} frame {i}: lights");
                assert_eq!(a.parent, b.parent);
            }
            checked += 1;
        }
    }
    if checked > 0 {
        eprintln!("{checked} cameras: frame walk {:.3} ms, full pass {:.3} ms", t_frame * 1000.0 / checked as f64, t_full * 1000.0 / checked as f64);
    }
}

