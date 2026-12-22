//! `scripts/ci-notarize.sh`, driven with a fake `xcrun` and `ditto` (#282).
//!
//! `notarytool submit --wait` can finish on a submission Apple REJECTED; the release
//! must fail there and show Apple's log, not ship a binary Gatekeeper will refuse.
//! Unix only: the script and its fakes are shell scripts.
#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::process::Command;

fn script() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../scripts/ci-notarize.sh")
}

/// Throwaway EC key generated for this test only. `ci-notarize.sh` normalizes
/// `APPLE_API_KEY_P8` to PEM via `scripts/notary-key.sh` and refuses material
/// that does not parse as a private key, so the fixture must be a real key.
/// `TEST_KEY_B64` is the same key base64-encoded — the shape that produced
/// `invalidPEMDocument` in the v0.30.0 release when written verbatim.
const TEST_KEY_PEM: &str = "-----BEGIN PRIVATE KEY-----\nMIGHAgEAMBMGByqGSM49AgEGCCqGSM49AwEHBG0wawIBAQQgpwwcVkV6q6UHgXGB\ncSUjUS3ctrwI9g1/SZGoLG0j8DahRANCAASEdUVlzYrnMeDH7LTZEfUKBSIHaT4l\nQXJD21lBFZYZdzxFys4eAlciiL2QkZPX7l4dPh28PoYzVDgIQynB0ZZc\n-----END PRIVATE KEY-----\n";
const TEST_KEY_B64: &str = "LS0tLS1CRUdJTiBQUklWQVRFIEtFWS0tLS0tCk1JR0hBZ0VBTUJNR0J5cUdTTTQ5QWdFR0NDcUdTTTQ5QXdFSEJHMHdhd0lCQVFRZ3B3d2NWa1Y2cTZVSGdYR0IKY1NValVTM2N0cndJOWcxL1NaR29MRzBqOERhaFJBTkNBQVNFZFVWbHpZcm5NZURIN0xUWkVmVUtCU0lIYVQ0bApRWEpEMjFsQkZaWVpkenhGeXM0ZUFsY2lpTDJRa1pQWDdsNGRQaDI4UG9ZelZEZ0lReW5CMFpaYwotLS0tLUVORCBQUklWQVRFIEtFWS0tLS0tCg==";
/// Same key as escaped PEM on one line — the shape actually stored in the
/// repo secret (`%b` unescaping was the first fix attempted for it).
const TEST_KEY_ESCAPED: &str = "-----BEGIN PRIVATE KEY-----\\nMIGHAgEAMBMGByqGSM49AgEGCCqGSM49AwEHBG0wawIBAQQgpwwcVkV6q6UHgXGB\\ncSUjUS3ctrwI9g1/SZGoLG0j8DahRANCAASEdUVlzYrnMeDH7LTZEfUKBSIHaT4l\\nQXJD21lBFZYZdzxFys4eAlciiL2QkZPX7l4dPh28PoYzVDgIQynB0ZZc\\n-----END PRIVATE KEY-----\\n";

/// Fakes: `xcrun notarytool submit` prints `{"id":"sub-1","status":"$STATUS"}`;
/// `xcrun notarytool log` prints a fixed rejection log; `ditto` writes the zip.
/// Every call is appended to `$CALLS`. Like the real `ditto -c -k`, the fake refuses
/// more than one source.
fn run(dir: &Path, status: &str) -> (std::process::Output, String) {
    run_with(dir, status, &["senseid"], TEST_KEY_PEM)
}

