# Design: fix-core-dir-detection

## Context

After the 2026-12-04 split, the public `sensei` shell keeps test helpers that read the core's schema from the pinned tag. Three helpers decide where the core lives: `coreDirFor`/`schemaDirFor` in `packages/testing/core-dir.js` (also imported by `app/vitest.config.ts` to set `SENSEI_CORE_DIR` and by the e2e harness), `coreDir` in `packages/testing/core.ts` (reads `SENSEI_CORE_DIR`), and the bash guard at the top of `scripts/fetch-core.sh`. Only the marker-bearing checkout is the core; every consumer reads `.core`. The same marker is enforced in `core.ts` `coreDir()` (which currently checks only `database/`), in `coreDirFor`/`schemaDirFor`, and in `fetch-core.sh`; `schemaDirFor` additionally requires `.core/database/design.yaml` in the consumer case so a bare `.core` folder fails by name. See `proposal.md` for the motivation and `specs/core-detection/spec.md` for the contract.

## Goals / Non-Goals

**Goals:**

- `coreDirFor`, `schemaDirFor`, and `fetch-core.sh` agree: the core is the presence of `database/design.yaml`.
- A shell checkout with a stray `database/` (backup dumps, editor artifacts) resolves to `.core` and `make fetch-core` fetches instead of short-circuiting.
- `bun run test:unit` goes green in a checkout that previously failed the `schemaDirFor`, folder-role, and tracker-metric specs.
- The existing "missing core names the fix" behavior is preserved (thrown error naming `fetch-core`).

**Non-Goals:**

- Deleting or moving the stray `database/` leftover; the fix must make it harmless, not require cleaning it.
- Changing which schema the specs read (still the pinned tag at `.core`) or the `SENSEI_CORE_DIR` override mechanism in `core.ts` (unchanged; only its internal `database/` check aligns to the marker).
- Touching `crates/`, the daemon, the app UI, marketplace, or homebrew.

## Decisions

- **Marker: `database/design.yaml` (file) over `database/` (directory).** `design.yaml` is the core's schema source of truth, exists only in a real core checkout, and the failing specs already assert on it. Alternatives considered: (a) require `database/ddl/` — weaker, leftovers can contain it; (b) git-based check (`git remote get-url` / branch) — slower, brittle in tarballs and worktrees; (c) delete the stray folder — destructive to backup data and hides the logic bug. The file marker is deterministic and matches what the specs themselves assert.
- **Keep the `schemaDirFor` "is the core" test's shape, add the marker file.** Its tmp case creates an empty `database/` and expects itself; with the new rule that case must write an empty `database/design.yaml` first. This preserves the test's intent ("a real core resolves to itself") while pinning the rule.
- **Align `core.ts` `coreDir()` and `schemaDirFor` to the same marker.** `coreDir()` currently checks only `database/` and must require `database/design.yaml` under `SENSEI_CORE_DIR` too, or the folder-role and tracker-metric specs keep passing against the wrong tree. `schemaDirFor` checks the marker in both branches (self and `.core`); a `.core/database/` without the marker fails by name.
- **Apply the same guard in bash (`[[ -f database/design.yaml ]]`) and in `fetch-core.sh`'s `CORE_DIR` validation** so the script stops saying "this checkout is the core" for stray folders too.

## Risks / Trade-offs

- [Risk] A stale local `.core` clone masks a rule regression locally. → Mitigation: after the fix, remove `.core` and re-run `make fetch-core` to prove the fetch path, then run the three specs.
- [Risk] The dojo imports `core-dir.js` as well; changing it could affect dojo test setup. → Mitigation: keep the exported names and error text identical; dojo has no stray-`database/` classification to fix, and its `.core` path behavior is unchanged when no stray folder exists.
- [Trade-off] Two places still encode the marker (JS + bash) and can drift. → Mitigation: both check the same one file; a comment in each names the other.
