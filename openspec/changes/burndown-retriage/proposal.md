# Proposal: burndown-retriage

## Why

Sensei #18 (ISSUE-10): the pre-split burndown (`sensei-core/docs/roadmap/08-issue-burndown.md`,
waves 0–11), the gap register (`06-gaps.md`, G/M/C/F/P/T/D rows), the
2026-10-27 baseline, and the UI-walk list have no counterpart in the
post-split repositories. A 2026-12-12 audit verdicted every item
against current code in both repos plus live `gh` state. This change
lands that verdict as the sensei-side index and files every
still-true item that has no issue yet. The core half (core #5 defect
fixes) is the companion change `archive-defect-fixes` in sensei-core.

Audit summary (2026-12-12, evidence in design.md):

- **Shipped** (no counterpart needed; recorded here so nobody
  re-files them): #187, #283, #278, #304, #294, #191, #336, #125,
  #282, #246, #146, #152, #156, #254, both 0.27.0 workspace-design
  items, baseline `get_duplicates`, UI-walk 5/6/8, #133 app half.
- **Stale-superseded** (dojo/relay split or retired surface):
  #133 dojo half, #132, #297, R5c, baseline Layers-freeze and
  ResizeObserver items, #276/#237 as stated (adapters shipped; the
  live remainder is #275). #330 (terms pages) was lost in the split
  and belongs to the relay repository — recorded, not filed here.
- **Still-true with an existing issue**: #240 + #301 → sensei #19;
  #184 `sync_status` → core #5, fixed by the companion core change.
- **Still-true without an issue** → filed by this change:
  - sensei: #293 (steps 2–3 screen structure), #139 (rokkit focus
    guard workaround), #284 (user signing-cert step), baseline
    ambiguous-library 500→409, UI-walk 3 (root-removal progress),
    UI-walk 4 (libraries "will wrap"), #123 leftovers (WebKit e2e;
    B4 reviewer-copy deletion stays the user's call), archive #583
    Playwright kernel (describe-or-drop), Wave 8 epics umbrella
    (21 open numbers verbatim, descriptions lost in split; #116/#119
    struck as shipped), gap rows G-FUN-1, G-FUN-2, G-FUN-4, G-FUN-5,
    G-OPS-3.
  - core: #149 (Leiden decision), #292 (markdown adapter), #199
    (Linux keychain tests + headless decision), #281 (Zed streaming
    parse), #258 (`module` field — target struct unpinned, issue
    asks to pin first), #342 (library site discovery), Wave 9 (full
    re-index), #275 (SCIP epic), baseline
    unwatched-repos-read-as-`behind`, UI-walk 9 (Svelte component
    symbol), Wave 6 undescribed cluster (#147 #148 #174 #192 #229
    #272 — describe-or-drop), baseline `dbd reconcile` drift
    (external dbd owner; tracked from core). Wave 7 (#159/#160/#158)
    is NOT re-filed: sensei #22 already covers it plus M-7/M-8/M-9;
    the index points there.

## What Changes

- New `docs/backlog.md` in sensei: the re-triage index.
  - Header: issues are tracked on GitHub (sensei + sensei-core);
    the live count is `gh issue list --state open` — **no frozen
    total in the file** (the failure mode ISSUE-09 names).
  - One verdict row per burndown wave (0–11, grouped rows for the
    waves the burndown itself closes), per baseline open item, per
    UI-walk item, and per gap-register row: shipped (evidence
    file:line or commit), still-true (issue number), or
    stale-superseded (reason + owning repo). Tables stay in wave
    order (burndown ranking preserved, per #18); existing opens
    (#11, #15, #17, #24, #25) are dispositioned in one section,
    unchanged. The header states scope plainly: this file indexes
    sensei-repo issues; the workspace-level `sensei-hq/docs/backlog.md`
    is separate (that overlap is sensei #17's remaining work).
  - Wave 8's 21 epic numbers and Wave 6's undescribed six are listed
    verbatim under their umbrella issues — not silently dropped.
  - Cross-repo pointers to the core burndown + gap register (the
    evidence homes), so this file stays an index, not a copy.
- File the still-true issues listed above in sensei and sensei-core
  (via `gh issue create`), each citing its burndown/gap/baseline
  source and the audit evidence; write the returned numbers into
  `docs/backlog.md` before the PR.
- No code changes. Gates: `make check-doc-links` (in `test-fast`)
  validates relative links in tracked docs files — the new index
  must be `git add`ed for the gate to see it; cross-repo references
  stay plain text, unchecked by design. The doc is the deliverable.

## Non-goals

- No fixes for the still-true items (each new issue is its own
  future batch; #184's fix rides the companion core change).
- No edits to core's burndown/gap-register docs (core change's
  scope; this index points at them).
- No relay-repository filings (#330, #589) — recorded as
  relay-owned pointers only.

## Acceptance

- `docs/backlog.md` exists and carries a verdict for every wave
  0–11 item-group, baseline open item, and UI-walk item named in
  the audit (design.md table).
- Every still-true row names a live issue number (pre-existing or
  filed by this change); every shipped/stale row names its evidence.
- `grep` finds no frozen open-count in `docs/backlog.md`.
- `make check-doc-links` green; patch release ships the doc.
