//! Which checkout and branch each result row came from.
//!
//! A row's `file_path` is repo-relative, so in a workspace of several
//! repositories (and, with overlays, of two layers of one) the same path names
//! different files. Every row that carries a node id (`id` or `node_id`) is
//! tagged from one lookup, whatever tool built it.

use std::collections::HashMap;

/// Where one node lives.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Provenance {
    /// The checkout root (a git or standalone folder) holding the file.
    pub checkout: String,
    pub branch: Option<String>,
    /// The file's absolute path.
    pub file: String,
    /// The file's mtime (unix ms) when it was indexed.
    pub indexed_mtime: i64,
}

/// Every node id named by an object in `value` (under `id` or `node_id`).
pub fn node_ids(value: &serde_json::Value) -> Vec<uuid::Uuid> {
    let _ = value;
    vec![]
}

/// Tag every object in `value` whose node id is in `known` with its
/// `checkout` and `branch`.
pub fn annotate(value: &mut serde_json::Value, known: &HashMap<uuid::Uuid, Provenance>) {
    let _ = (value, known);
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn prov(checkout: &str, branch: &str) -> Provenance {
        Provenance {
            checkout: checkout.into(),
            branch: Some(branch.into()),
            file: format!("{checkout}/src/x.rs"),
            indexed_mtime: 1,
        }
    }

    /// Breaking mutation: look only at the top level — callers sit under
    /// `callers`, an impact radius under `reached`, and both stay untagged.
    #[test]
    fn rows_are_tagged_wherever_they_sit() {
        let a = uuid::Uuid::new_v4();
        let b = uuid::Uuid::new_v4();
        let unknown = uuid::Uuid::new_v4();
        let mut v = json!({
            "functions": [{ "id": a.to_string(), "name": "f" }],
            "reached":   [{ "node_id": b.to_string(), "name": "g" }],
            "other":     [{ "id": unknown.to_string() }, { "id": "not-a-uuid" }],
        });
        let mut ids = node_ids(&v);
        ids.sort();
        let mut want = vec![a, b, unknown];
        want.sort();
        assert_eq!(ids, want, "every uuid id, nested or not");

        let known = HashMap::from([(a, prov("/r/main", "main")), (b, prov("/r/lane", "fix/x"))]);
        annotate(&mut v, &known);
        assert_eq!(v["functions"][0]["checkout"], "/r/main");
        assert_eq!(v["functions"][0]["branch"], "main");
        assert_eq!(v["reached"][0]["checkout"], "/r/lane");
        assert_eq!(v["reached"][0]["branch"], "fix/x");
        assert!(v["other"][0].get("checkout").is_none(), "an unknown id is left alone");
    }
}
