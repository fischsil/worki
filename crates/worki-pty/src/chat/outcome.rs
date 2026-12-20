//! How a chat agent's last turn ended.

/// How the last turn of a chat ended, counting only turns that followed a message sent in this
/// session: a resumed conversation's history doesn't count.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TurnOutcome {
    pub ok: bool,
    pub interrupted: bool,
    pub error: Option<String>,
    /// The last text the main agent finished in the turn.
    pub text: String,
}
