# Checkpoint — Batch 6 shipped (sensei v0.29.6, core-v0.29.8)

- Archive reconcile done: sensei #18 closed (docs/backlog.md index,
  still-true filed as sensei #41–#54 + core #16–#28); core #5 closed
  (archive-defect-fixes: #592/#587/#584/#582/#590 fixed, #591/#586
  verified fixed, #589/#583 superseded, #588 → core #28).
- Releases: core-v0.29.8 (develop ecc20042), sensei v0.29.6
  (PR #55 merged; bundle verified 0.29.6 in /Applications).
- Open now: sensei 24 (incl. #11 Linux probe, #15 umbrella, #17,
  #19–#23 epics, #24, #25, new #41–#54); core 14 (#4 + #16–#28).
- Next: Batch 7 candidates by burndown ranking — sensei #24 suite
  dedup (quick), #44 ambiguous-lib 409 (small), core #25
  unwatched-behind (small), core #17 markdown adapter, #19/#20/
  #21/#22 epics. #11 still needs a Linux prod build.
- Known: local suites flake under load 30+ (CI gate; rerun passes);
  Builds volume filled once — stale dirs pruned, 16G free.
