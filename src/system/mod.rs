//! Windows system tuning: caches, network, power plan, compatibility flags, drivers.
//!
//! Everything that shells out goes through [`run`], which hides console windows and enforces
//! timeouts, so none of it can flash a terminal or hang the app.

pub mod admin;
pub mod cache;
pub mod compat;
pub mod drivers;
pub mod game;
pub mod multiexe;
pub mod network;
pub mod power;
pub mod run;
