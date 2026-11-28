use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;

use geom_kernel::{Line3, Point3};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Identificador estável de qualquer entidade do modelo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Id(pub Uuid);

impl Id {
    pub fn new() -> Self {
        Id(Uuid::new_v4())
    }
    /// Forma curta para UI/CLI (8 hex). Resolução por prefixo em `Model::resolve`.
    pub fn short(&self) -> String {
        self.0.simple().to_string()[..8].to_string()
    }
}

impl Default for Id {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Display for Id {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl FromStr for Id {
    type Err = uuid::Error;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Uuid::parse_str(s).map(Id)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MaterialFamily {
    Steel,
    Concrete,
}

/// Referência de material por nome de classe ("A572-50", "C30"). Propriedades
/// são resolvidas pelos crates de domínio — o núcleo não conhece normas.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MaterialRef {
    pub family: MaterialFamily,
    pub grade: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SectionRef {
    /// Perfil de catálogo (aço): "W250x25.3".
    Catalog { designation: String },
    /// Seção retangular (concreto), dimensões em m.
    Rectangular { b: f64, h: f64 },
}

impl fmt::Display for SectionRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SectionRef::Catalog { designation } => write!(f, "{designation}"),
            SectionRef::Rectangular { b, h } => write!(f, "{:.0}x{:.0}", b * 100.0, h * 100.0),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MemberKind {
    Beam,
    Column,
    Brace,
}

/// Categorias físicas. Enum fechado de propósito: adicionar categoria é mudança
/// de contrato (RFC). Variações de domínio vão em `Element::ext` ou em `Connection::params`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "category", rename_all = "snake_case")]
pub enum ElementKind {
    Member {
        kind: MemberKind,
        axis: Line3,
        section: SectionRef,
    },
    Slab {
        outline: Vec<Point3>,
        thickness: f64,
    },
    Footing {
        position: Point3,
        b: f64,
        l: f64,
        h: f64,
    },
    Plate {
        outline: Vec<Point3>,
        thickness: f64,
    },
    /// Componente paramétrico (estilo "component" do Tekla): `template` é interpretado
    /// pelo domínio (ex.: "steel.shear_tab"), `params` é o estado serializado.
    Connection {
        template: String,
        members: Vec<Id>,
        params: BTreeMap<String, serde_json::Value>,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Element {
    pub id: Id,
    /// Marca/nome de projeto: "V101", "P1".
    pub name: Option<String>,
    pub level: Option<Id>,
    pub material: MaterialRef,
    pub kind: ElementKind,
    /// Extensões de domínio com chave namespaced (ex.: "concrete.reinforcement").
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub ext: BTreeMap<String, serde_json::Value>,
}

impl Element {
    pub fn axis(&self) -> Option<&Line3> {
        match &self.kind {
            ElementKind::Member { axis, .. } => Some(axis),
            _ => None,
        }
    }

    pub fn section(&self) -> Option<&SectionRef> {
        match &self.kind {
            ElementKind::Member { section, .. } => Some(section),
            _ => None,
        }
    }

    pub fn member_kind(&self) -> Option<MemberKind> {
        match &self.kind {
            ElementKind::Member { kind, .. } => Some(*kind),
            _ => None,
        }
    }

    /// Rótulo amigável: marca, se houver, senão ID curto.
    pub fn label(&self) -> String {
        self.name.clone().unwrap_or_else(|| self.id.short())
    }
}
