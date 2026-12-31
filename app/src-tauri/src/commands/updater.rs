//! Self-update via `tauri-plugin-updater`, brew-aware (#83).
//!
//! The frontend owns the prompt (a Notice in the root layout); these commands
//! own the policy:
//!
//! - **Brew-managed installs never self-update.** An in-place swap of a binary
//!   living in a Homebrew keg corrupts the tab state `brew upgrade` relies on,
//!   so a formula- or cask-installed copy is directed to `brew upgrade`
//!   instead. Detection is by the running executable's canonical path.
//! - **Automatic checks are throttled to daily** (state file in the app config
//!   dir); a manual check from the menu always runs.
//! - **Pre-1.0, installing first reconciles the database at the CURRENT
//!   version** (`database::deploy` is version-gated, so this is a no-op in
//!   steady state — it proves the DB matches the binary about to be swapped
//!   before the swap, and aborts the update if it does not).
//!
//! Download/install progress streams on the `updater-progress` event:
//! `{downloaded, total}` per chunk, then `{finished: true}`.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_updater::UpdaterExt;

use crate::flog;

/// How long an automatic (launch) check suppresses the next one.
const AUTO_CHECK_INTERVAL_SECS: u64 = 24 * 60 * 60;

// ---------------------------------------------------------------------------
// Brew-managed detection
// ---------------------------------------------------------------------------

/// The Homebrew prefix: `$HOMEBREW_PREFIX`, else the platform default.
fn brew_prefix() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("HOMEBREW_PREFIX") {
        if !p.is_empty() {
            return Some(PathBuf::from(p));
        }
    }
    #[cfg(target_os = "macos")]
    {
        if cfg!(target_arch = "aarch64") {
            Some(PathBuf::from("/opt/homebrew"))
        } else {
            Some(PathBuf::from("/usr/local"))
        }
    }
    #[cfg(target_os = "linux")]
    {
        let linuxbrew = PathBuf::from("/home/linuxbrew/.linuxbrew");
        if linuxbrew.is_dir() {
            return Some(linuxbrew);
        }
        std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".linuxbrew")).filter(|p| p.is_dir())
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        None
    }
}

/// Formula install: the executable resolves into the `sensei` keg (directly,
/// or through the `opt/` symlink — canonicalizing already follows it, both
/// shapes are checked so the test does not depend on symlink state).
fn under_brew_formula(exe: &Path, prefix: &Path) -> bool {
    exe.starts_with(prefix.join("Cellar").join("sensei"))
        || exe.starts_with(prefix.join("opt").join("sensei"))
}

/// Cask install: the `senseihq` cask is present and this executable lives in
/// the `Sensei.app` bundle the cask installs. A drag-installed `.app` with a
/// stale Caskroom entry would read as managed — the failure mode is benign
/// (the user is told to `brew upgrade`, which works either way).
fn in_brew_cask(exe: &Path, prefix: &Path) -> bool {
    prefix.join("Caskroom").join("senseihq").is_dir()
        && exe.components().any(|c| c.as_os_str() == "Sensei.app")
}

/// Whether `exe` (already canonicalized) is Homebrew-managed under `prefix`.
fn is_brew_managed_with(exe: &Path, prefix: &Path) -> bool {
    under_brew_formula(exe, prefix) || in_brew_cask(exe, prefix)
}

/// Whether the given executable path is a Homebrew-managed Sensei install.
pub fn is_brew_managed(exe: &Path) -> bool {
    let Some(prefix) = brew_prefix() else {
        return false;
    };
    let canonical = exe.canonicalize().unwrap_or_else(|_| exe.to_path_buf());
    is_brew_managed_with(&canonical, &prefix)
}

// ---------------------------------------------------------------------------
// Throttle state
// ---------------------------------------------------------------------------

fn unix_now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn state_path(app: &AppHandle) -> Option<PathBuf> {
    app.path().app_config_dir().ok().map(|d| d.join("updater.json"))
}

fn last_check(path: &Path) -> Option<u64> {
    let text = std::fs::read_to_string(path).ok()?;
    let value: serde_json::Value = serde_json::from_str(&text).ok()?;
    value.get("last_check")?.as_u64()
}

fn record_check(path: &Path, now: u64) {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let body = serde_json::json!({ "last_check": now }).to_string();
    if let Err(e) = std::fs::write(path, body) {
        flog::log(&format!("updater: could not record check time: {e}"));
    }
}

// ---------------------------------------------------------------------------
// Pre-update reconcile (pre-1.0 only)
// ---------------------------------------------------------------------------

fn is_pre_1(version: &str) -> bool {
    version
        .split('.')
        .next()
        .and_then(|major| major.parse::<u64>().ok())
        .is_some_and(|major| major < 1)
}

/// Reconcile the database at the CURRENT version before the binary swap.
/// Version-gated inside `deploy`, so steady state is a no-op; a failure means
/// the DB does not match the binary we are about to replace — abort.
fn pre_update_reconcile(current_version: &str) -> Result<(), String> {
    if !is_pre_1(current_version) {
        return Ok(());
    }
    let db_name = sensei_foundation::SenseiConfig::from_env().db_name;
    flog::log("updater: pre-update reconcile (database deploy at current version)");
    sensei_foundation::database::deploy(&db_name, current_version)
        .map_err(|e| format!("pre-update database reconcile failed: {e}"))
}

// ---------------------------------------------------------------------------
// Commands
// ---------------------------------------------------------------------------

