# Checkpoint — Batch 5 in flight (core shipped, sensei merging)

- Core #14 shipped: PR #15 merged, core-v0.29.7 released (tag pushed),
  issue closed. Scan-derived membership provenance + atomic reconcile +
  unlink primitives; store 621 / engine 2050 green locally.
- Sensei #36: PR #39 merged to develop (DELETE unlinks junction row,
  404 matrix, no props write; core pin 0.29.7). CI all green.
- Remaining: `make bump v=patch` on develop → PR develop→main → merge →
  `make release` → verify shipped artifact (version + doctor) → close #36.
- Known: local full e2e suite flakes under load 30+ (unchanged from
  Batch 4; CI is the gate). Doctor watchdog may time out under load.
- Open issues after Batch 5: sensei #11 (Linux prod probe), #15, #16,
  #17–#26 — triage toward 0 next.
