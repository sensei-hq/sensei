# Tasks: playwright-kernel-disposition

Baselines (2026-12-13): audit inventory in design.md; zero `kernel`
hits in `app/e2e`. Red = n/a (audit verdict; the mutation that flips
it is a kernel referent appearing in the harness).

## 1. Audit

- [x] 1.1 Inventory the harness (configs, setups, specs, scripts)
  and grep for any kernel referent.
- [x] 1.2 Verdict recorded in design.md (undescribable).

## 2. Disposition

- [x] 2.1 Backlog row struck/shipped with the verdict.
- [x] 2.2 Close #48 citing the inventory (rides Batch 12 release:
  core companion `schema-ref-resolver`).
