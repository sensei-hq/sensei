# Proposal: fix-core-dir-detection

## Why

Three shell specs fail after the split whenever a stray `database/` directory sits in the shell checkout (backup dumps, editor leftovers) and no `.core` is link: `coreDirFor` classifies any `database/` presence as "this checkout is the core", so the shell reads its own empty `database/` instead of the pinned core, and `scripts/fetch-core.sh` exits "this checkout is the core" without fetching anything. A fresh clone is green; any checkout that once rebuilt a backup goes red and the error names the schema file, not the cause.

## What Changes

- Strengthen the core marker in `packages/testing/core-dir.js` (`coreDirFor`/`schemaDirFor`), `packages/testing/core.ts` (`coreDir`), and `scripts/fetch-core.sh` to require the core's `database/design.yaml`, not mere `database/` existence.
- Update the `schemaDirFor` unit test whose "is the core" case creates an empty `database/` (it encoded the weak check) to create the marker file.
- No behavior change for a true core checkout or a shell checkout with `.core` linked; only the misclassification goes away.

## Capabilities

### New Capabilities

- `core-detection`: how shell test tooling decides whether the current checkout is the core and which directory holds the pinned core schema, including the fail-by-name path when no core is present.

### Modified Capabilities

- None (fresh OpenSpec root; no specs exist yet).

## Impact

- Affected code: `packages/testing/core-dir.js`, `packages/testing/core.ts` (`coreDir` aligns to the same marker), `app/e2e/lib/schema-dir.spec.ts`, `scripts/fetch-core.sh` (bash guard only), `app/vitest.config.ts` (verify it sets `SENSEI_CORE_DIR` from this helper).
- No API, schema, or version change. Untouched: `crates/`, `app/src/`, `marketplace/`, `homebrew/`.
