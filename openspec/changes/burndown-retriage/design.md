# Design: burndown-retriage

Evidence base: the 2026-12-12 audit of `08-issue-burndown.md` (waves
0–11, baseline, UI walk) against sensei + sensei-core HEAD and live
`gh` state, depth-reviewed 2026-12-12 (13 spot-checks; corrections
folded in). Verdicts below are the rows `docs/backlog.md` will carry.
Tables are in **burndown wave order** (ranking preserved, #18).

## Verdicts

### Still-true, issue exists

| Item | Existing issue | Evidence |
|---|---|---|
| Wave 0 #240 metrics push; Wave 3 #301 sign-in→sync | sensei #19 | `user_plane.rs:710`; election semantics `dojo_sync.rs:19`; prod proof absent per #19 |
| Wave 0 #184 `sync_status` (= archive #582) | core #5 → fixed by companion core change | setter dead (`memberships.rs:204`); literal at `dojo_sync.rs:459`; DDL comment admits no writer |

### Still-true, file in this change

| Item (wave order) | Repo | Evidence |
|---|---|---|
| Wave 3 #293 steps 2–3 (rokkit-first, dead code) | sensei | Step 1 shipped (`Screen.spec.svelte.ts:50`); steps 2–3 unevidenced |
| Wave 3 #139 rokkit Toggle focus guard | sensei | present-tense workaround `observatory-nav.ts:82` |
| Wave 3 #284 blank captures closure | sensei | harness shipped (`shot.ts:69`); needs user `dev-signing-cert` + grant |
| Wave 3 #292 markdown adapter (v2) | core | no markdown in v2 registry (`lang/mod.rs:450` `all_adapters()`); the v1 doc processor exists and works (`tasks/processors/doc.rs:7` extracts sections/links/mentions) — the still-true remainder is the v2 markdown adapter feeding doc-drift on the v2 graph, not a stub |
| Wave 3 #149 communities (Leiden/Louvain decision) | core | no Leiden implementation — label propagation used, `parent_id` adjacency kept (`community.rs:224`); "Leiden" survives only in a DDL comment (`communities.ddl:21`) |
| Wave 3 #199 Linux keychain | core | Linux keyring tests `ignore`d (`gateway_keys/mod.rs:207`); no headless decision |
| Wave 5 #281 Zed >64MB streaming | core | whole-blob decompress+reject (`zed.rs:124`), 16MiB cap (`zed.rs:32`) |
| Wave 5 #342 library site discovery (`.well-known`) | core | no discovery code in core crates (only unrelated "well-known directories" prose, `foundation/util.rs:5`) |
| Wave 5 #258 `module` field | core | target struct unpinned post-split: burndown's field list (identity/generated/predicate/checks) matches no current struct — `SchemaFact` (`facts.rs:1137`) has none of them. Issue asks to pin-then-implement |
| Wave 6 undescribed cluster #147 #148 #174 #192 #229 #272 | core umbrella | no description survives anywhere in either repo |
| Wave 8 epics (21 open numbers, verbatim below) | sensei umbrella | burndown lists numbers only; descriptions lost in split |
| Wave 9 full re-index | core | no execution evidence; checkpoints still defer to it |
| Wave 10 #275 SCIP epic (java/python/dotnet) | core | only Rust+TS engines (`rust/compiler.rs:33`, `ts_compiler.rs:26`) |
| Baseline: unwatched repos read `behind` | core | `metric_status.ddl:164` fallthrough, no watched-root check |
| Baseline: `dbd reconcile` function-body drift | core (external owner dbd) | no fix commit/issue in dbd; core pins dbd v0.27.10 |
| Baseline: ambiguous library → bare 500 | sensei | store refuses (`library.rs:813` core); handlers map all to 500 (`libraries.rs:217/:232/:259`) |
| UI walk 3: root-removal progress | sensei | `root-removal.svelte.ts:68` busy-bool only, no SSE |
| UI walk 4: libraries "will wrap" | sensei | `LibrariesSection.svelte:48` unchanged copy |
| UI walk 9: Svelte component symbol | core | emitted as `Module` (`svelte.rs:91`, pinned :282) |
| #123 leftovers: WebKit e2e; B4 copies | sensei | no WebKit browser project in `playwright.config.ts:10` (a WebKit mention exists as text at `helpers.ts:178`); B4 copy deletion is the user's call |
| Archive #583 Playwright kernel | sensei | core audit: no harness in core; `app/` is sensei's (`repos.toml:40`). Filed describe-or-drop |
| G-FUN-1 (#316) CI/DORA puller | sensei | `06-gaps.md:98`, no counterpart in either repo |
| G-FUN-2 (#317) shared-tracker dedup | sensei | `06-gaps.md:99` |
| G-FUN-4 (#319) invite/revocation email | sensei | `06-gaps.md:101` |
| G-FUN-5 (#320) retention/deletion rules | sensei | `06-gaps.md:102` |
| G-OPS-3 (#321) error monitoring/backup | sensei | `06-gaps.md:103` |

Wave 8 verbatim (burndown:346): #43, #44, #45, #46, #47, #81, #91,
#102, #105, #108, #111, #114, #115, #121, #122, #131, #239, #241,
#266, #268, #39 — 21 open numbers. Struck in the burndown as closed:
#116, #119 (create-flow retired; invites + GitHub-org provisioning
shipped, R5 is #308-era relay work).

### Shipped (recorded, no issue)

#187 (`app/package.json:11` e2e typecheck in `check`), #283
(`running_since` + approve endpoint `auth.rs:1013`), #278
(`verdict_classifier.rs:195/:518`), #304 (swallowing helpers gone;
only `tryPut` api.ts:123 / `tryDelete` :137 / `tryPost` :169 remain,
governed by the :121 comment), #294 (`PendingFlows` keyed map
`auth.rs:51`, test :1418), #191 (kavach 1.3.2), #336 (single-pass
parse `claude.rs:95`), #125 (scoped ingest
`transcript/mod.rs:824/:879`), #282 (Developer ID + notarize
`release.yml:140`), #246 (doc slices in HEAD), #146
(`import_target.rs:126/:331`), #152 (`resolve.rs:393`), #156
(tier-1 + shape metrics, 8 seeded), #254 (JPA shapes
`java/mod.rs:635`), 0.27.0 both halves (`dbd_import.rs:44`,
`adapters/manifest/dbd.rs:42`), baseline `get_duplicates`
(precomputed, `complexity.rs:51`), UI walk 5 (local `Switch.svelte`),
6 (shared `Rail.svelte`), 8 (split scroll regions), #133 app half
(`glyphs.ts:23`), codemap step 3 (`packages/codemap/` per gap
register G-1 closed 2026-11-03).

