use crate::EntityKey;

#[derive(Debug, thiserror::Error)]
pub enum BimError {
    #[error("entity already exists: {0}")]
    AlreadyExists(EntityKey),
    #[error("entity not found: {0}")]
    NotFound(EntityKey),
    #[error("precondition failed on {0} (model changed since the change was planned)")]
    Conflict(EntityKey),
    #[error("stale revision: change based on rev {base}, model is at rev {current}")]
    StaleRevision { base: u64, current: u64 },
    #[error("nothing to undo")]
    NothingToUndo,
    #[error("nothing to redo")]
    NothingToRedo,
    #[error("no element matches '{0}'")]
    UnknownRef(String),
    #[error("no annotation matches '{0}'")]
    UnknownAnnotation(String),
    #[error("no sheet matches '{0}'")]
    UnknownSheet(String),
    #[error("'{0}' is ambiguous; use a longer id prefix")]
    AmbiguousRef(String),
    #[error("unsupported file: {0}")]
    UnsupportedFile(String),
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("format: {0}")]
    Format(#[from] serde_json::Error),
    #[error("invalid file: {0}")]
    Parse(#[from] ron::error::SpannedError),
    #[error("serialization error: {0}")]
    Serialize(#[from] ron::Error),
    #[error("the file is larger than {} MB", .0 >> 20)]
    TooLarge(u64),
}
