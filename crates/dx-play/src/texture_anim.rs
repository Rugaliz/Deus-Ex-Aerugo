//! Texture animation (`UTexture::Get` on the viewport clock): the frame each `AnimNext` chain of a drawn surface shows,
//! advanced once per engine frame.

use crate::Session;

impl Session {
    /// `UTexture::Get` for what was drawn this engine frame, on the viewport clock: the textures of the surfaces on
    /// the frames' draw lists and of the drawn sprites (or the viewer's `Sprite` override). Animated surface textures
    /// remember the chain index they show for the renderer (`anim_frames`).
    pub(crate) fn update_texture_animation(&mut self, drawn: &[u32]) {
        let now = self.viewport_time();
        if self.anim_surfs.as_ref().map(|(m, _)| *m != self.map_pkg).unwrap_or(true) {
            let mut table = std::collections::HashMap::new();
            for (i, surf) in self.view.model.surfs.iter().enumerate() {
                let raw = surf.texture;
                if raw == 0 {
                    continue;
                }
                let Some(path) = self.vm.reg.ref_path(self.map_pkg, raw) else { continue };
                let id = self.vm.reg.obj_id(&path).0;
                if self.vm.texture_anim_next(id) == 0 {
                    continue;
                }
                if let Some(key) = self.view.texture_key(raw) {
                    table.insert(i, (key, id));
                }
            }
            self.anim_surfs = Some((self.map_pkg, table));
            self.anim_frames.clear();
        }
        let surfs: std::collections::HashSet<usize> = match &self.vis_cache {
            Some((_, frames)) => frames
                .iter()
                .flat_map(|fv| fv.vis.surfaces.iter().map(|&(node, _, _)| node))
                .filter_map(|node| self.view.model.nodes.get(node as usize).map(|n| n.i_surf))
                .filter(|&s| s >= 0)
                .map(|s| s as usize)
                .collect(),
            None => Default::default(),
        };
        let mut heads: Vec<((String, usize), u32)> = Vec::new();
        if let Some((_, table)) = &self.anim_surfs {
            for s in surfs {
                if let Some(e) = table.get(&s) {
                    if !heads.iter().any(|h| h.1 == e.1) {
                        heads.push(e.clone());
                    }
                }
            }
        }
        for (key, id) in heads {
            let cur = self.vm.texture_get(id, now);
            let mut index = 0;
            let mut t = id;
            while t != cur && index < 256 {
                t = self.vm.texture_anim_next(t);
                index += 1;
                if t == 0 || t == id {
                    index = 0;
                    break;
                }
            }
            self.anim_frames.insert(key, index);
        }
        // drawn sprites (the viewer's `Sprite` stands in for their texture)
        let viewer_sprite = {
            let v = self.vm.viewport_actor();
            if v != 0 { self.vm.op(v, "Sprite") } else { 0 }
        };
        for &a in drawn {
            // a drawn mesh: every material texture (`DrawLodMesh` gets each one)
            if self.vm.u8p(a, "DrawType") == 2 {
                for (tex, _) in self.vm.mesh_skin_textures(a) {
                    if tex != 0 && self.vm.texture_anim_next(tex) != 0 {
                        self.vm.texture_get(tex, now);
                    }
                }
                continue;
            }
            if self.vm.u8p(a, "DrawType") != 1 {
                continue;
            }
            let tex = if viewer_sprite != 0 { viewer_sprite } else { self.vm.op(a, "Texture") };
            self.vm.texture_get(tex, now);
        }
    }

    /// The chain index each animated surface texture showed in the last engine frame (tests and tools).
    pub fn anim_frames(&self) -> &std::collections::HashMap<(String, usize), usize> {
        &self.anim_frames
    }

    /// The surfaces of the map whose texture heads an animation chain (tests and tools; filled by the first frame).
    pub fn animated_surfaces(&self) -> Vec<usize> {
        self.anim_surfs.as_ref().map(|(_, t)| t.keys().copied().collect()).unwrap_or_default()
    }
}
