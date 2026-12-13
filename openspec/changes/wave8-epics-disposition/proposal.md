# Proposal: wave8-epics-disposition

## Why

Sensei #49 (Wave 8): the burndown lists 21 epic numbers with no
descriptions (`08-issue-burndown.md:346` in core, verbatim in
sensei `docs/backlog.md:54`): #43, #44, #45, #46, #47, #81, #91,
#102, #105, #108, #111, #114, #115, #121, #122, #131, #239, #241,
#266, #268, #39. Descriptions did not survive the split. Several
have since been dispositioned individually (#44/#45/#46 shipped
in Batches 7–8; #43, #47 tracked below) — the umbrella remains
because nobody wrote the per-number table.

## What Changes

Per-number disposition table for all 21, same verdict vocabulary
as the core companion (`wave6-cluster-disposition`):

- `shipped` — commit/release evidence;
- `tracked` — an existing open issue already carries it
  (pointer, no duplicate);
- `still-true` — wanted and unbuilt: file ONE precise new issue;
- `undescribable` — no evidence survives: drop with the search
  recorded.

Known starting points (verified 2026-12-12, to be re-checked in
the audit, not assumed): #44 shipped v0.29.7; #45/#46 shipped
v0.29.8; #43 tracked (sensei #43, user signing step); #47 tracked
(sensei #47, user's call). The remaining sixteen (#81, #91, #102,
#105, #108, #111, #114, #115, #121, #122, #131, #239, #241, #266,
#268, #39) are the actual dig.

The table lands in sensei `docs/backlog.md` (new appendix under
the Wave 8 note) and the umbrella closes when all 21 carry
verdicts. Sensei-side numbers mapping to core work point at
their core issues; no spec edits core files.

## Non-goals

- No re-verdicting of #116/#119 (struck as shipped in the
  burndown itself).
- No implementation: `still-true` items get precise issues,
  not code. One concern per batch.

## Acceptance

- All 21 numbers dispositioned with cited evidence.
- `docs/backlog.md` carries the table; doc-links check green.
- Sensei #49 closed; replacements filed precisely where needed.
