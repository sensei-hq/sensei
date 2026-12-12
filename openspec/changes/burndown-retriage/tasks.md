# Tasks: burndown-retriage

Baselines (2026-12-12): sensei open issues = #11, #15, #17–#25
(#18 closes with this change); core open = #4, #5 (#5 closes with
the companion core change). Gates: `make check-doc-links` green
before and after; `make test-fast` at PR time. Docs-only change —
no red/green code commits; the red state is "doc absent, issues
unfiled", verified by the acceptance greps in §3.

## 1. File the still-true issues (sensei)

- [ ] 1.1 Create in sensei-hq/sensei (title `[burndown] …`, body =
  wave/rank + item + evidence + source section + "filed by
  burndown-retriage"): #293 steps 2–3; #139 rokkit focus guard;
  #284 user signing step; ambiguous-library 500→409; UI-walk 3
  root-removal SSE; UI-walk 4 libraries copy; #123 leftovers
  (WebKit e2e + B4 user call); archive #583 Playwright kernel
  (describe-or-drop); Wave 8 epics umbrella (all 21 open numbers
  verbatim + #116/#119 struck-shipped); gap rows G-FUN-1, G-FUN-2,
  G-FUN-4, G-FUN-5, G-OPS-3. Record returned numbers.

## 2. File the still-true issues (core)

- [ ] 2.1 Create in sensei-hq/sensei-core (same body shape):
  #149 Leiden decision; #292 markdown adapter (v2); #199 Linux
  keychain (tests + headless decision); #281 Zed streaming; #258
  `module` field (pin target struct first); #342 site discovery;
  Wave 9 full re-index; #275 SCIP epic; baseline
  unwatched-`behind`; UI-walk 9 Svelte symbol; Wave 6 umbrella
  (#147 #148 #174 #192 #229 #272 verbatim); baseline dbd-reconcile
  drift (external dbd owner noted). NO Wave 7 filing — sensei #22
  covers #159/#160/#158 + M-7/M-8/M-9. Record returned numbers.
- [ ] 2.2 Cross-check core #5: comment with #583→sensei issue
  number and #589→relay pointer, so core #5's record matches this
  index (#184 = #582 alias noted).

## 3. Write docs/backlog.md + verify

- [ ] 3.1 Write `docs/backlog.md` per design.md (CHECKPOINT.md house
  style: no frontmatter): header (live gh count, no frozen total;
  sensei-repo scope + workspace-backlog pointer), still-true table
  in wave order (issue numbers from §1–§2 + pre-existing
  #19/#22/#23/#20/#21, core #4, core #5/#184 companion pointer),
  existing-opens disposition (#11/#15/#17/#24/#25), shipped table
  (evidence), completeness appendix grouped rows, stale table
  (reason + owner incl. relay pointers #330/#589/#297/#132/R5c/
  G-SEC-4), pointers section (burndown + gap register repo paths
  as plain text; register-tracked + register-done rows named).
- [ ] 3.2 Verify against the burndown doc itself (not only
  design.md): every wave 0–11/baseline/UI-walk item-group in
  `08-issue-burndown.md` has exactly one verdict row;
  `grep -nE "[0-9]+ open|89|90 issues" docs/backlog.md` empty;
  `git add docs/backlog.md` then `make check-doc-links` green
  (gate sees tracked files only).

## 4. Gates, PR, release

- [ ] 4.1 `make test-fast` green (doc-links gate included).
  Checkpoint (sensei MCP + docs/CHECKPOINT.md mirror).
- [ ] 4.2 PR sensei develop → merge; `make bump v=patch` →
  PR → main → `make release`; verify shipped bundle version;
  close sensei #18 citing the index + filed issues.
