//! Level changes: the travel requests of the scripts, what the engine does with the level being left (its state kept
//! for a return visit), and the mission number.

use crate::{mission_of_map, Session};
use dx_soft::MapView;
use ue_vm::level::LoadIssue;
use ue_vm::Value;

impl Session {
    /// Carries out a level change: the next map is loaded, the player (and what it carries) goes along.
    pub(crate) fn handle_travel(&mut self, req: ue_vm::travel::TravelRequest) {
        // `?loadgame=N`: a saved game instead of a map
        if let Some(n) = req.url.split('?').skip(1).find_map(|o| o.strip_prefix("loadgame=")).and_then(|n| n.trim().parse::<i32>().ok()) {
            if let Err(e) = self.load_game(n) {
                self.issues.push(LoadIssue { actor: self.player, class: "load".into(), event: "LoadGame".into(), error: e });
            }
            return;
        }
        let Some((map, portal)) = req.map_and_portal() else {
            self.issues.push(LoadIssue { actor: self.player, class: "travel".into(), event: "Travel".into(), error: format!("cannot use the URL {:?}", req.url) });
            return;
        };
        let Some(path) = self.find_map_file(&map) else {
            self.issues.push(LoadIssue { actor: self.player, class: "travel".into(), event: "Travel".into(), error: format!("no map {map}") });
            return;
        };
        let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or(&map).to_string();
        let result = (|| -> Result<(), String> {
            let pi = self.vm.reg.add_package(&path, &stem).map_err(|e| e.to_string())?;
            let view = MapView::open(&self.game, &stem)?;
            let class = self.vm.class_of(self.player).map(|c| self.vm.reg.class(c).path.rsplit('.').next().unwrap_or("JCDentonMale").to_string()).unwrap_or_else(|| "JCDentonMale".into());
            let kept = self.leave_level(&req.url, &stem);
            let revisited = kept.is_some();
            // `FURL(Base, URL, TRAVEL_Relative)`: the current URL's options stay, the travel URL's are added (a key
            // already there takes the new value)
            for o in req.url.split('#').next().unwrap_or("").split('?').skip(1).chain(req.url.split_once('#').map(|(_, p)| p).unwrap_or("").split('?').skip(1)) {
                if let Some((k, v)) = o.split_once('=') {
                    let k = k.trim().to_string();
                    self.vm.url_options.retain(|(ok, _)| !ok.eq_ignore_ascii_case(&k));
                    self.vm.url_options.push((k, v.trim().to_string()));
                }
            }

            let (pawn, load) = match kept {
                Some(snap) => self.vm.revisit_level(self.player, pi, &snap, &portal, &class, req.items),
                None => self.vm.travel_level(self.player, pi, &portal, &class, req.items),
            }
            .map_err(|e| e.to_string())?;
            self.view = view;
            self.map_pkg = pi;
            self.shade_filled_faces();
            self.forget_level();
            self.player = pawn;
            self.pitch = 0;
            self.issues.extend(load.issues);
            self.map_name = stem.clone();
            // `XLevel->URL`: the map and portal as the travel URL wrote them
            let head = req.url.trim().split('?').next().unwrap_or("");
            let (m, portal) = head.split_once('#').unwrap_or((head, ""));
            // a kept level is browsed as its file (`Browse`: `<Save>\Current\<map>.dxs`)
            self.vm.url_map = if revisited { format!("..\\Save\\Current\\{}.dxs", m.trim().trim_end_matches(".dx").trim_end_matches(".DX")) } else { m.trim().to_string() };
            self.vm.url_portal = portal.to_string();
            self.map_changed = true;
            // where a run was when it ended (the Windows log of a game started without a console)
            eprintln!("level {} ({}{})", self.map_name, req.url.trim(), if revisited { ", kept" } else { "" });
        self.vm.ui_after_browse(self.player);
            Ok(())
        })();
        if let Err(e) = result {
            eprintln!("travel failed: {e}");
            self.issues.push(LoadIssue { actor: self.player, class: "travel".into(), event: "Travel".into(), error: e });
            return;
        }
        if let Some(mut a) = self.audio.take() {
            a.level_changed(&mut self.vm);
            self.audio = Some(a);
        }
    }

