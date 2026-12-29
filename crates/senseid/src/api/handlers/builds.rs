//! Builds-volume status + manual triggers (sensei-core #30).
//!
//! `GET /api/builds` reports the whole arrangement: the volume, every
//! registered workspace's linked state, the volume's own folders, and
//! the dry-run reclaim plan (what `reclaim-space` would clear; the
//! scheduled apply lives in `sensei_engine::tasks::builds_reclaim`).
//! `POST /api/builds/link` and `POST /api/builds/reclaim` run one pass
//! of the corresponding scheduled worker on demand — the same
//! `link_once`/`reclaim_once` the tickers call, so a manual run and a
//! scheduled run can never drift — then drop the cached report so the
//! next status read recomputes instead of serving the pre-pass state.
//! The workspace-health response carries the same section scoped to
//! that workspace's folders. All discovery is
//! `sensei_engine::builds_volume`; this module gathers the daemon's
//! roots/config and shapes the JSON.

use std::path::{Path, PathBuf};

use axum::{extract::State, http::StatusCode, response::Json};
use sensei_engine::builds_volume::{self, LinkState};

use crate::api::state::AppState;

const ROOT_KEY: &str = "builds_volume.root";
const KEEP_DAYS_KEY: &str = "builds_volume.keep_days";
const NODE_MODULES_KEY: &str = "builds_volume.link_node_modules";
const JVM_TARGET_KEY: &str = "builds_volume.link_jvm_target";
const SWIFT_BUILD_KEY: &str = "builds_volume.link_swift_build";

/// `$HOME/Developer` — `link-build-dir`'s name root, whatever root
/// discovery started from.
fn name_root() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default().join("Developer")
}

/// Every registered watch root's path — the daemon's own workspace
/// list, never a second hand-maintained one.
async fn registered_roots(state: &AppState) -> Result<Vec<PathBuf>, StatusCode> {
    let rows = state.pg.list_watch_roots_to_sync().await.map_err(|e| {
        tracing::error!(error = %e, "builds status: watch roots failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    Ok(rows.into_iter().filter_map(|r| r["path"].as_str().map(PathBuf::from)).collect())
}

fn workspace_json(status: &builds_volume::WorkspaceStatus) -> serde_json::Value {
    let (kind, detail) = match &status.state {
        LinkState::Linked => ("linked", serde_json::Value::Null),
        LinkState::OtherLink(target) => ("other_link", serde_json::json!(target)),
        LinkState::Tracked => ("tracked", serde_json::Value::Null),
        LinkState::Unlinked { size_bytes } => {
            ("unlinked", serde_json::json!({ "size_bytes": size_bytes }))
        }
    };
    serde_json::json!({
        "workspace": status.workspace,
        "volume_folder": status.volume_folder,
        "state": { "kind": kind, "detail": detail },
    })
}

/// Apparent size of a tree, for the volume-folder listing. Unreadable
/// entries count zero — a permissions hole must not fail a report.
fn dir_size(dir: &Path) -> u64 {
    let mut total = 0u64;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(p) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&p) else { continue };
        for entry in rd.flatten() {
            match entry.metadata() {
                Ok(m) if m.is_dir() => stack.push(entry.path()),
                Ok(m) => total += m.len(),
                Err(_) => {}
            }
        }
    }
    total
}

/// Top-level cargo-tagged folders on the volume, `.stale-*` copies
/// marked — the reclaim input at a glance.
fn volume_folders(volume: &Path) -> Vec<serde_json::Value> {
    let Ok(rd) = std::fs::read_dir(volume) else { return Vec::new() };
    let mut out: Vec<serde_json::Value> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.is_dir()
                && std::fs::read_to_string(p.join("CACHEDIR.TAG"))
                    .is_ok_and(|t| t.contains("cargo"))
        })
        .map(|path| {
            let stale = path.file_name().is_some_and(|n| n.to_string_lossy().contains(".stale-"));
            serde_json::json!({
                "path": path,
                "stale": stale,
                "size_bytes": dir_size(&path),
            })
        })
        .collect();
    out.sort_by(|a, b| a["path"].as_str().cmp(&b["path"].as_str()));
    out
}

/// The report over explicit roots + volume (the spawn_blocking body).
fn optin_dir_json(
    kind: &str,
    detail: serde_json::Value,
    package: &Path,
    volume_folder: &Path,
) -> serde_json::Value {
    serde_json::json!({
        "package": package,
        "volume_folder": volume_folder,
        "state": { "kind": kind, "detail": detail },
    })
}

