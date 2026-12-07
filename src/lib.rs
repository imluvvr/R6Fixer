//! R6Fixer core: everything that is not UI.
//!
//! The `r6fixer` binary (`main.rs` + `ui/`) is a thin egui front end over these modules,
//! so every behavior here can be exercised by `cargo test` without a window.

pub mod accounts;
pub mod bans;
pub mod gamesettings;
pub mod paths;
pub mod secrets;
pub mod settings;
pub mod system;
pub mod update;

pub const APP_TITLE: &str = "R6Fixer";

/// A sink for human-readable progress lines. Core functions take this instead of printing,
/// so the UI can route the text into its log tab.
pub type Log<'a> = &'a dyn Fn(&str);

#[cfg(test)]
mod testutil;
