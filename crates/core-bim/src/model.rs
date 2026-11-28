use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use geom_kernel::Tolerance;
use serde::{Deserialize, Serialize};

use crate::{BimError, Element, ElementKind, Id, LoadCase, LoadNature, MemberLoad};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProjectInfo {
    pub name: String,
    /// Idioma padrão do projeto (BCP 47), ex. "pt-BR".
    pub locale: String,
}

/// Pavimento / nível (hierarquia espacial). Fase 2: Site > Building > Storey (IFC).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Level {
    pub id: Id,
    pub name: String,
    pub elevation: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Model {
    pub info: ProjectInfo,
    /// Incrementa a cada transação aplicada. Base da concorrência otimista
    /// (propostas de agentes, resultados de análise, arquivo em disco).
    pub revision: u64,
    pub levels: BTreeMap<Id, Level>,
    pub elements: BTreeMap<Id, Element>,
    pub load_cases: BTreeMap<String, LoadCase>,
    pub member_loads: BTreeMap<Id, MemberLoad>,
}

/// Qualquer coisa versionável no modelo.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "entity", rename_all = "snake_case")]
pub enum Entity {
    Level(Level),
    Element(Element),
    LoadCase(LoadCase),
    MemberLoad(MemberLoad),
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(tag = "entity", content = "key", rename_all = "snake_case")]
pub enum EntityKey {
    Level(Id),
    Element(Id),
    LoadCase(String),
    MemberLoad(Id),
}

impl fmt::Display for EntityKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            EntityKey::Level(id) => write!(f, "level:{}", id.short()),
            EntityKey::Element(id) => write!(f, "element:{}", id.short()),
            EntityKey::LoadCase(c) => write!(f, "load_case:{c}"),
            EntityKey::MemberLoad(id) => write!(f, "member_load:{}", id.short()),
        }
    }
}

impl Entity {
    pub fn key(&self) -> EntityKey {
        match self {
            Entity::Level(l) => EntityKey::Level(l.id),
            Entity::Element(e) => EntityKey::Element(e.id),
            Entity::LoadCase(c) => EntityKey::LoadCase(c.id.clone()),
            Entity::MemberLoad(l) => EntityKey::MemberLoad(l.id),
        }
    }
}

/// Mutação atômica e reversível. `before` funciona como pré-condição
/// (compare-and-swap): se o estado atual divergir, a operação é recusada.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Op {
    Insert { after: Entity },
    Update { before: Entity, after: Entity },
    Delete { before: Entity },
}

impl Op {
    pub fn inverse(&self) -> Op {
        match self {
            Op::Insert { after } => Op::Delete {
                before: after.clone(),
            },
            Op::Update { before, after } => Op::Update {
                before: after.clone(),
                after: before.clone(),
            },
            Op::Delete { before } => Op::Insert {
                after: before.clone(),
            },
        }
    }

