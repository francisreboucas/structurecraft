//! How surfaces show: the fill patterns laid on faces, the visual styles a
//! view draws the model in, and the shading of faces and cast shadows.

/// Fill pattern drawn on surfaces (elevations) or cuts (plans, sections).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Pattern {
    #[default]
    None,
    Solid,
    /// Lines at 45°.
    Diagonal,
    /// Lines at 135°.
    DiagonalBack,
    /// Both diagonals.
    Crosshatch,
    Horizontal,
    Vertical,
    Grid,
    /// Running bond courses.
    Brick,
    /// Scattered dots and small triangles.
    Concrete,
    /// Fine dots.
    Sand,
    /// Zig-zag batt insulation.
    Insulation,
    /// Earth: blocks of short strokes, alternately at 45° and 135° (a weave).
    Earth,
}

impl Pattern {
    /// The patterns, in the order the renderer's shader numbers them.
    pub const ALL: [Pattern; 13] = [
        Pattern::None,
        Pattern::Solid,
        Pattern::Diagonal,
        Pattern::DiagonalBack,
        Pattern::Crosshatch,
        Pattern::Horizontal,
        Pattern::Vertical,
        Pattern::Grid,
        Pattern::Brick,
        Pattern::Concrete,
        Pattern::Sand,
        Pattern::Insulation,
        Pattern::Earth,
    ];
}

/// A pattern over an optional background pattern, each with its color.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PatternFill {
    pub foreground: Pattern,
    pub foreground_color: [u8; 3],
    pub background: Pattern,
    pub background_color: [u8; 3],
}

impl Default for PatternFill {
    fn default() -> Self {
        Self {
            foreground: Pattern::None,
            foreground_color: [0, 0, 0],
            background: Pattern::None,
            background_color: [255, 255, 255],
        }
    }
}

impl PatternFill {
    pub fn lines(pattern: Pattern) -> Self {
        Self {
            foreground: pattern,
            ..Self::default()
        }
    }

    pub fn is_empty(&self) -> bool {
        self.foreground == Pattern::None && self.background == Pattern::None
    }
}

/// How a view shades faces and casts shadows in the styles that show more
/// than white faces (shaded, consistent colors, textures). The defaults are
/// the look of [`VisualStyle::shaded_grey`] and [`VisualStyle::SHADED_SHADOW`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShadingSettings {
    /// The light of a face turned away from the light, as displayed:
    /// [`ShadingSettings::MIN_AMBIENT`] (dark grey) to 1 (as bright as a
    /// face square to the light: no shading).
    pub ambient: f64,
    /// How dark cast shadows are: 0 (no visible shadow) to 1 (black).
    /// In the shaded style a shadow's grey is `1 - shadow` (never lighter
    /// than the face it falls on); the ground's and the other styles'
    /// shadows grow from none to black with it, their defaults at the default.
    pub shadow: f64,
}

impl Default for ShadingSettings {
    fn default() -> Self {
        ShadingSettings {
            ambient: Self::DEFAULT_AMBIENT,
            shadow: Self::DEFAULT_SHADOW,
        }
    }
}

impl ShadingSettings {
    pub const MIN_AMBIENT: f64 = 0.3;
    pub const MAX_AMBIENT: f64 = 1.0;
    pub const DEFAULT_AMBIENT: f64 = VisualStyle::SHADED_AMBIENT;
    pub const MIN_SHADOW: f64 = 0.0;
    pub const MAX_SHADOW: f64 = 1.0;
    /// The intensity whose shaded shadow is [`VisualStyle::SHADED_SHADOW`].
    pub const DEFAULT_SHADOW: f64 = 1.0 - VisualStyle::SHADED_SHADOW;

    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// Both values are numbers within their ranges.
    pub fn is_valid(&self) -> bool {
        (Self::MIN_AMBIENT..=Self::MAX_AMBIENT).contains(&self.ambient)
            && (Self::MIN_SHADOW..=Self::MAX_SHADOW).contains(&self.shadow)
    }

    /// Bring the values into range (the defaults when not numbers);
    /// returns how many it fixed.
    pub fn repair(&mut self) -> usize {
        fn fix(v: &mut f64, lo: f64, hi: f64, default: f64) -> usize {
            let fixed = if v.is_finite() {
                v.clamp(lo, hi)
            } else {
                default
            };
            usize::from(std::mem::replace(v, fixed) != fixed)
        }
        fix(
            &mut self.ambient,
            Self::MIN_AMBIENT,
            Self::MAX_AMBIENT,
            Self::DEFAULT_AMBIENT,
        ) + fix(
            &mut self.shadow,
            Self::MIN_SHADOW,
            Self::MAX_SHADOW,
            Self::DEFAULT_SHADOW,
        )
    }

