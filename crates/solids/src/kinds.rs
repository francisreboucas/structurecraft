//! What a solid belongs to: its element, the element's category, and the
//! detail levels of the views that draw it.

/// The element a solid is part of (the BIM model's stable identifier).
pub use core_bim::Id as ElementId;

/// The kind of element a solid is part of.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Ord, PartialOrd)]
pub enum Category {
    Beam,
    Column,
    Brace,
    Slab,
    Footing,
    Wall,
    Pile,
    Plate,
    Connection,
    Panel,
    /// A roof (RFC 0015): a load panel, drawn see-through.
    Roof,
    /// Reinforcing bars of a concrete element (RFC 0011 §8).
    Rebar,
    Other,
}

/// How much a view draws of elements: pieces show at the levels they are
/// set for ([`DetailLevels`]), so an element can draw a simple shape at
/// `Coarse` and its details at `Fine`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum DetailLevel {
    Coarse,
    #[default]
    Medium,
    Fine,
}

impl DetailLevel {
    pub const ALL: [DetailLevel; 3] = [DetailLevel::Coarse, DetailLevel::Medium, DetailLevel::Fine];
}

/// The detail levels of the views a piece shows in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct DetailLevels {
    pub coarse: bool,
    pub medium: bool,
    pub fine: bool,
}

impl Default for DetailLevels {
    fn default() -> Self {
        Self::ALL
    }
}

impl DetailLevels {
    pub const ALL: Self = Self {
        coarse: true,
        medium: true,
        fine: true,
    };

    pub fn is_all(&self) -> bool {
        *self == Self::ALL
    }

    /// Whether a view at `level` shows the piece.
    pub fn shows(&self, level: DetailLevel) -> bool {
        match level {
            DetailLevel::Coarse => self.coarse,
            DetailLevel::Medium => self.medium,
            DetailLevel::Fine => self.fine,
        }
    }

    pub fn set(&mut self, level: DetailLevel, on: bool) {
        match level {
            DetailLevel::Coarse => self.coarse = on,
            DetailLevel::Medium => self.medium = on,
            DetailLevel::Fine => self.fine = on,
        }
    }
}
