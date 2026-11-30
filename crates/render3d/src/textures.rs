//! Material textures for the 3D view: each material's image as one square
//! layer of a texture array (with its mipmaps), so the GPU memory they take
//! is bounded ([`LAYER_SIZE`], [`MAX_LAYERS`]). A material without a
//! texture shows its appearance color instead.
//!
//! StructureCraft has no textured materials yet: a [`TextureSet`] is always
//! empty, and the renderer binds an empty texture array, so the textures
//! style shows the appearance colors and surface patterns.

/// Side of a layer, pixels.
pub const LAYER_SIZE: u32 = 512;
/// Most textures a view holds at once.
pub const MAX_LAYERS: usize = 16;

/// How an image is laid on a material's surfaces in the textures style: one
/// repeat covers `width` × `height` meters, moved by `offset` and turned by
/// `rotation_deg` in the face's plane coordinates (see [`Self::map`]).
#[derive(Debug, Clone, PartialEq)]
pub struct TextureLayout {
    pub width: f64,
    pub height: f64,
    /// Where a repeat starts, meters along the face's plane axes.
    pub offset: [f64; 2],
    pub rotation_deg: f64,
}

impl TextureLayout {
    /// Texture coordinates (in repeats, `v` up the image) of a point with
    /// plane coordinates `uv` in meters: moved by the offset, turned by the
    /// rotation and scaled by the size.
    pub fn map(&self, uv: [f64; 2]) -> [f64; 2] {
        let (x, y) = (uv[0] - self.offset[0], uv[1] - self.offset[1]);
        let (s, c) = (-self.rotation_deg).to_radians().sin_cos();
        let (x, y) = (x * c - y * s, x * s + y * c);
        let w = if self.width.abs() > 1e-9 {
            self.width
        } else {
            1.0
        };
        let h = if self.height.abs() > 1e-9 {
            self.height
        } else {
            1.0
        };
        [x / w, y / h]
    }
}

/// The textures of the model's materials, ready to upload.
#[derive(Debug, Clone, Default)]
pub struct TextureSet {
    /// Each layer's mip levels, RGBA (sRGB), the first `LAYER_SIZE` square.
    layers: Vec<Vec<Vec<u8>>>,
    /// Per material name: its layer and how its texture is laid out.
    materials: std::collections::HashMap<String, (u32, TextureLayout)>,
    /// Changes whenever the layers do (the renderer uploads them again).
    generation: u64,
}

impl TextureSet {
    /// An empty set: every material shows its appearance color.
    pub fn new() -> Self {
        Self::default()
    }

    /// The layer of material `name`'s texture and its layout.
    pub fn of(&self, name: &str) -> Option<(u32, &TextureLayout)> {
        self.materials.get(name).map(|(i, t)| (*i, t))
    }

    /// How many layers there are.
    pub fn len(&self) -> usize {
        self.layers.len()
    }

    pub fn is_empty(&self) -> bool {
        self.layers.is_empty()
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Mip level `level` of each layer, in layer order.
    pub(crate) fn level(&self, level: usize) -> impl Iterator<Item = &[u8]> {
        self.layers
            .iter()
            .map(move |l| l.get(level).map_or(&[][..], Vec::as_slice))
    }
}

/// Mip levels of a layer: [`LAYER_SIZE`] down to 1 pixel.
pub(crate) fn mip_count() -> u32 {
    LAYER_SIZE.ilog2() + 1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_set_has_no_layers() {
        let set = TextureSet::new();
        assert!(set.is_empty() && set.of("steel").is_none());
        assert_eq!(set.level(0).count(), 0);
        assert_eq!(mip_count(), 10);
    }

    #[test]
    fn layouts_map_meters_to_repeats() {
        let t = TextureLayout {
            width: 0.5,
            height: 2.0,
            offset: [1.0, 0.0],
            rotation_deg: 0.0,
        };
        assert_eq!(t.map([2.0, 1.0]), [2.0, 0.5]);
        let turned = TextureLayout {
            width: 1.0,
            height: 1.0,
            offset: [0.0, 0.0],
            rotation_deg: 90.0,
        };
        let [x, y] = turned.map([1.0, 0.0]);
        assert!(x.abs() < 1e-12 && (y + 1.0).abs() < 1e-12, "{x} {y}");
    }
}