fn report(
    roots: Vec<PathBuf>,
    root_config: Option<String>,
    keep_config: Option<String>,
    node_modules_config: Option<String>,
    jvm_target_config: Option<String>,
    swift_build_config: Option<String>,
) -> serde_json::Value {
    let volume = builds_volume::resolve_volume_root(root_config);
    let keep_days = builds_volume::effective_keep_days(keep_config);

    let mut workspace_paths: Vec<PathBuf> = Vec::new();
    for r in &roots {
        for ws in builds_volume::discover_workspaces(r) {
            if !workspace_paths.contains(&ws) {
                workspace_paths.push(ws);
            }
        }
    }
    workspace_paths.sort();
    let name_root = name_root();
    let workspaces: Vec<serde_json::Value> = workspace_paths
        .iter()
        .map(|ws| workspace_json(&builds_volume::workspace_status(ws, &volume, &name_root)))
        .collect();

    let folders = if volume.is_dir() { volume_folders(&volume) } else { Vec::new() };

    let mut scan_roots = vec![volume.clone()];
    for r in &roots {
        if !scan_roots.contains(r) {
            scan_roots.push(r.clone());
        }
    }
    let candidates =
        builds_volume::reclaim_candidates(&scan_roots, keep_days, std::time::SystemTime::now());
    let reclaimable_bytes: u64 = candidates.iter().map(|c| c.size_bytes).sum();

    // Phase-4 opt-in ecosystems (#30): reported whether or not the
    // user opted in — the doctor view should show what linking would
    // touch, and the flags say whether the tick will do it.
    let node_modules_opted_in = builds_volume::node_modules_opted_in(node_modules_config);
    let mut nm_packages: Vec<PathBuf> = Vec::new();
    for r in &roots {
        for p in builds_volume::discover_bun_packages(r) {
            if !nm_packages.contains(&p) {
                nm_packages.push(p);
            }
        }
    }
    nm_packages.sort();
    let node_modules: Vec<serde_json::Value> = nm_packages
        .iter()
        .map(|pkg| {
            let st = builds_volume::node_modules_status(pkg, &volume, &name_root);
            let (kind, detail) = match &st.state {
                builds_volume::NodeModulesState::Linked => ("linked", serde_json::Value::Null),
                builds_volume::NodeModulesState::OtherLink(t) => {
                    ("other_link", serde_json::json!(t))
                }
                builds_volume::NodeModulesState::Tracked => ("tracked", serde_json::Value::Null),
                builds_volume::NodeModulesState::Unlinked { size_bytes } => {
                    ("unlinked", serde_json::json!({ "size_bytes": size_bytes }))
                }
                builds_volume::NodeModulesState::Absent => ("absent", serde_json::Value::Null),
            };
            optin_dir_json(kind, detail, pkg, &st.volume_folder)
        })
        .collect();

    let jvm_target_opted_in = builds_volume::jvm_target_opted_in(jvm_target_config);
    let mut jvm_packages: Vec<PathBuf> = Vec::new();
    for r in &roots {
        for p in builds_volume::discover_maven_projects(r) {
            if !jvm_packages.contains(&p) {
                jvm_packages.push(p);
            }
        }
    }
    jvm_packages.sort();
    let jvm_targets: Vec<serde_json::Value> = jvm_packages
        .iter()
        .map(|pkg| {
            let st = builds_volume::jvm_target_status(pkg, &volume, &name_root);
            let (kind, detail) = match &st.state {
                builds_volume::JvmTargetState::Linked => ("linked", serde_json::Value::Null),
                builds_volume::JvmTargetState::OtherLink(t) => ("other_link", serde_json::json!(t)),
                builds_volume::JvmTargetState::Tracked => ("tracked", serde_json::Value::Null),
                builds_volume::JvmTargetState::Unlinked { size_bytes } => {
                    ("unlinked", serde_json::json!({ "size_bytes": size_bytes }))
                }
                builds_volume::JvmTargetState::Absent => ("absent", serde_json::Value::Null),
            };
            optin_dir_json(kind, detail, pkg, &st.volume_folder)
        })
        .collect();

    let swift_build_opted_in = builds_volume::swift_build_opted_in(swift_build_config);
    let mut swift_packages: Vec<PathBuf> = Vec::new();
    for r in &roots {
        for p in builds_volume::discover_swift_packages(r) {
            if !swift_packages.contains(&p) {
                swift_packages.push(p);
            }
        }
    }
    swift_packages.sort();
    let swift_builds: Vec<serde_json::Value> = swift_packages
        .iter()
        .map(|pkg| {
            let st = builds_volume::swift_build_status(pkg, &volume, &name_root);
            let (kind, detail) = match &st.state {
                builds_volume::SwiftBuildState::Linked => ("linked", serde_json::Value::Null),
                builds_volume::SwiftBuildState::OtherLink(t) => {
                    ("other_link", serde_json::json!(t))
                }
                builds_volume::SwiftBuildState::Tracked => ("tracked", serde_json::Value::Null),
                builds_volume::SwiftBuildState::Unlinked { size_bytes } => {
                    ("unlinked", serde_json::json!({ "size_bytes": size_bytes }))
                }
                builds_volume::SwiftBuildState::Absent => ("absent", serde_json::Value::Null),
            };
            optin_dir_json(kind, detail, pkg, &st.volume_folder)
        })
        .collect();

    serde_json::json!({
        "volume": volume,
        "volume_exists": volume.is_dir(),
        "workspaces": workspaces,
        "node_modules_opted_in": node_modules_opted_in,
        "node_modules": node_modules,
        "jvm_target_opted_in": jvm_target_opted_in,
        "jvm_targets": jvm_targets,
        "swift_build_opted_in": swift_build_opted_in,
        "swift_builds": swift_builds,
        "volume_folders": folders,
        "reclaim_candidates": candidates.iter().map(|c| serde_json::json!({
            "path": c.path,
            "size_bytes": c.size_bytes,
            "stale_copy": c.stale_copy,
        })).collect::<Vec<_>>(),
        "reclaimable_bytes": reclaimable_bytes,
        "keep_days": keep_days,
    })
}

