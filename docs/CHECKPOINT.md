# Checkpoint — Batch 7 shipped (sensei v0.29.7, core-v0.29.9)

- Baseline pair done: core #25 closed (`not_watched` metric status,
  precedence 25 refusal seed, SQL fixture); sensei #44 closed
  (typed LibraryLookupError in core; handlers 409 + MCP in-band).
- Releases: core-v0.29.9 (develop 4641840f), sensei v0.29.6→v0.29.7
  (PR #56 merged; bundle verified 0.29.7 in /Applications).
- Open now: sensei 23, core 13. Remaining small: #45/#46 UI walk,
  core #26 Svelte symbol, #19 Zed streaming, #48 describe-or-drop.
  Phase 1: sensei #24 suite dedup. Epics: sensei #19/#20/#21/#22/#23,
  core #4/#17/#24/#28. #11 still needs a Linux prod build.
- Next: Batch 8 pick by ranking (suggest #45+#46 sensei UI pair +
  core #26, or #24 dedup if a clean core pairing is scoped).
- Known: local suites flake under load (CI gate, rerun passes).