/// Outcome of an update check, consumed by the frontend's Notice. `state` is
/// one of `brew_managed`, `up_to_date`, `update_available`, `throttled`
/// (automatic check inside the daily window — the frontend stays silent).
#[derive(Serialize)]
pub struct UpdateCheck {
    pub state: &'static str,
    pub current_version: String,
    pub available_version: Option<String>,
    pub notes: Option<String>,
}

fn current_exe() -> Result<PathBuf, String> {
    std::env::current_exe().map_err(|e| format!("could not resolve the current executable: {e}"))
}

/// Check for a newer Sensei. `manual` (the Check for Updates menu item)
/// bypasses the daily throttle; the brew gate applies to both.
#[tauri::command]
pub async fn updater_check(app: AppHandle, manual: bool) -> Result<UpdateCheck, String> {
    let current_version = app.package_info().version.to_string();
    let base = |state| UpdateCheck {
        state,
        current_version: current_version.clone(),
        available_version: None,
        notes: None,
    };

    if is_brew_managed(&current_exe()?) {
        flog::log("updater: brew-managed install — self-update disabled");
        return Ok(base("brew_managed"));
    }

    let state_file = state_path(&app);
    let now = unix_now();
    if !manual {
        if let Some(path) = &state_file {
            if let Some(last) = last_check(path) {
                if now.saturating_sub(last) < AUTO_CHECK_INTERVAL_SECS {
                    return Ok(base("throttled"));
                }
            }
        }
    }
    // Record BEFORE the network call: a failing endpoint must not be
    // re-hammered on every launch.
    if let Some(path) = &state_file {
        record_check(path, now);
    }

    let update = app
        .updater()
        .map_err(|e| format!("updater unavailable: {e}"))?
        .check()
        .await
        .map_err(|e| format!("update check failed: {e}"))?;

    Ok(match update {
        None => base("up_to_date"),
        Some(u) => UpdateCheck {
            state: "update_available",
            current_version,
            available_version: Some(u.version),
            notes: u.body,
        },
    })
}

/// Download and install the announced update, then relaunch. Progress streams
/// on `updater-progress`. On Windows the NSIS installer exits the app itself;
/// on macOS/Linux `AppHandle::restart` relaunches into the new binary.
#[tauri::command]
pub async fn updater_install(app: AppHandle) -> Result<(), String> {
    if is_brew_managed(&current_exe()?) {
        return Err(
            "This copy of Sensei is installed with Homebrew; update it with `brew upgrade sensei`."
                .into(),
        );
    }
    let current_version = app.package_info().version.to_string();
    pre_update_reconcile(&current_version)?;

    let update = app
        .updater()
        .map_err(|e| format!("updater unavailable: {e}"))?
        .check()
        .await
        .map_err(|e| format!("update check failed: {e}"))?
        .ok_or_else(|| "No update available right now.".to_string())?;

    let downloaded_app = app.clone();
    let finished_app = app.clone();
    update
        .download_and_install(
            move |downloaded, total| {
                let _ = downloaded_app.emit(
                    "updater-progress",
                    serde_json::json!({ "downloaded": downloaded, "total": total }),
                );
            },
            move || {
                let _ =
                    finished_app.emit("updater-progress", serde_json::json!({ "finished": true }));
            },
        )
        .await
        .map_err(|e| format!("update install failed: {e}"))?;

    #[cfg(not(target_os = "windows"))]
    app.restart();
    #[cfg(target_os = "windows")]
    {
        // The NSIS installer terminates the app after installing; reaching
        // here means it handed control back. Exit so a relaunch gets the
        // new binary rather than a zombie process holding the old one.
        std::process::exit(0);
    }
    #[allow(unreachable_code)]
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formula_keg_and_opt_slink_are_brew_managed() {
        let prefix = Path::new("/opt/homebrew");
        assert!(is_brew_managed_with(
            Path::new("/opt/homebrew/Cellar/sensei/0.31.0/bin/sensei"),
            prefix
        ));
        assert!(is_brew_managed_with(Path::new("/opt/homebrew/opt/sensei/bin/sensei"), prefix));
        assert!(!is_brew_managed_with(
            Path::new("/Applications/Sensei.app/Contents/MacOS/Sensei"),
            prefix
        ));
        assert!(!is_brew_managed_with(
            Path::new("/opt/homebrew/Cellar/other-tool/1.0/bin/tool"),
            prefix
        ));
    }

    #[test]
    fn cask_app_is_brew_managed_only_when_the_cask_is_present() {
        let dir = tempfile::tempdir().unwrap();
        let prefix = dir.path();
        let exe = prefix.join("Applications/Sensei.app/Contents/MacOS/Sensei");
        assert!(!is_brew_managed_with(&exe, prefix), "no Caskroom yet");

        std::fs::create_dir_all(prefix.join("Caskroom/senseihq")).unwrap();
        assert!(is_brew_managed_with(&exe, prefix));

        let loose = prefix.join("Downloads/Sensei");
        assert!(!is_brew_managed_with(&loose, prefix), "not inside the .app bundle");
    }

    #[test]
    fn pre_1_detection() {
        assert!(is_pre_1("0.31.0"));
        assert!(is_pre_1("0.0.1"));
        assert!(!is_pre_1("1.0.0"));
        assert!(!is_pre_1("2.3.4"));
        assert!(!is_pre_1("garbage"));
    }

    #[test]
    fn check_throttle_state_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested/updater.json");
        assert_eq!(last_check(&path), None);
        record_check(&path, 1_700_000_000);
        assert_eq!(last_check(&path), Some(1_700_000_000));
    }
}