/// How long a computed report stays servable without a refresh
/// attempt. The walk it summarizes (volume folder sizes, reclaim
/// scan) took ~2.5 minutes cold on the reference machine — longer
/// than any sane TTL — so expiry does NOT block: a stale report is
/// served immediately while one refresh runs in the background
/// (stale-while-revalidate). Linked state changes on human
/// timescales; the boot warm-up hides the first compute.
const REPORT_TTL: std::time::Duration = std::time::Duration::from_secs(300);

static REPORT_CACHE: std::sync::Mutex<Option<(std::time::Instant, serde_json::Value)>> =
    std::sync::Mutex::new(None);
static REFRESHING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Compute (or reuse) the full report. Shared by the endpoint and the
/// boot warm-up so the cache fills before anyone asks.
async fn cached_report(state: &AppState) -> Result<serde_json::Value, StatusCode> {
    {
        let cache = REPORT_CACHE.lock().unwrap();
        if let Some((at, value)) = cache.as_ref() {
            if at.elapsed() >= REPORT_TTL
                && !REFRESHING.swap(true, std::sync::atomic::Ordering::SeqCst)
            {
                // Serve stale now; refresh behind the response.
                let state = state.clone();
                tokio::spawn(async move {
                    let _ = compute_and_store(&state).await;
                    REFRESHING.store(false, std::sync::atomic::Ordering::SeqCst);
                });
            }
            return Ok(value.clone());
        }
    }
    compute_and_store(state).await
}

