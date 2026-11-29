//! Gathers the facts for the `index` block from the store, the task queue and
//! the watcher, and tags the response's rows with their checkout and branch.

use std::path::Path;

use crate::code_read::envelope::{self, IndexFacts};
use crate::code_read::provenance;
use crate::code_read::scope::CodeScope;
use crate::db::pg_store::PgStore;
use crate::tasks::queue::TaskQueue;
use crate::watcher::root_watcher::RootWatcher;

/// How many pending files the block lists by name.
const PENDING_SAMPLE: i64 = 20;

/// Tag `response`'s rows and return the `index` block for a read served from
/// `scope` that `found` something or not.
pub async fn index_report(
    pg: &PgStore,
    queue: &std::sync::Arc<TaskQueue>,
    scope: &CodeScope,
    response: &mut serde_json::Value,
    found: bool,
) -> Result<serde_json::Value, String> {
    let known = pg.node_provenance(&provenance::node_ids(response)).await?;
    provenance::annotate(response, &known);
    let mut returned: Vec<(String, i64)> =
        known.values().map(|p| (p.file.clone(), p.indexed_mtime)).collect();
    returned.sort();
    returned.dedup();
    let stale = envelope::stale_files(&returned);

    let roots = pg.checkout_roots(&scope.folder_ids).await?;
    let (watch, health) = {
        let watcher = RootWatcher::instance(queue.clone())
            .lock()
            .map_err(|e| format!("index_report: watcher lock poisoned: {e}"))?;
        let at = scope.checkout.as_deref().filter(|c| !c.is_empty());
        (at.map(|c| watcher.watch_state_of(Path::new(c))), watcher.health())
    };
    let mut extra: Vec<String> = queue.pending_index_paths(&roots).await.into_iter().collect();
    for root in &roots {
        extra.extend(health.unflushed_under(Path::new(root)));
    }
    let (pending_count, pending_sample) =
        pg.pending_files_in_scope(&scope.folder_ids, &extra, PENDING_SAMPLE).await?;
    let (parsed_files, as_of) = pg.scope_index_summary(&scope.folder_ids).await?;

    Ok(envelope::build(&IndexFacts {
        scope,
        pending_count,
        pending_sample,
        stale,
        watch,
        as_of,
        parsed_files,
        found,
    }))
}
