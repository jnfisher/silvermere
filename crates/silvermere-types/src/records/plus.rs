//! MajorMUD Plus's records: a player's description and character registry.
//!
//! They are add-on records, not part of the imported 1.11p set, so they have no byte layout
//! here. The description is keyed by account; the registry by the character's first name,
//! which is unique.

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

/// A character registry: the ten custom lines and an optional age.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Registry {
    /// The stored age, or 0 for the age derived from minutes played.
    pub age: u16,
    /// The ten custom lines, in display order.
    pub lines: [String; 10],
    /// When it last changed, Unix seconds UTC.
    pub updated: i64,
}