async fn compute_and_store(state: &AppState) -> Result<serde_json::Value, StatusCode> {
    let roots = registered_roots(state).await?;
    let root_config = state.pg.get_config(ROOT_KEY).await.map_err(|e| {
        tracing::error!(error = %e, "builds status: root config failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    let keep_config = state.pg.get_config(KEEP_DAYS_KEY).await.map_err(|e| {
        tracing::error!(error = %e, "builds status: keep-days config failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    let node_modules_config = state.pg.get_config(NODE_MODULES_KEY).await.map_err(|e| {
        tracing::error!(error = %e, "builds status: node_modules config failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    let jvm_target_config = state.pg.get_config(JVM_TARGET_KEY).await.map_err(|e| {
        tracing::error!(error = %e, "builds status: jvm target config failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    let swift_build_config = state.pg.get_config(SWIFT_BUILD_KEY).await.map_err(|e| {
        tracing::error!(error = %e, "builds status: swift build config failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    let computed = tokio::task::spawn_blocking(move || {
        report(
            roots,
            root_config,
            keep_config,
            node_modules_config,
            jvm_target_config,
            swift_build_config,
        )
    })
    .await
    .map_err(|e| {
        tracing::error!(error = %e, "builds report task panicked");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    *REPORT_CACHE.lock().unwrap() = Some((std::time::Instant::now(), computed.clone()));
    Ok(computed)
}

/// Warm the report cache at boot (spawned beside the housekeeping
/// loops): the cold walk runs before the first doctor call, not
/// during it. Fail-open — a warm-up failure just means the first
/// request pays the compute.
pub(crate) async fn warm(state: AppState) {
    if let Err(e) = cached_report(&state).await {
        tracing::warn!(status = %e, "builds report warm-up failed; first request will compute");
    }
}

/// `GET /api/builds` — the full read-only builds-volume report.
pub(crate) async fn builds_status(
    State(state): State<AppState>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    Ok(Json(cached_report(&state).await?))
}

/// Drop the cached report after a manual pass changed the filesystem
/// underneath it; the next status read recomputes (and re-warms the
/// cache) instead of serving the pre-pass state for the rest of the TTL.
fn invalidate_report_cache() {
    *REPORT_CACHE.lock().unwrap() = None;
}

/// `POST /api/builds/link` — one linking pass now (the scheduled
/// `builds_link` worker's own `link_once`). Fail-open by design: a
/// config/root read failure is a 500 so the CLI caller sees it, while
/// per-workspace failures stay inside the pass's logged outcome.
pub(crate) async fn builds_link(
    State(state): State<AppState>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    sensei_engine::tasks::builds_link::link_once(&state.pg).await.map_err(|e| {
        tracing::error!(error = %e, "builds link: pass failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    invalidate_report_cache();
    Ok(Json(serde_json::json!({ "ok": true })))
}

/// `POST /api/builds/reclaim` — one reclaim pass now (the scheduled
/// `builds_reclaim` worker's own `reclaim_once`): stale volume copies
/// past `builds_volume.keep_days` are cleared, exactly as the tick
/// would. The CLI confirms with the user before calling this.
pub(crate) async fn builds_reclaim(
    State(state): State<AppState>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    sensei_engine::tasks::builds_reclaim::reclaim_once(&state.pg).await.map_err(|e| {
        tracing::error!(error = %e, "builds reclaim: pass failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    invalidate_report_cache();
    Ok(Json(serde_json::json!({ "ok": true })))
}

/// The builds section for one workspace's health response: linked
/// state for that workspace's repo-root folders. Fail-open — a
/// folder-list failure yields an empty section, never a failed
/// health response (the section is diagnostic; the health numbers
/// are the payload).
pub(crate) async fn workspace_builds_section(
    state: &AppState,
    workspace_id: &uuid::Uuid,
) -> serde_json::Value {
    let folders = match state.pg.list_root_folders_by_workspace(workspace_id).await {
        Ok(f) => f,
        Err(e) => {
            tracing::warn!(error = %e, "workspace builds section: folder list failed");
            return serde_json::json!({ "workspaces": [], "volume": null });
        }
    };
    let roots: Vec<PathBuf> = folders
        .into_iter()
        .filter_map(|f| f["abs_path"].as_str().or_else(|| f["path"].as_str()).map(PathBuf::from))
        .collect();
    let root_config = match state.pg.get_config(ROOT_KEY).await {
        Ok(c) => c,
        Err(e) => {
            tracing::warn!(error = %e, "workspace builds section: root config failed");
            return serde_json::json!({ "workspaces": [], "volume": null, "error": e.to_string() });
        }
    };
    tokio::task::spawn_blocking(move || {
        let volume = builds_volume::resolve_volume_root(root_config);
        let name_root = name_root();
        let mut seen: Vec<PathBuf> = Vec::new();
        let mut workspaces = Vec::new();
        for r in &roots {
            for ws in builds_volume::discover_workspaces(r) {
                if seen.contains(&ws) {
                    continue;
                }
                seen.push(ws.clone());
                workspaces.push(workspace_json(&builds_volume::workspace_status(
                    &ws, &volume, &name_root,
                )));
            }
        }
        serde_json::json!({ "volume": volume, "workspaces": workspaces })
    })
    .await
    .unwrap_or_else(|e| {
        tracing::warn!(error = %e, "workspace builds section task panicked");
        serde_json::json!({ "workspaces": [], "volume": null })
    })
}