    /// The values brought into range (see [`Self::repair`]).
    pub fn clamped(mut self) -> Self {
        self.repair();
        self
    }

    /// The shaded style's grey, as displayed (0 black, 1 white), of a face
    /// whose unit normal has the cosine `cos` with the direction towards the
    /// light: white square to it, [`Self::ambient`] edge-on or turned away;
    /// not a number reads as turned away.
    pub fn grey(&self, cos: f64) -> f64 {
        let ambient = self.clamped().ambient;
        let cos = if cos.is_nan() {
            0.0
        } else {
            cos.clamp(0.0, 1.0)
        };
        ambient + (1.0 - ambient) * cos
    }

    /// The grey of a cast shadow in the shaded style on a face whose grey
    /// is `lit`: `1 - shadow`, never lighter than the face.
    pub fn shadow_grey(&self, lit: f64) -> f64 {
        lit.min(1.0 - self.clamped().shadow)
    }

    /// A shadow's darkening (0 none, 1 black) that grows with
    /// [`Self::shadow`] from none to black and is `at_default` at the
    /// default intensity (`at_default` between 0 and 1, exclusive): for
    /// the shadows whose darkness is not the shaded style's grey (the
    /// ground's, the unlit styles').
    pub fn darkening(&self, at_default: f64) -> f64 {
        let s = self.clamped().shadow;
        if s <= 0.0 || !(at_default > 0.0 && at_default < 1.0) {
            return if s <= 0.0 {
                0.0
            } else {
                at_default.clamp(0.0, 1.0)
            };
        }
        s.powf(at_default.ln() / Self::DEFAULT_SHADOW.ln())
            .clamp(0.0, 1.0)
    }
}

/// How a view shows the model's surfaces.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum VisualStyle {
    /// Every edge, seen through the model; no faces.
    Wireframe,
    /// Faces in the paper's color hide what is behind them; only edges show.
    HiddenLine,
    /// White faces with the hidden line's edges, shaded grey by the light
    /// (the view's sun, else a light from the viewer's side; see
    /// [`VisualStyle::shaded_grey`]) and, where the view's sun casts
    /// shadows, a darker grey in them; no material colors.
    #[default]
    Shaded,
    /// Faces in their material's color, the same on every side (no light).
    ConsistentColors,
    /// Faces in their material's appearance color with its surface pattern, lit.
    Textures,
}

impl VisualStyle {
    pub const ALL: [VisualStyle; 5] = [
        VisualStyle::Wireframe,
        VisualStyle::HiddenLine,
        VisualStyle::Shaded,
        VisualStyle::ConsistentColors,
        VisualStyle::Textures,
    ];

    /// The name commands use: `wireframe`, `hidden_line`, `shaded`, `consistent_colors` or `textures`.
    pub fn name(self) -> &'static str {
        match self {
            VisualStyle::Wireframe => "wireframe",
            VisualStyle::HiddenLine => "hidden_line",
            VisualStyle::Shaded => "shaded",
            VisualStyle::ConsistentColors => "consistent_colors",
            VisualStyle::Textures => "textures",
        }
    }

    pub fn from_name(name: &str) -> Option<VisualStyle> {
        let name = name.trim().to_ascii_lowercase().replace([' ', '-'], "_");
        VisualStyle::ALL.into_iter().find(|s| s.name() == name)
    }

    /// Faces are filled (every style but the wireframe).
    pub fn fills(self) -> bool {
        self != VisualStyle::Wireframe
    }

    /// Faces show more than the paper's white: grey shading (shaded), their
    /// material's color (consistent colors) or appearance (textures).
    pub fn colored(self) -> bool {
        matches!(
            self,
            VisualStyle::Shaded | VisualStyle::ConsistentColors | VisualStyle::Textures
        )
    }

    /// The grey of a face lit in the shaded style where nothing casts a
    /// shadow on it, as displayed (0 black, 1 white).
    pub const SHADED_AMBIENT: f64 = 0.6;
    /// How much a face square to the light adds to [`Self::SHADED_AMBIENT`]: it is white.
    pub const SHADED_DIFFUSE: f64 = 0.4;
    /// The grey of a cast shadow in the shaded style: darker than a face
    /// turned away from the light, so shadows read apart from shade.
    pub const SHADED_SHADOW: f64 = 0.45;

    /// The shaded style's grey, as displayed (0 black, 1 white), of a face
    /// whose unit normal has the cosine `cos` with the direction towards the
    /// light: white square to it, [`Self::SHADED_AMBIENT`] (a mid grey, never
    /// black) edge-on or turned away; not a number reads as turned away.
    /// The [default shading](ShadingSettings::grey)'s.
    pub fn shaded_grey(cos: f64) -> f64 {
        ShadingSettings::default().grey(cos)
    }
}
