//! `scripts/release-kind.sh <tag>`: release.yml asks it whether a tag is a full
//! release or a pre-release. A pre-release (`v0.29.0-rc.1`) is published flagged
//! as one, never marked latest, and leaves the Homebrew tap alone; a plain
//! `vX.Y.Z` is a full release. Anything else is refused, so a mistyped tag
//! publishes nothing. Unix only: it is a shell script.
#![cfg(unix)]

use std::path::PathBuf;
use std::process::{Command, Output};

fn run(tag: &str) -> Output {
    let script = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../scripts/release-kind.sh");
    Command::new(script).arg(tag).output().unwrap()
}

fn stdout(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).trim().to_string()
}

#[test]
fn a_plain_version_tag_is_a_full_release() {
    let o = run("v0.29.0");
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert_eq!(stdout(&o), "prerelease=false");
}

#[test]
fn a_suffixed_version_tag_is_a_prerelease() {
    for tag in ["v0.29.0-rc.1", "v1.2.3-beta", "v0.29.0-rc.10"] {
        let o = run(tag);
        assert!(o.status.success(), "{tag}: {}", String::from_utf8_lossy(&o.stderr));
        assert_eq!(stdout(&o), "prerelease=true", "{tag}");
    }
}

#[test]
fn a_tag_that_is_not_a_version_is_refused() {
    for tag in ["", "v0.29", "0.29.0", "v0.29.0-", "vX.Y.Z", "v0.29.0 rc"] {
        let o = run(tag);
        assert!(!o.status.success(), "{tag:?} was accepted");
        assert!(stdout(&o).is_empty(), "{tag:?} printed {:?}", stdout(&o));
        assert!(
            String::from_utf8_lossy(&o.stderr).contains("not a release tag"),
            "{tag:?}: the refusal does not say why"
        );
    }
}