### Completeness appendix (grouped rows, burndown's own evidence)

| Group | Verdict | Evidence |
|---|---|---|
| Wave 0b (release from main tags) | shipped | burndown: "done, proven in v0.19.0" |
| Wave 0c (CodeQL alerts) | shipped in code | SSRF fixed 9381ec2e (burndown:57 "Open: 1 (#1)" is the alert-age remainder on main, pre-split bookkeeping) |
| Wave 1 (#271/#269/#144 + data prune) | shipped | burndown status 2026-10-19 "built and verified on live data"; #144 closed Wave 3 |
| Wave 2 decisions | decided (no code) | all decided 2026-10-19; successors verdicted in their waves. #138 (prune `project:` after Wave 9) rides the Wave 9 issue; #50/#150 deferred-with-trigger recorded as deferred decisions |
| Wave 4 (#204/#183/#142/#172/#195) | shipped | each closed in burndown text with commits |
| Wave 5 #161 typed rows | shipped | "All acceptance met; closes when next release runs it" — many releases since |
| Wave 5 Instruments residuals (zed servers command-less; Health not-connected seconds) | still-true, minor | recorded verbatim in the index under Wave 5; no separate issue (rides #293 steps work) |
| Baseline: 19 write tools | user decision pending | burndown:392 "the user's call: a scratch workspace" — recorded, not filed |
| Baseline: dōjō screens | stale-superseded | dojo app left both repos (relay) |
| UI walk 1 (sync list grouping) | shipped | done ebcfe469/f5eaa279; installed via releases since |
| UI walk 2 (rokkit switch thumbs) | still-true (upstream) | rides the #139 rokkit-guard issue filed here |
| UI walk 7 (settings sidebar window) | shipped | done 05cfbca c/burndown:414 |
| UI walk 10 ("runs in" filter) | shipped | done 3b8017ed |

### Stale-superseded (recorded with owner)

#133 dojo half + #132 + #297 + R5c: dojo app left both repos
(relay). #330 terms pages: merged pre-split, lost in split → relay
repo pointer. G-SEC-4 (relay gates fail-open): built 2026-10-21
(`06-gaps.md:94`), live proof rides relay releases → relay pointer.
Baseline Layers-freeze: surface gone. Baseline ResizeObserver:
deliberately viewBox-only (`ChartCanvas.svelte:11`). #276/#237 as
stated: adapters shipped (`python/mod.rs:35`; PythonAdapter in
registry `lang/mod.rs:459`, CSharp at :455); compiler-grade
remainder is the #275 issue filed here. Core #5's #589 (crew FK):
relay DDL left core in `ea1bea36` → relay pointer. G-SEC-5 and
G-OPS-2: done per `06-gaps.md:95/:97` (#313/#315 closed pre-split).

### Existing open issues (dispositioned, unchanged)

Sensei #11 (Linux window — needs Linux prod build; stays open),
#15 (bootstrap umbrella — blocked by #11; stays), #17 (ISSUE-09
docs drift — this index is part of its single-owner/live-count fix;
the workspace-backlog overlap below keeps it open), #24 (suite
dedup — separate future batch), #25 (marketplace sync unverified —
stays). No new rows filed for these; the index lists them once
under "existing opens" so the page is complete.

### Gap register (06-gaps.md) mapping

Covered by open issues: M-7/M-8/M-9 + Wave 7 chain → sensei #22
(its body names all five — no separate Wave 7 core filing);
G-MEM-* → sensei #23; G-SEC-2 → sensei #20; G-FUN-3 → sensei #21;
G-OPS-1/F-3 → sensei #19; G-PATTERN-STORE/G-TRACE-STORE/
G-TRACE-TOOL/G-GOV-AUDIT/G-LIB-WRAP/G-DOJO-AUDIT/G-IMPACT-TEST/
G-BILLING-DATA/G-COST-LEDGER → core #4. Filed here: G-FUN-1/2/4/5,
G-OPS-3 (table above). Register-tracked, not filed blind (the
register was code-checked 2026-11-03 and stays their home):
C-16–C-25, ACP-1–6, T-1, D-11, D-13, P-5, A-2, C-11–C-13, G-2.
Done in-register: G-SEC-1, G-SEC-3, G-SEC-5, G-OPS-2, D-12,
C-14, C-19, T-2, A-1, G-1.

### Archive-range dispositions (#572–#592)

#582 = #184 (companion core change fixes under the #582 name).
#583 → sensei issue filed here; #589 → relay pointer. The companion
core change's close of core #5 carries the same record; tasks here
add a cross-check comment on core #5 pointing at the sensei #583
issue so the two repos agree.

## Doc shape and side mechanics (settled now)

- **Two backlogs, stated plainly.** A workspace-level
  `sensei-hq/docs/backlog.md` exists outside both repos (and
  `AGENTS.md` says "start with docs/backlog.md"). The new
  `sensei/docs/backlog.md` indexes **sensei-repo issues only**;
  its header says so and points at the workspace file. That
  overlap is exactly what sensei #17 (ISSUE-09) tracks — this
  change does not silently create a second unmarked backlog.
- **House style:** follow sensei `docs/CHECKPOINT.md` — no YAML
  frontmatter, `# Title`, short sections. (Core's backlog has
  frontmatter; sensei's docs do not — CHECKPOINT.md is the model.)
- **Gate reality:** `make check-doc-links` (Makefile:206, in
  `test-fast`) validates relative links in **tracked** docs files
  only (`scripts/check-doc-links.py:43`). The new file must be
  `git add`ed before the gate sees it (normal commit flow), and
  cross-repo references stay plain repo-path text — unchecked by
  design, stated in the doc.
- **Ranking:** tables in wave order; every filed issue body carries
  a `Wave: N` line (+ register ID where applicable) per #18's
  "filed with burndown ranking".

## Filing mechanics

`gh issue create` in each repo; title `[burndown] <item>`; body =
wave/rank, item, evidence file:line, source doc section, "filed by
burndown-retriage (sensei #18)". Numbers written into the doc after
creation, before the PR. Umbrellas (Wave 6 core, Wave 8 sensei)
list every number verbatim.
