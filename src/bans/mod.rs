//! Ban-status lookup.
//!
//! The source of truth is the official stats.cc API (`api.stats.cc/siege`): it is keyed by
//! Ubisoft profile ID, which is exactly what we find on disk, and its batch endpoint answers
//! for ten profiles per request. See [`statscc`].

pub mod statscc;

/// What we know about one account's ban state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BanStatus {
    /// Not looked up yet.
    Unknown,
    /// An active Ubisoft ban. `reason` is Ubisoft's slug (e.g. `cheating`).
    Banned { reason: String, since: Option<String> },
    /// No active Ubisoft ban.
    NotBanned,
    /// No Ubisoft ban, but a third-party provider has banned the profile.
    Flagged { reason: String },
    /// stats.cc has never seen this profile, so there is nothing to report.
    NotTracked,
    /// The lookup itself failed; the text says why.
    Failed(String),
}

impl BanStatus {
    pub fn label(&self) -> String {
        match self {
            Self::Unknown => "Unknown".into(),
            Self::Banned { reason, .. } if reason.is_empty() => "Banned".into(),
            Self::Banned { reason, .. } => format!("Banned ({reason})"),
            Self::NotBanned => "Clean".into(),
            Self::Flagged { .. } => "Flagged (third party)".into(),
            Self::NotTracked => "Not tracked".into(),
            Self::Failed(_) => "Lookup failed".into(),
        }
    }

    pub fn is_banned(&self) -> bool {
        matches!(self, Self::Banned { .. })
    }
}

/// A status together with the profile's current username, when the API supplied one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BanReport {
    pub status: BanStatus,
    pub username: Option<String>,
}

impl BanReport {
    pub fn status_only(status: BanStatus) -> Self {
        Self { status, username: None }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_shown_in_the_status_column() {
        let label = |s: BanStatus| s.label();
        assert_eq!(label(BanStatus::NotBanned), "Clean");
        assert_eq!(label(BanStatus::Banned { reason: "cheating".into(), since: None }), "Banned (cheating)");
        assert_eq!(label(BanStatus::Banned { reason: String::new(), since: None }), "Banned");
        assert_eq!(label(BanStatus::Flagged { reason: "cheating".into() }), "Flagged (third party)");
        // Anything we could not establish is not called clean.
        assert_eq!(label(BanStatus::Unknown), "Unknown");
        assert_eq!(label(BanStatus::NotTracked), "Not tracked");
        assert_eq!(label(BanStatus::Failed("boom".into())), "Lookup failed");
    }
}
