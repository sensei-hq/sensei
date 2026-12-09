//! `scripts/fetch-core.sh`: the core this checkout's specs and DB targets read sits
//! at `.core`, either a clone at the tag Cargo.toml pins or — `CORE_DIR=<checkout>` —
//! a link to a core checkout you already have, so a change there is seen at once.
//! Driven against throwaway git repositories. Unix only: it is a shell script.
#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::process::Command;

fn script() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../scripts/fetch-core.sh")
}

/// A command that sees only `dir`'s repository (the pre-commit hook exports `GIT_*`).
fn isolated(program: &Path, dir: &Path) -> Command {
    let mut c = Command::new(program);
    c.current_dir(dir);
    for (k, _) in std::env::vars_os() {
        if k.to_string_lossy().starts_with("GIT_") {
            c.env_remove(k);
        }
    }
    c
}

/// A shell checkout: a git repository whose Cargo.toml pins the core at one tag.
fn shell() -> tempfile::TempDir {
    let t = tempfile::tempdir().unwrap();
    let ok = isolated(Path::new("git"), t.path()).args(["init", "-q"]).status().unwrap();
    assert!(ok.success());
    std::fs::write(
        t.path().join("Cargo.toml"),
        "[workspace.dependencies]\nsensei-model = { git = \"https://github.com/sensei-hq/sensei-core.git\", tag = \"core-v1.0.0\" }\n",
    )
    .unwrap();
    t
}

#[test]
fn core_dir_links_a_local_core_checkout_as_dot_core() {
    let shell = shell();
    let core = tempfile::tempdir().unwrap();
    std::fs::create_dir(core.path().join("database")).unwrap();
    std::fs::write(core.path().join("database/design.yaml"), "project: core\n").unwrap();

    let out = isolated(&script(), shell.path()).env("CORE_DIR", core.path()).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));

    let link = shell.path().join(".core");
    assert!(link.is_symlink(), ".core is not a link");
    assert_eq!(std::fs::canonicalize(&link).unwrap(), std::fs::canonicalize(core.path()).unwrap());
}

#[test]
fn core_dir_without_a_schema_is_refused() {
    let shell = shell();
    let not_core = tempfile::tempdir().unwrap();

    let out = isolated(&script(), shell.path()).env("CORE_DIR", not_core.path()).output().unwrap();
    assert!(!out.status.success(), "a directory with no database/ was linked as the core");
    assert!(!shell.path().join(".core").exists());
}

/// A core repository with a schema, tagged `core-v1.0.0`.
fn tagged_core() -> tempfile::TempDir {
    let t = tempfile::tempdir().unwrap();
    std::fs::create_dir(t.path().join("database")).unwrap();
    std::fs::write(t.path().join("database/design.yaml"), "project: core\n").unwrap();
    let git = |args: &[&str]| {
        let ok = isolated(Path::new("git"), t.path()).args(args).status().unwrap();
        assert!(ok.success(), "git {args:?}");
    };
    git(&["init", "-q"]);
    git(&["add", "-A"]);
    git(&["-c", "user.email=t@test", "-c", "user.name=t", "commit", "-q", "-m", "core"]);
    git(&["tag", "core-v1.0.0"]);
    t
}

#[test]
fn clones_the_core_from_the_url_cargo_toml_names() {
    let shell = shell();
    let core = tagged_core();
    std::fs::write(
        shell.path().join("Cargo.toml"),
        format!(
            "[workspace.dependencies]\nsensei-model = {{ git = \"file://{}\", tag = \"core-v1.0.0\" }}\n",
            core.path().display()
        ),
    )
    .unwrap();

    let out = isolated(&script(), shell.path()).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert!(
        shell.path().join(".core/database/design.yaml").is_file(),
        "the core was not cloned at .core"
    );
}
