//! How long decals stay (`Session::max_decals`, `AerugoSettings.MaxDecals`): the newest that many stay out of sight,
//! older ones go as `DeusExDecal.Timer` lets them. Set `DEUSEX_DIR` to the game folder.

use dx_play::{Input, Session};
use std::path::PathBuf;
use ue_vm::Value;

const DT: f32 = 1.0 / 30.0;

/// 30 scorch marks on the park path of Liberty Island, in view and seen for a few frames, then the player goes
/// elsewhere for 40 s; the decals left, oldest first.
/// Returns the decals spawned, those left, and how many `DeusExDecal`s are left in all (the AI may fight meanwhile
/// and leave its own).
fn decals_left_after_looking_away(max_decals: usize) -> Option<(Vec<u32>, Vec<u32>, usize)> {
    let g = PathBuf::from(std::env::var_os("DEUSEX_DIR")?);
    let mut s = Session::open(&g, "01_NYC_UNATCOIsland").unwrap();
    s.max_decals = max_decals;
    let p = s.player;
    s.teleport([-1600.0, 5704.0, -80.0], 0.0);
    for _ in 0..3 {
        s.step(&Input::default(), DT);
    }
    let loc = s.vm.location(p);
    let c = s.vm.reg.class_by_name("ScorchMark").unwrap();
    let cls = Value::Obj(s.vm.reg.obj_id(&s.vm.reg.class(c).path.clone()).0);
    let mut spawned = Vec::new();
    for i in 0..30 {
        let at = [loc[0] + 150.0 + 40.0 * i as f32, loc[1], loc[2]];
        if let Ok(Value::Obj(d)) = s.vm.call_by_name(p, "Spawn", vec![cls.clone(), Value::Obj(0), Value::Name(0), Value::Vector(at), Value::Rotator([16384, 0, 0])]) {
            if d != 0 && s.vm.decals.contains_key(&d) {
                spawned.push(d);
            }
        }
        // one a frame, so their order is known
        s.step(&Input::default(), DT);
        let cam = s.render_camera();
        s.mark_rendered(&cam);
    }
    assert_eq!(spawned.len(), 30, "the scorch marks attach");
    for _ in 0..60 {
        s.step(&Input::default(), DT);
        let cam = s.render_camera();
        s.mark_rendered(&cam);
    }
    // far away, on the pier (the decals out of sight; looking the other way is not enough here: the port counts a
    // decal seen when its surface's node is drawn, and the path's floor reaches past the camera)
    s.teleport([-4666.0, 10355.0, -240.0], 0.0);
    for _ in 0..(40.0 / DT) as usize {
        s.step(&Input::default(), DT);
        let cam = s.render_camera();
        s.mark_rendered(&cam);
    }
    let left = spawned.iter().copied().filter(|d| s.vm.is_live(*d) && s.vm.decals.contains_key(d)).collect();
    let dc = s.vm.reg.class_by_name("DeusExDecal").unwrap();
    let all = s.vm.decals.keys().filter(|&&d| s.vm.class_of(d).is_some_and(|c| s.vm.is_a(c, dc))).count();
    Some((spawned, left, all))
}

#[test]
fn unseen_decals_go_as_in_the_original() {
    let Some((_, left, _)) = decals_left_after_looking_away(0) else { return };
    assert!(left.is_empty(), "{} decals out of sight for 40 s are still there", left.len());
}

#[test]
fn the_newest_decals_stay_out_of_sight() {
    let Some((spawned, left, all)) = decals_left_after_looking_away(10) else { return };
    assert!(!left.is_empty(), "some of the newest stay");
    assert_eq!(left, spawned[spawned.len() - left.len()..], "the newest stay, the oldest go");
    assert!(all >= 10, "ten decals or more are left: {all}");
}

/// Issue #3: with the renderer's ray-traced shadows in effect, the characters' blob shadows (`Shadow` decals) are not
/// drawn in the main view; other decals are, and without ray tracing the blobs are too. The decals stay in the world.
#[test]
fn blob_shadows_give_way_to_ray_traced_ones() {
    let Some(g) = std::env::var_os("DEUSEX_DIR").map(PathBuf::from) else { return };
    let mut s = Session::open(&g, "01_NYC_UNATCOIsland").unwrap();
    for _ in 0..10 {
        s.step(&Input::default(), DT);
    }
    let shadow = s.vm.reg.class_by_name("Shadow").unwrap();
    let blobs = s.vm.decals.keys().filter(|&&d| s.vm.class_of(d).is_some_and(|c| s.vm.is_a(c, shadow))).count();
    assert!(blobs > 0, "no blob shadows to test with");
    let decal_draws = |s: &mut Session| {
        let cam = s.render_camera();
        s.actor_draws(&cam).iter().filter(|d| d.decal.is_some()).count()
    };
    let without = decal_draws(&mut s);
    s.vk_quality = Some(dx_vk::Quality { rt_shadows: true, ..dx_vk::Quality::ORIGINAL });
    let with = decal_draws(&mut s);
    assert_eq!(without - with, blobs, "{without} decals drawn without ray tracing, {with} with it");
    // a device without ray tracing keeps them (the option asked for, not in effect)
    s.vk_quality = Some(dx_vk::Quality::ORIGINAL);
    assert_eq!(decal_draws(&mut s), without);
    let left = s.vm.decals.keys().filter(|&&d| s.vm.class_of(d).is_some_and(|c| s.vm.is_a(c, shadow))).count();
    assert_eq!(left, blobs);
}

