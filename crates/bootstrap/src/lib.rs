//! sensei-bootstrap — generic dependency-resolution framework with a public
//! health contract.
//!
//! Public surface:
//!   * health::{HealthPayload, HealthEvent, ...} — wire types matching TS.
//!   * health::check()             — sync fast path; daemon /health uses this.
//!   * health::check_and_resolve() — streaming check + fix; sidecar uses this.
//!   * hardware::{HardwareInfo, ModelTier, detect()} — host hardware probing.
//!   * models::{list(), missing_models(), ...} — Ollama model helpers.
//!
//! Runtime config, paths, process utilities, the schema and its deploy, the
//! toggle manifest and the compiler engines are `sensei-foundation`'s; this
//! crate is the installer that stands on them.

pub mod hardware;
pub mod health;
pub mod models;
pub mod service;
pub mod startup_error;
pub mod tools;
pub mod tracing_init;
pub mod upgrade;

pub use hardware::{HardwareInfo, ModelTier};
#[allow(unused_imports)]
pub use health::*;
