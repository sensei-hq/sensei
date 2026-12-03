//! The store's tests that drive the daemon above it: a worker's pass, a
//! domain service, the API's tree. They moved out of `db/` (architecture step
//! 9b) because a crate's tests compile with the crate, and the store must name
//! nothing above it.

#[allow(unused_imports)]
pub(crate) use sensei_model::languages::fqn::ReceiverHint;
#[allow(unused_imports)]
pub(crate) use sensei_store::pg_store::graph_seed::SeedGraph;
#[allow(unused_imports)]
pub(crate) use sensei_store::pg_store::test_support::*;
#[allow(unused_imports)]
pub(crate) use sensei_store::pg_store::*;
#[allow(unused_imports)]
pub(crate) use sqlx_core::query_as::query_as;

mod activity_tests;
mod assistant_installs_tests;
mod delivery_tests;
mod dojo_tests;
mod forge_token_observe_tests;
mod graph_tests;
mod graph_views_tests;
mod personas_tests;
mod relay_gate_tests;
mod session_framework_tests;
mod session_signals_tests;
mod tasks_tests;
mod ticket_framework_tests;
