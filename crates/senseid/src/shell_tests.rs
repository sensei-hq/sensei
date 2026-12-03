//! The shell's guard (architecture step 9c): `senseid` is the HTTP API and the
//! entry point, and nothing else. Everything below the API is the private
//! `sensei-engine` crate, so a module added here instead of there is caught.

/// `senseid/src` holds the API, the entry point, and the daemon-level tests
/// that drive the engine through them; the engine is its own crate.
///
/// Breaking mutation: move `tasks` back under `senseid/src`.
#[test]
fn the_shell_is_the_api_and_the_entry_point() {
    let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let allowed = ["api", "main.rs", "shell_tests.rs", "store_tests"];
    let extra: Vec<String> = std::fs::read_dir(crates.join("senseid/src"))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| !allowed.contains(&name.as_str()))
        .collect();
    assert!(extra.is_empty(), "belongs in sensei-engine, not the shell: {extra:?}");
    for path in ["engine/src/lib.rs", "engine/src/tasks", "engine/src/architecture.rs"] {
        assert!(crates.join(path).exists(), "`{path}` is not in sensei-engine");
    }
}
