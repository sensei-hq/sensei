//! Tool facts shared by the MCP server and the daemon, so neither crate has to
//! depend on the other to agree on them.

/// Tools that read the code graph. Their scope follows the checkout the
/// caller's cwd sits in: the MCP server sends that checkout, and the daemon
/// reads a linked worktree instead of the main checkout when it is one
/// (`openspec/changes/add-worktree-overlay-index`, phase 2).
pub const CODE_GRAPH_TOOLS: &[&str] =
    &["search", "context_pack", "get_symbol", "get_callers", "get_callees", "get_impact"];
