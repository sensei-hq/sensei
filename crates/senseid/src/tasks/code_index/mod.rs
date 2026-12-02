//! The worker half of the indexer: everything that reads the indexer's inputs
//! from the store or writes its results back. The indexer itself takes data in
//! and returns data (architecture step 8); these modules run it and keep the
//! graph's tables.
//!
//! - `pipeline`: stages 1-3 (repositories, folders, files, manifests, libraries)
//!   and the per-file index-and-write, with the per-repo world it reads.
//! - `persist`: nodes, edges and call sites, and reading them back.
//! - `reconcile`: dropping what a file no longer states.
//! - `workspace`: the workspace a scanned repository belongs to.
//! - `community`: community detection over the stored graph.
//! - `ef_core`: the EF Core schema derived from stored C# symbols.
//! - `libraries`: a library's manifest and a dependency's library, written.

pub mod community;
pub mod ef_core;
pub mod libraries;
pub mod persist;
pub mod pipeline;
pub mod reconcile;
pub mod workspace;
