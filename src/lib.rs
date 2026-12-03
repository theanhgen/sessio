//! sessio as a library, so the dashboard can be built for something other than a terminal.
//!
//! The binary is a thin wrapper over this; the wasm demo on the site is the other consumer. The
//! split exists so the site can run the *real* renderer instead of a hand-written imitation that
//! drifts every time the layout changes.

pub mod agy;
pub mod codex;
pub mod copilot;
pub mod cta;
pub mod discover;
#[cfg(not(target_arch = "wasm32"))]
pub mod doctor;
pub mod git;
pub mod issues;
pub mod jobs;
pub mod kill;
#[cfg(not(target_arch = "wasm32"))]
pub mod layout;
pub mod live;
pub mod md;
pub mod model;
pub mod notify;
pub mod parse;
#[cfg(not(target_arch = "wasm32"))]
pub mod pull;
pub mod rank;
pub mod resume;
#[cfg(not(target_arch = "wasm32"))]
mod rex;
pub mod safety;
pub mod search;
#[cfg(target_os = "macos")]
pub mod spotlight;
pub mod store;
pub mod theme;
pub mod ui;
