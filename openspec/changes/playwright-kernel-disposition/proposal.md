# Proposal: playwright-kernel-disposition (sensei #48)

## Why

Pre-split archive #583 ("Playwright kernel") has no surviving
description. The issue asks to re-derive the defect from the app e2e
harness or close as undescribable.

## What

An evidence audit of the harness as it stands, then one of two
verdicts, each recorded in the design doc with the inventory that
proves it:

- **Undescribable** (expected): no `kernel` concept or defect surface
  exists in the harness; the three live modes (tauri socket, cold,
  inspect) are intact. Close #48 citing the inventory.
- **Described**: a concrete defect is found, filed precisely as a new
  issue, and #48 references it.

No harness code changes either way; this spec is the audit record.
It rides the Batch 12 core companion release.
