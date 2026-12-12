# Checkpoint — Batch 5 shipped (v0.29.5), next: audit toward 0

- Batch 5 done: core-v0.29.7 (PR #15) + sensei v0.29.5 (PR #39/#40).
  Core #14 closed; sensei #36 closed. Shipped bundle verified 0.29.5.
- Batches 1–5 all shipped. Next command: open-issues audit
  (`gh issue list` both repos), triage #11/#15/#16/#17–#26, pick Batch 6 pair.
- Known: local full e2e flakes under load 30+ (CI is the gate); Windows
  rust-cache post-run can stall after all real steps pass (merge allowed).
- Open questions: #11 needs Linux prod build to verify; #15 umbrella
  blocked by #11; #16 may already be finished by Batch 2 guard.
