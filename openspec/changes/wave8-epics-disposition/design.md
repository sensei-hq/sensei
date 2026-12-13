# Design: wave8-epics-disposition

## Method (same order for every number)

1. Indices first (cheap, covers most): sensei `docs/backlog.md`
   (waves table + shipped list + this proposal's starting
   points), core burndown waves 0–11 for neighbouring context,
   both repos' open/closed issue lists.
2. Git history both repos for unmapped numbers (subject/body
   grep, then read the commits — a number in a commit subject
   is a lead, not a verdict).
3. Code/harness today for `still-true` candidates only.
4. Verdict per number: `shipped` (commit/release) | `tracked`
   (existing issue #) | `still-true` (file ONE precise issue) |
   `undescribable` (empty search recorded verbatim).

## Starting map (verify each; do not carry forward unchecked)

- #44 shipped v0.29.7; #45/#46 shipped v0.29.8 (Batches 7–8).
- #43 → sensei #43 (open, user signing step).
- #47 → sensei #47 (open, user's call).
- #81 #91 #102 #105 #108 #111 #114 #115 #121 #122 #131 #239
  #241 #266 #268 #39 — unmapped; the dig. Several may already
  sit inside ISSUE-07..19 epics (#19–#25) or core issues —
  `tracked` verdicts with pointers are the expected shape.

## Output shape

`docs/backlog.md` gains a "Wave 8 disposition (2026-12-12)"
appendix table: `| # | What it was | Verdict | Evidence |`.
The verbatim-numbers paragraph (:54) stays (it is the source
list); the table is its disposition. Cross-repo pointers are
plain `sensei-core#NN` / `sensei#NN` text (no cross-repo links
— doc-links check only resolves local files).

## Gates

Docs-only: `make test-fast` (doc-links) + app unit untouched.
Patch rides the batch release with the core companion.
