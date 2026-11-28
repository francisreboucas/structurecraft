use core_bim::BimError;

#[derive(Debug, thiserror::Error)]
pub enum ApiError {
    #[error(transparent)]
    Bim(#[from] BimError),
    #[error("policy: {0}")]
    Policy(String),
    #[error("invalid command #{index} ({op}): {msg}")]
    Invalid {
        index: usize,
        op: String,
        msg: String,
    },
    #[error("unknown design code '{0}'")]
    UnknownCode(String),
    #[error("proposal '{0}' not found")]
    ProposalNotFound(String),
    #[error(
        "proposal '{token}' is stale (based on rev {base}, model is at rev {current}); create a new proposal"
    )]
    StaleProposal {
        token: String,
        base: u64,
        current: u64,
    },
    #[error("change rejected: it introduces consistency errors: {0}")]
    Rejected(String),
    #[error("file changed on disk by another process; reload before saving")]
    DiskConflict,
    #[error("{0}")]
    Other(String),
}
