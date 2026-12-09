//! MajorMUD Plus's records: a player's description.
//!
//! They are add-on records, not part of the imported 1.11p set, so they have no byte layout
//! here. The description is keyed by account.

/// A player's description as the add-on stores it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Description {
    /// The text, its lines separated by `\n`.
    pub text: String,
    /// Whether a sysop has approved it for others to see.
    pub approved: bool,
    /// When it last changed, Unix seconds UTC.
    pub updated: i64,
}
