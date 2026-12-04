//! What this repository ships, checked against the core's requirements.
//!
//! The plugin (`marketplace/plugins/sensei`) and the daemon's DB tests are sensei's;
//! the checks that judge them are the core's. The tests live here, beside what they
//! read, so the core never reads this repository's files.

use std::path::Path;

/// The plugin this repo SHIPS passes the core's own hook check — so a registration
/// dropped from `marketplace/plugins/sensei` fails here, not in the field.
#[test]
fn the_shipped_plugin_registers_every_event_the_check_requires() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../marketplace/plugins/sensei");
    let check = sensei_engine::assistants::claude_code_hooks_check(&dir);
    assert_eq!(check.status, sensei_engine::assistants::CheckStatus::Ok, "{check:?}");
}

/// #204: a daemon test that needs the lane template and cannot connect FAILS; it
/// never passes by returning early.
#[test]
fn no_daemon_test_passes_by_skipping_a_failed_test_db_connect() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let skips = sensei_store::tests_skipping_a_failed_connect(&[&src]);
    assert!(skips.is_empty(), "{} tests skip on a failed connect: {skips:#?}", skips.len());
}
