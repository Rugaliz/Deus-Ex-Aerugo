//! Meshes as the renderers load them: the geometry and the mesh's own textures.

use ue_assets::mesh::LodMesh;

/// A mesh loaded for drawing actors: the geometry and the mesh's own textures (character skins come from the actor).
pub struct MeshData {
    /// Shared (`Arc`): the Vulkan renderer keeps it without a copy, on its own thread if it has one.
    pub lod: std::sync::Arc<LodMesh>,
    /// A plain `Mesh` (no level-of-detail data; `lod` is converted from it, `lod.mesh` holds it as loaded): the engine
    /// draws it with `DrawMesh`, not `DrawLodMesh`.
    pub plain: bool,
    pub own_textures: Vec<Option<std::rc::Rc<crate::Tex>>>,
    /// Object paths of the mesh's own texture slots (`None` when unresolved), for renderers that load textures themselves.
    pub own_texture_paths: Vec<Option<String>>,
}