    /// What `DDeusExGameEngine::Browse` (DeusEx.dll 10010b90) does with the level being left for map `next` (`url`
    /// the travel URL): within one mission the level is kept (`PruneTravelActors`, `SaveCurrentLevel(-2)`), and a map
    /// of it kept before is returned to be entered as it was left. A map whose name does not start with a mission
    /// number, `?loadonly`, another mission or a player starting a new game (`bStartingNewGame`, then cleared) forget
    /// every kept level instead (`DeleteSaveGameFiles`).
    pub(crate) fn leave_level(&mut self, url: &str, next: &str) -> Option<ue_vm::save::Snapshot> {
        let current = self.mission_number();
        let next_mission = mission_of_map(next);
        let loadonly = url.split('?').skip(1).any(|o| o.eq_ignore_ascii_case("loadonly"));
        if next_mission.is_none() || loadonly {
            self.current_levels.clear();
            return None;
        }
        let new_game = matches!(self.vm.get_prop(self.player, "bStartingNewGame", 0), Ok(Value::Bool(true)));
        if next_mission != current || new_game {
            self.current_levels.clear();
            if new_game {
                let _ = self.vm.set_prop(self.player, "bStartingNewGame", 0, Value::Bool(false));
            }
            return None;
        }
        let pruned = self.vm.prune_travel_actors(self.player);
        match self.vm.make_snapshot_excluding(&self.map_name, self.player, &pruned) {
            Ok(snap) => {
                self.current_levels.insert(self.map_name.to_lowercase(), snap);
            }
            Err(e) => self.issues.push(LoadIssue { actor: self.player, class: "travel".into(), event: "SaveCurrentLevel".into(), error: e.to_string() }),
        }
        self.current_levels.get(&next.to_lowercase()).cloned()
    }

    /// Forgets what was worked out for the level just left (a travel, a loaded game). These caches are keyed by
    /// export number or object reference of the map package, or hold actors: kept across a level change they would
    /// lend the new level the old one's data (after Training, a brush of the combat map got the polygons of the
    /// Training door with the same export number and stood as a door at the pistol range).
    pub(crate) fn forget_level(&mut self) {
        self.world_lighting = None;
        self.world_light = None;
        self.brush_polys.clear();
        self.brush_tracker = None;
        self.surface_details.clear();
        self.vis_cache = None;
        self.vis_flags = None;
        self.anim_surfs = None;
        self.anim_frames.clear();
    }

    /// `DDeusExGameEngine::GetCurrentMissionNumber` (DeusEx.dll 10011ed0): the level's `DeusExLevelInfo.missionNumber`.
    pub(crate) fn mission_number(&mut self) -> Option<i32> {
        let c = self.vm.reg.class_by_name("DeusExLevelInfo")?;
        let info = self.vm.live_actors().into_iter().find(|&a| self.vm.class_of(a).map(|k| self.vm.is_a(k, c)).unwrap_or(false))?;
        self.vm.get_prop(info, "missionNumber", 0).ok().and_then(|v| v.as_i32())
    }

    /// True once after a level change: a renderer must then be given the new map (`reload_vk_world`).
    pub fn take_map_changed(&mut self) -> bool {
        std::mem::take(&mut self.map_changed)
    }

    /// Gives the Vulkan renderer the map the session changed to.
    /// The map's lights for its lightmaps, with fine lighting when the picture options ask for it.
    pub(crate) fn map_lighting(&mut self) -> dx_light::MapLighting {
        let mut lighting = dx_light::collect(&mut self.vm.reg, self.map_pkg, &self.view.model);
        lighting.fine = self.quality().fine_lighting;
        lighting
    }

    pub fn reload_vk_world(&mut self, r: &mut dx_vk::renderer::Renderer) -> Result<(), String> {
        let lighting = self.map_lighting();
        r.replace_world(&mut self.view, Some(&lighting)).map_err(|e| e.to_string())?;
        r.world.use_lightmaps = self.lightmaps && r.world.lightmap_info.is_some();
        r.world.time = self.level_time();
        r.time = self.viewport_time();
        r.ui.flash = self.screen_flash();
        Ok(())
    }
}