fn run_with(
    dir: &Path,
    status: &str,
    binaries: &[&str],
    key: &str,
) -> (std::process::Output, String) {
    let bin = dir.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    for (name, body) in [
        (
            "xcrun",
            "#!/bin/sh\necho \"xcrun $*\" >> \"$CALLS\"\ncase \"$2\" in\n  submit) echo \"{\\\"id\\\":\\\"sub-1\\\",\\\"status\\\":\\\"$STATUS\\\"}\" ;;\n  log) echo 'The binary is not signed with a valid Developer ID certificate.' ;;\nesac\n",
        ),
        (
            "ditto",
            "#!/bin/sh\necho \"ditto $*\" >> \"$CALLS\"\nn=0; for a; do case \"$a\" in -*) ;; *) n=$((n+1)) ;; esac; done\n[ \"$n\" -eq 2 ] || { echo \"ditto: Can't archive multiple sources\" >&2; exit 1; }\nfor last; do :; done\ntouch \"$last\"\n",
        ),
    ] {
        let p = bin.join(name);
        std::fs::write(&p, body).unwrap();
        Command::new("chmod").arg("+x").arg(&p).status().unwrap();
    }
    let targets: Vec<PathBuf> = binaries
        .iter()
        .map(|b| {
            let p = dir.join(b);
            std::fs::write(&p, "x").unwrap();
            p
        })
        .collect();
    let calls = dir.join("calls.log");
    let out = Command::new("bash")
        .arg(script())
        .args(&targets)
        .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
        .env("RUNNER_TEMP", dir)
        .env("STATUS", status)
        .env("CALLS", &calls)
        .env("APPLE_API_KEY", "KEY123")
        .env("APPLE_API_ISSUER", "issuer-uuid")
        .env("APPLE_API_KEY_P8", key)
        .output()
        .unwrap();
    (out, std::fs::read_to_string(&calls).unwrap_or_default())
}

#[test]
fn an_accepted_submission_passes_and_uses_the_api_key() {
    let t = tempfile::tempdir().unwrap();
    let (o, calls) = run(t.path(), "Accepted");
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert!(calls.contains("notarytool submit"), "{calls}");
    assert!(calls.contains("--key-id KEY123"), "{calls}");
    assert!(calls.contains("--issuer issuer-uuid"), "{calls}");
    assert!(calls.contains("--wait"), "{calls}");
}

#[test]
fn a_rejected_submission_fails_and_shows_apples_log() {
    let t = tempfile::tempdir().unwrap();
    let (o, calls) = run(t.path(), "Invalid");
    assert!(!o.status.success(), "a rejected submission must fail the release");
    assert!(calls.contains("notarytool log sub-1"), "{calls}");
    let said =
        format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
    assert!(said.contains("not signed with a valid Developer ID"), "{said}");
}

#[test]
fn the_private_key_is_written_only_for_the_call_and_removed() {
    let t = tempfile::tempdir().unwrap();
    let _ = run(t.path(), "Accepted");
    let left: Vec<_> = std::fs::read_dir(t.path())
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.path().extension().is_some_and(|x| x == "p8"))
        .collect();
    assert!(left.is_empty(), "the .p8 must not outlive the job step");
}

#[test]
fn the_release_s_three_binaries_go_up_in_one_archive() {
    // release.yml passes senseid, sensei and sensei-mcp; `ditto -c -k` archives ONE
    // source, so v0.22.0's notarize step failed with "Can't archive multiple sources".
    let t = tempfile::tempdir().unwrap();
    let (o, calls) =
        run_with(t.path(), "Accepted", &["senseid", "sensei", "sensei-mcp"], TEST_KEY_PEM);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert_eq!(calls.matches("ditto ").count(), 1, "{calls}");
    assert_eq!(calls.matches("notarytool submit").count(), 1, "{calls}");
}

#[test]
fn a_base64_encoded_key_is_normalized_before_submit() {
    // Regression: the v0.30.0 release wrote the secret verbatim and notarytool
    // rejected the base64 shape with `invalidPEMDocument`.
    let t = tempfile::tempdir().unwrap();
    let (o, calls) = run_with(t.path(), "Accepted", &["senseid"], TEST_KEY_B64);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert!(calls.contains("notarytool submit"), "{calls}");
}

#[test]
fn an_escaped_pem_key_is_normalized_before_submit() {
    let t = tempfile::tempdir().unwrap();
    let (o, calls) = run_with(t.path(), "Accepted", &["senseid"], TEST_KEY_ESCAPED);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert!(calls.contains("notarytool submit"), "{calls}");
}
