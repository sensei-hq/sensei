# Backlog — sensei repo index

How to read this file: open work is tracked as GitHub issues. This
index covers the **sensei repository** (`sensei-hq/sensei`) and
points at `sensei-hq/sensei-core` issues where the work lives there.
The live count is never frozen here — run
`gh issue list --state open` in both repos. A separate
workspace-level backlog lives outside these repos
(`sensei-hq/docs/backlog.md`); reconciling the two is sensei #17's
remaining work.

This file is the re-triage of the pre-split burndown
(`sensei-core/docs/roadmap/08-issue-burndown.md`, waves 0–11), the
2026-10-27 baseline, the UI walk, and the gap register
(`sensei-core/docs/roadmap/06-gaps.md`), audited against code on
2026-12-12 (sensei #18, openspec `burndown-retriage`). Tables are in
burndown wave order. Cross-repo references are plain repo paths.

## Still true — filed or tracked

| Wave | Item | Issue |
|---|---|---|
| 0 | #240 production metrics push; #301 sign-in→sync live proof | sensei #19 — verified + closed 2026-12-18 (ok tick 18:14, marks advanced; stable Sensei HQ signing) |
| 0 | #184 (= archive #582) `sync_status` producer | core #5 — fixed by core `archive-defect-fixes` (core-v0.29.8) |
| 3 | #293 steps 2–3: rokkit-first screens, dead code | shipped v0.29.11 (#41) |
| 3 | #139 rokkit Toggle focus guard workaround (also UI walk 2) | shipped v0.29.9 (#42) |
| 3 | #292 markdown adapter for indexer v2 (doc drift) | shipped core-v0.29.13 (#17) |
| 3 | #149 communities: Leiden/Louvain decision | core #16 |
| 3 | #199 Linux keychain tests + headless decision | core #18 |
| 3 | #284 blank-capture closure (user signing step) | sensei #43 |
| deferred | Builds volume as a senseid feature (isolated build dirs, linking, reclaim) — after backlog clears | sensei #61 |
| 5 | #281 Zed threads >64MB streaming parse | shipped core-v0.29.11 (#19) |
| 5 | #342 library site discovery (`.well-known`) | core #21 |
| 5 | #258 schema `module` field (pin target struct first) | core #20 |
| 5 | #123 leftovers: WebKit e2e project (not-applicable); B4 copies (none exist) | shipped v0.29.13 (#47) |
| 6 | Undescribed cluster #147 #148 #174 #192 #229 #272 | core #22 |
| 7 | Confidence chain #159/#160/#158 + M-7/M-8/M-9 | sensei #22 |
| 8 | Epics umbrella — 21 numbers, descriptions lost in split | sensei #49 |
| 9 | Full re-index | core #23 |
| 10 | #275 SCIP engines (Java/Python/C#) | core #24 |
| Baseline | Unwatched repositories read as `behind` | shipped core-v0.29.9 (`not_watched`) |
| Baseline | Ambiguous library name → bare 500 (type as 409) | shipped v0.29.7 (409; core-v0.29.9 typed error) |
| Baseline | `dbd reconcile` misses function-body drift (external: dbd) | core #27 |
| UI walk 3 | Root-removal progress streaming | shipped v0.29.8 (#45) |
| UI walk 4 | Libraries "sensei will wrap" copy | shipped v0.29.8 (#46) |
| UI walk 9 | Svelte component indexed as a symbol | shipped core-v0.29.10 (#26) |
| Archive | #583 Playwright kernel (describe or drop) | closed undescribable v0.29.12 (#48) |
| Archive | #588 common bar B1–B9 harness (spec 28) | core #28 |
| Gaps | G-FUN-1 CI/DORA puller | sensei #50 |
| Gaps | G-FUN-2 shared-tracker dedup | sensei #51 |
| Gaps | G-FUN-4 invite/revocation email | sensei #52 |
| Gaps | G-FUN-5 retention/deletion rules | sensei #53 |
| Gaps | G-OPS-3 error monitoring + backup plan | sensei #54 |

Wave 8 numbers verbatim (burndown:346): #43, #44, #45, #46, #47,
#81, #91, #102, #105, #108, #111, #114, #115, #121, #122, #131, #239,
#241, #266, #268, #39. Struck in the burndown as shipped: #116, #119.

### Wave 8 disposition (sensei #49, 2026-12-12)

Method: git history in both repos, burndown/backlog indices,
code today. Verdicts: shipped (evidence) | tracked (pointer) |
undescribable (empty search recorded). None still-true — no
replacement issues filed.

| # | What it was | Verdict | Evidence |
|---|---|---|---|
| #39 | Project-logs diagnostics surface (Rev-2 analysis) | shipped | Logs screen over GET /api/logs (b77ecd220); named in 3d2a407c7 |
| #43 | Blank-capture closure | tracked | sensei #43 (open; needs a user signing step) |
| #44 | Ambiguous library name → 409 with remedy | shipped | v0.29.7 (Batch 7) |
| #45 | Root-removal progress streaming | shipped | v0.29.8 (Batch 8) |
| #46 | Libraries "sensei will wrap" copy | shipped | v0.29.8 (Batch 8) |
| #47 | Leftovers: WebKit e2e project; B4 reviewer copies | tracked | sensei #47 (open; user's call) |
| #81 | Website /sensei refresh (Dōjō section held) | tracked | website repo PR #42 (open) |
| #91 | Dōjō governance authoring surface | shipped | T2 spec f4000c5fd; #90–97 batch 2961b330; F4 #114 lineage |
| #102 | PgStore sessions + events CRUD | shipped | 9bd7930bd |
| #105 | F3 rich run detail from federated segments | shipped | 3797bb3f8 |
| #108 | Code-graph idempotency (D1–D6) + FQN symbol-table rebuild | shipped | a0e0fbdc (merge, Phases 1–7) |
| #111 | PgStore index_errors CRUD | shipped | 6d54ffdde |
| #114 | F4 project constitution wire shape + preview + federation | shipped | fbf6c0f8b and siblings |
| #115 | F5 personal contributions (`/you/contributions` + adopt) | shipped | 3156f0b08 |
| #121 | Memories/evidence/links, recommendations, communities, reasoning-traces CRUD cluster | shipped | 085300498 |
| #122 | Same CRUD cluster; dbd 0.27.3 adoption | shipped | 085300498; 0bc77f6e6 |
| #131 | Same CRUD cluster | shipped | 085300498 |
| #239 | No description survives anywhere | undescribable | Searches recorded: git log `--grep` for `#239` / `(#239)` / `239` in both repos plus docs grep — only the umbrella lists |
| #241 | Sign-in describes the product, not fixture numbers | shipped | caa22dee5; checkpoint 442ccd515 ("done") |
| #266 | No description survives anywhere | undescribable | Searches recorded: git log `--grep` for `#266` / `(#266)` / `266` in both repos plus docs grep — only the umbrella lists |
| #268 | Repo diagrams / schema ER lens in the dōjō (slices 1–6) | shipped | f4ad22d47 (slice 6, gates green) |

## Existing opens (dispositioned, unchanged)

- sensei #11 — Linux workspace window. Needs a Linux prod build to
  verify; stays open.
- sensei #15 — ISSUE-07 bootstrap umbrella. Blocked by #11.
- sensei #17 — ISSUE-09 docs drift. This index is part of its
  single-owner/live-count fix; the workspace-backlog overlap keeps
  it open.
- sensei #24 — ISSUE-18 duplicated test suites. Separate batch.
- sensei #25 — ISSUE-19 marketplace/homebrew/website sync unverified.
- core #4 — ISSUE-16 missing pattern/trace/governance/library/cost
  stores DDL. Phase 6 epic, tracked there.

## Shipped (recorded so they are not re-filed)

#187 e2e typecheck, #283 keychain prompt, #278 verdicts, #304
swallowing write helpers (`tryPut`/`tryDelete`/`tryPost` remain,
api.ts:121ff), #294 PKCE flow keying, #191 kavach 1.3.2, #336
single-pass transcript parse, #125 scoped ingest, #282 Developer ID
signing + notarization, #246 doc indexing slices, #146 external/local
classifier, #152 local `mod` resolver, #156 architecture metrics,
#254 JPA shapes, both 0.27.0 workspace-design items, baseline
`get_duplicates` precompute, UI walk 5/6/8, #133 app half (glyphs),
codemap packages/codemap step 3. Evidence per item: design.md of
openspec `burndown-retriage` (sensei repo).

## Completeness appendix (grouped rows)

- Wave 0b (release from main tags): shipped, proven in v0.19.0.
- Wave 0c (CodeQL alerts): shipped in code (SSRF fix 9381ec2e);
  the burndown's "Open: 1" was pre-split alert bookkeeping.
- Wave 1 (#271/#269/#144 + data prune): shipped, verified on live
  data 2026-10-19; #144 closed in Wave 3.
- Wave 2 (decisions only): all decided 2026-10-19. #138 (prune
  `project:` namespaces after Wave 9) rides core #23; #50/#150 are
  deferred-with-trigger decisions, recorded here as deferred.
- Wave 4 (#204/#183/#142/#172/#195): shipped, each closed in the
  burndown text with commits.
- Wave 5 #161 typed rows: shipped (acceptance met pre-split).
- Wave 5 Instruments residuals (command-less zed servers; Health
  not-connected seconds): still true, minor — rides sensei #41.
- Baseline "19 write tools": user's call (scratch workspace),
  recorded not filed.
- UI walk 1 (sync list grouping): shipped. UI walk 7 (settings
  window): shipped. UI walk 10 ("runs in" filter): shipped.

## Stale-superseded (owner named)

- #133 dojo half, #132 dojo typography, #297 dojo `#error` fragment,
  R5c Microsoft sign-in, baseline dōjō-screens item: the dojo app
  left both repos in the split — relay repository.
- #330 terms/privacy pages: merged pre-split, lost in the split —
  relay repository pointer.
- G-SEC-4 relay gates fail-open: built 2026-10-21; live proof rides
  relay releases — relay pointer.
- Archive #589 crew FK: relay DDL left core in ea1bea36 — relay
  pointer (core #5 record agrees).
- Baseline Layers-freeze: surface retired. Baseline ResizeObserver:
  deliberately viewBox-only (ChartCanvas.svelte).
- #276/#237 as stated: Python/C# adapters shipped; the live
  remainder is core #24 (#275).

## Gap register mapping (`06-gaps.md`, code-checked 2026-11-03)

Covered by open issues: M-7/M-8/M-9 → sensei #22; G-MEM-* →
sensei #23; G-SEC-2 → sensei #20; G-FUN-3 → sensei #21; G-OPS-1/F-3
→ sensei #19; G-PATTERN-STORE, G-TRACE-STORE, G-TRACE-TOOL,
G-GOV-AUDIT, G-LIB-WRAP, G-DOJO-AUDIT, G-IMPACT-TEST, G-BILLING-DATA,
G-COST-LEDGER → core #4. Filed by this re-triage: G-FUN-1/2/4/5,
G-OPS-3 (table above). Register-tracked, not filed blind (the
register stays their home): C-16–C-25, ACP-1–6, T-1, D-11, D-13,
P-5, A-2, C-11–C-13, G-2. Done in the register: G-SEC-1, G-SEC-3,
G-SEC-5, G-OPS-2, D-12, C-14, C-19, T-2, A-1, G-1.

## Evidence homes

- Burndown (waves, ranking, per-item status): sensei-core
  `docs/roadmap/08-issue-burndown.md`.
- Gap register: sensei-core `docs/roadmap/06-gaps.md`.
- Core index (area view): sensei-core `docs/backlog.md`.
- This re-triage's audit table: sensei openspec
  `changes/burndown-retriage/design.md`.