    pub fn key(&self) -> EntityKey {
        match self {
            Op::Insert { after } | Op::Update { after, .. } => after.key(),
            Op::Delete { before } => before.key(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Warning,
    Error,
}

/// Problema de consistência. `code` é uma chave i18n ("issue.zero_length").
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Issue {
    pub severity: Severity,
    pub code: String,
    pub entity: Option<Id>,
    pub args: BTreeMap<String, String>,
}

impl Issue {
    fn new(severity: Severity, code: &str, entity: Option<Id>, args: &[(&str, String)]) -> Self {
        Issue {
            severity,
            code: code.to_string(),
            entity,
            args: args
                .iter()
                .map(|(k, v)| (k.to_string(), v.clone()))
                .collect(),
        }
    }
}

impl Model {
    pub fn new(name: impl Into<String>, locale: impl Into<String>) -> Self {
        let mut load_cases = BTreeMap::new();
        for (id, nature, desc) in [
            ("G", LoadNature::Permanent, "Permanent (incl. self-weight)"),
            ("Q", LoadNature::Variable, "Live load"),
        ] {
            load_cases.insert(
                id.to_string(),
                LoadCase {
                    id: id.to_string(),
                    nature,
                    description: desc.to_string(),
                },
            );
        }
        Model {
            info: ProjectInfo {
                name: name.into(),
                locale: locale.into(),
            },
            revision: 0,
            levels: BTreeMap::new(),
            elements: BTreeMap::new(),
            load_cases,
            member_loads: BTreeMap::new(),
        }
    }

    pub fn get(&self, key: &EntityKey) -> Option<Entity> {
        match key {
            EntityKey::Level(id) => self.levels.get(id).cloned().map(Entity::Level),
            EntityKey::Element(id) => self.elements.get(id).cloned().map(Entity::Element),
            EntityKey::LoadCase(c) => self.load_cases.get(c).cloned().map(Entity::LoadCase),
            EntityKey::MemberLoad(id) => self.member_loads.get(id).cloned().map(Entity::MemberLoad),
        }
    }

    fn put(&mut self, e: Entity) {
        match e {
            Entity::Level(l) => {
                self.levels.insert(l.id, l);
            }
            Entity::Element(x) => {
                self.elements.insert(x.id, x);
            }
            Entity::LoadCase(c) => {
                self.load_cases.insert(c.id.clone(), c);
            }
            Entity::MemberLoad(l) => {
                self.member_loads.insert(l.id, l);
            }
        }
    }

    fn remove(&mut self, key: &EntityKey) {
        match key {
            EntityKey::Level(id) => {
                self.levels.remove(id);
            }
            EntityKey::Element(id) => {
                self.elements.remove(id);
            }
            EntityKey::LoadCase(c) => {
                self.load_cases.remove(c);
            }
            EntityKey::MemberLoad(id) => {
                self.member_loads.remove(id);
            }
        }
    }

    /// Aplica uma operação verificando pré-condições. Não altera `revision`.
    pub fn apply_op(&mut self, op: &Op) -> Result<(), BimError> {
        let key = op.key();
        let current = self.get(&key);
        match op {
            Op::Insert { after } => {
                if current.is_some() {
                    return Err(BimError::AlreadyExists(key));
                }
                self.put(after.clone());
            }
            Op::Update { before, after } => {
                match current {
                    None => return Err(BimError::NotFound(key)),
                    Some(c) if &c != before || before.key() != after.key() => {
                        return Err(BimError::Conflict(key));
                    }
                    _ => {}
                }
                self.put(after.clone());
            }
            Op::Delete { before } => {
                match current {
                    None => return Err(BimError::NotFound(key)),
                    Some(c) if &c != before => return Err(BimError::Conflict(key)),
                    _ => {}
                }
                self.remove(&key);
            }
        }
        Ok(())
    }

    /// Aplica um lote atomicamente (tudo ou nada) e incrementa a revisão.
    pub fn apply_all(&mut self, ops: &[Op]) -> Result<(), BimError> {
        for (i, op) in ops.iter().enumerate() {
            if let Err(e) = self.apply_op(op) {
                for done in ops[..i].iter().rev() {
                    self.apply_op(&done.inverse())
                        .expect("rollback of just-applied op must succeed");
                }
                return Err(e);
            }
        }
        self.revision += 1;
        Ok(())
    }

    /// Resolve referência textual de elemento: UUID completo, prefixo único de UUID
    /// ou marca/nome exato ("V101"). Usado por CLI e MCP (agentes erram menos com nomes).
    pub fn resolve(&self, r: &str) -> Result<Id, BimError> {
        let r = r.trim();
        if let Ok(id) = r.parse::<Id>()
            && self.elements.contains_key(&id)
        {
            return Ok(id);
        }
        let by_name: Vec<Id> = self
            .elements
            .values()
            .filter(|e| e.name.as_deref() == Some(r))
            .map(|e| e.id)
            .collect();
        if by_name.len() == 1 {
            return Ok(by_name[0]);
        }
        if by_name.len() > 1 {
            return Err(BimError::AmbiguousRef(r.to_string()));
        }
        let needle = r.to_ascii_lowercase().replace('-', "");
        if needle.len() >= 4 {
            let hits: Vec<Id> = self
                .elements
                .keys()
                .filter(|id| id.0.simple().to_string().starts_with(&needle))
                .copied()
                .collect();
            match hits.len() {
                1 => return Ok(hits[0]),
                n if n > 1 => return Err(BimError::AmbiguousRef(r.to_string())),
                _ => {}
            }
        }
        Err(BimError::UnknownRef(r.to_string()))
    }

    pub fn resolve_level(&self, r: &str) -> Result<Id, BimError> {
        if let Ok(id) = r.parse::<Id>()
            && self.levels.contains_key(&id)
        {
            return Ok(id);
        }
        self.levels
            .values()
            .find(|l| l.name == r || l.id.short() == r)
            .map(|l| l.id)
            .ok_or_else(|| BimError::UnknownRef(r.to_string()))
    }

    /// Validação de consistência geométrica/referencial. Rodada antes de todo commit
    /// de agente e exposta via CLI (`validate`) e MCP (`validate_model`).
    pub fn validate(&self, tol: &Tolerance) -> Vec<Issue> {
        use Severity::*;
        let mut out = Vec::new();
        let mut names: BTreeMap<&str, usize> = BTreeMap::new();

        for e in self.elements.values() {
            if let Some(n) = e.name.as_deref() {
                *names.entry(n).or_default() += 1;
            }
            if let Some(l) = e.level
                && !self.levels.contains_key(&l)
            {
                out.push(Issue::new(
                    Error,
                    "issue.missing_level",
                    Some(e.id),
                    &[("element", e.label())],
                ));
            }
            match &e.kind {
                ElementKind::Member { axis, .. } if axis.length() <= tol.length => {
                    out.push(Issue::new(
                        Error,
                        "issue.zero_length",
                        Some(e.id),
                        &[("element", e.label())],
                    ));
                }
                ElementKind::Slab { outline, thickness }
                | ElementKind::Plate { outline, thickness } => {
                    if outline.len() < 3 || *thickness <= 0.0 {
                        out.push(Issue::new(
                            Error,
                            "issue.bad_area",
                            Some(e.id),
                            &[("element", e.label())],
                        ));
                    }
                }
                ElementKind::Connection { members, .. } => {
                    for m in members {
                        if !self.elements.contains_key(m) {
                            out.push(Issue::new(
                                Error,
                                "issue.dangling_ref",
                                Some(e.id),
                                &[("element", e.label()), ("target", m.short())],
                            ));
                        }
                    }
                }
                _ => {}
            }
        }
        for (n, count) in names {
            if count > 1 {
                out.push(Issue::new(
                    Warning,
                    "issue.duplicate_name",
                    None,
                    &[("name", n.to_string())],
                ));
            }
        }
        for l in self.member_loads.values() {
            if !self.elements.contains_key(&l.element) {
                out.push(Issue::new(
                    Error,
                    "issue.dangling_ref",
                    Some(l.id),
                    &[("element", l.id.short()), ("target", l.element.short())],
                ));
            }
            if !self.load_cases.contains_key(&l.case) {
                out.push(Issue::new(
                    Error,
                    "issue.unknown_case",
                    Some(l.id),
                    &[("case", l.case.clone())],
                ));
            }
        }
        out.sort();
        out
    }

    /// Issues de severidade Error presentes em `after` e ausentes em `before`.
    pub fn new_errors(before: &[Issue], after: &[Issue]) -> Vec<Issue> {
        let old: BTreeSet<_> = before.iter().collect();
        after
            .iter()
            .filter(|i| i.severity == Severity::Error && !old.contains(i))
            .cloned()
            .collect()
    }
}
