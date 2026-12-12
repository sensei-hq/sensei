# burndown-retriage

The pre-split burndown's verdicts, landed as the sensei backlog
index: every wave/baseline/UI-walk item is shipped, still-true
(issue number named), or stale-superseded (reason + owner named).

## The index

**WHEN** a reader opens `docs/backlog.md`, **THEN** the header tells
them issues live on GitHub in sensei + sensei-core and the live count
is `gh issue list --state open` — no frozen total anywhere in the
file. **WHEN** they look up any wave 0–11 item-group, baseline open
item, or UI-walk item from the 2026-12-12 audit, **THEN** exactly one
verdict row names it: shipped (evidence file:line or commit),
still-true (live issue number + repo), or stale-superseded (reason +
owning repo) — including grouped rows for waves the burndown itself
closes (0b, 0c, 1, 2, 4) and the baseline/UI-walk remainders.
Wave 8's twenty-one open epic numbers (plus #116/#119 struck as
shipped) and Wave 6's six undescribed numbers appear verbatim under
their umbrella issues. Tables are in wave order (burndown ranking
preserved). Existing opens #11/#15/#17/#24/#25 are dispositioned
unchanged; the header states this file indexes sensei-repo issues
only and points at the separate workspace-level backlog.

## Filed issues

**WHEN** this change lands, **THEN** every still-true item without a
counterpart has a GitHub issue in the repo the audit assigned
(sensei: #293 steps 2–3, #139, #284, ambiguous-library 500,
UI-walk 3, UI-walk 4, #123 leftovers, #583, Wave 8 umbrella,
G-FUN-1/2/4/5, G-OPS-3; core: #149, #292, #199, #281, #258, #342,
Wave 9, #275, unwatched-`behind`, Svelte symbol, Wave 6 umbrella,
dbd-reconcile drift), each citing its evidence, source section, and
`Wave: N` rank line. Wave 7 (#159/#160/#158) is covered by sensei
#22 — no duplicate filing. Cross-repo references in the doc are
plain repo-path text, not markdown links (checkout-relative links
break across the split); same-repo relative links in the tracked
file pass `make check-doc-links`.

## Pointers, not copies

**WHEN** the index needs burndown or gap-register detail, **THEN**
it points at `sensei-core/docs/roadmap/08-issue-burndown.md` and
`06-gaps.md` by repo path. Gap-register rows with no issue yet
(C-16–C-25, ACP-*, T-1, D-11, D-13, P-5, A-2, C-11–C-13, G-2) are
named as register-tracked, not filed blind; rows already covered
by open issues (M-7/M-8/M-9 + Wave 7 → sensei #22, G-MEM-* → #23,
G-SEC-2 → #20, G-FUN-3 → #21, G-OPS-1/F-3 → #19, G-*-STORE set →
core #4) name those issues; register rows done pre-split
(G-SEC-1/3/5, G-OPS-2, D-12, C-14, C-19, T-2, A-1, G-1) are recorded
done, and G-SEC-4 points at the relay repository.