/// The door of the office block's corridor on Liberty Island (a `DeusExMover` at 3096,-1072,-112 at the map's start)
/// with the moving-brush tracker made (a few steps).
fn island_door() -> Option<(Session, u32)> {
    let g = PathBuf::from(std::env::var_os("DEUSEX_DIR")?);
    let mut s = Session::open(&g, "01_NYC_UNATCOIsland").unwrap();
    for _ in 0..3 {
        s.step(&Input::default(), DT);
    }
    let mover = s.vm.reg.class_by_name("DeusExMover").unwrap();
    let door = s.vm.live_actors().into_iter().find(|&a| s.vm.class_of(a).is_some_and(|c| s.vm.is_a(c, mover)) && {
        let l = s.vm.location(a);
        (l[0] - 3096.0).abs() < 1.0 && (l[1] + 1072.0).abs() < 1.0 && (l[2] + 112.0).abs() < 1.0
    })?;
    Some((s, door))
}

fn spawn(s: &mut Session, class: &str, owner: u32, at: [f32; 3], rot: [i32; 3]) -> u32 {
    let c = s.vm.reg.class_by_name(class).unwrap();
    let cls = Value::Obj(s.vm.reg.obj_id(&s.vm.reg.class(c).path.clone()).0);
    match s.vm.call_by_name(s.player, "Spawn", vec![cls, Value::Obj(owner), Value::Name(0), Value::Vector(at), Value::Rotator(rot)]).unwrap() {
        Value::Obj(o) => o,
        v => panic!("{v:?}"),
    }
}

/// A decal on a door, as the original's `AttachDecal` does it: based on its owner (a bullet hole spawned by the door it
/// hit), and drawn where the door is now (the piece moves as the door moves).
#[test]
fn a_decal_on_a_door_goes_with_the_door() {
    let Some((mut s, door)) = island_door() else { return };
    let hole = spawn(&mut s, "BulletHole", door, [3100.0, -1030.0, -170.0], [0, 0, 0]);
    let place = s.vm.decals.get(&hole).expect("attached").clone();
    assert_eq!(place.surfs[0].mover, door, "on the door's own surface");
    assert_eq!(s.vm.get_prop(hole, "Base", 0).ok(), Some(Value::Obj(door)), "based on its owner, the door");
    let centre = |s: &mut Session| {
        let pieces = s.vm.decal_pieces(hole);
        let pts: Vec<[f32; 3]> = pieces.iter().flatten().map(|(p, _)| *p).collect();
        assert!(!pts.is_empty(), "drawn");
        [0, 1, 2].map(|k| pts.iter().map(|p| p[k]).sum::<f32>() / pts.len() as f32)
    };
    let before = centre(&mut s);
    // the door slides 12 units along itself: the hole with it
    let at = s.vm.location(door);
    s.vm.call_by_name(door, "SetLocation", vec![Value::Vector([at[0], at[1] + 12.0, at[2]])]).unwrap();
    s.step(&Input::default(), DT);
    let after = centre(&mut s);
    assert!((after[1] - before[1] - 12.0).abs() < 0.5 && (after[0] - before[0]).abs() < 0.5, "{before:?} -> {after:?}");
}

/// A LAM going off on a door: its scorch lies on the door and, folded, on the frame and the wall around it. The door
/// blown up takes the whole scorch with it (an Aerugo repair: the original left the frame's and wall's pieces, a ring
/// around an empty doorway, kept for good by Kept Decals); the burn marks on the floor stay.
#[test]
fn a_door_blown_up_takes_its_scorch_with_it() {
    let Some((mut s, door)) = island_door() else { return };
    let before: std::collections::HashSet<u32> = s.vm.decals.keys().copied().collect();
    let player = s.player;
    let lam = spawn(&mut s, "LAM", player, [3100.0, -1030.0, -193.0], [0, 0, 0]);
    s.vm.send_event(lam, "Explode", vec![Value::Vector([3097.0, -1030.0, -193.0]), Value::Vector([1.0, 0.0, 0.0])]).unwrap();
    let scorch_class = s.vm.reg.class_by_name("ScorchMark").unwrap();
    let scorch = s.vm.decals.keys().copied().find(|d| !before.contains(d) && s.vm.class_of(*d) == Some(scorch_class)).expect("a scorch");
    let surfs = &s.vm.decals[&scorch].surfs;
    assert!(surfs.iter().any(|e| e.mover == door) && surfs.iter().any(|e| e.mover == 0), "on the door and folded around it: {:?}", surfs.iter().map(|e| (e.surf, e.mover)).collect::<Vec<_>>());
    for _ in 0..40 {
        s.step(&Input::default(), DT);
    }
    assert_eq!(s.vm.get_prop(door, "bDestroyed", 0).ok(), Some(Value::Bool(true)), "the door is blown up");
    assert!(!s.vm.is_live(scorch) && !s.vm.decals.contains_key(&scorch), "the scorch went with the door");
    let left: Vec<u32> = s.vm.decals.keys().copied().filter(|d| !before.contains(d)).collect();
    assert!(!left.is_empty(), "the explosion's other marks stay");
    // marks the blast put on the door after it was blown (the tracker follows a mover once a frame) are drawn where
    // the door is now, 20000 units up: nothing of the door's is drawn in the doorway
    for d in &left {
        for e in s.vm.decals[d].surfs.iter().filter(|e| e.mover == door) {
            assert!(s.vm.decal_entry_verts(e).iter().all(|v| v[2] > 10_000.0), "a piece of the door's left in the doorway");
        }
    }
}
