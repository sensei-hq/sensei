# Checkpoint (current)

**Slice:** Batch 15 core-first: #18 shipped on develop; #20 pin found (dbd v3 fields), blast radius next.
**Counts:** sensei 16 open, core 7 open (#18 closed manually with evidence; auto-close would fire at release).

**Done (pushed):**
- Core #18 keychain: probe-gated roundtrips (red a2fa4a71, green e4326720, Closes #18) + CI keyring job (gnome-keyring headless); run 49337745641 lint/test/keyring green. Local Docker proof abandoned (VM OOM/thrash) — GitHub ubuntu is the Linux proof.
- Core #16 Leiden: spec 9692fd70, red 216c7d4c, impl 60ea00e2, archive 7e463830, Purpose a7f2a08f; indexer pin refresh a0ebb1ba (pre-existing drift, proven on 409cebe2); release core-v0.29.16 b54f88ec; PR #32 merged to main (CI green) — #16 CLOSED.
- Sensei companion: pin core-v0.29.16 616e923e5, bump v0.29.14 e8038d5c3, PR #64 merged (CI green incl. windows), tag v0.29.14 on main, make release exit 0: Sensei.app 0.29.14 installed, brew binaries 0.29.14, marketplace synced 0.29.14, develop carries main. Release workflow green on rerun (first attempt: macOS app job cancelled on runner capacity; release/tap skipped, rerun --failed fixed it); tap at 0.29.14, 8 assets in sensei-releases.
- Sensei #25 audit commented (tap/marketplace current at the time; gate dissolved) — awaiting user merge of website PR #42, then close #25.
- Builds-volume moved sensei#61 -> core#30 (spec still in sensei openspec/changes/builds-volume). Core doc tick 409cebe2; gateway tick still unstaged (stale, lane-owned).
- Disk: Builds volume relieved 93% -> ~78% (stale 21G set-aside removed after symlink verify; reclaim-space keep-window freed ~0). Targets relinked post-release (link-build-dir --check clean).

**Remaining / next candidates (Batch 15, core-first):**
- Core #20 schema fields: pin = SchemaFact.module/checks, SchemaColumn.identity/generated, SchemaIndex.predicate (dbd v3); then persist (DDL via dbd) TDD.
- Core #20 schema module field: pin target struct first (design slice).
- Core #30 builds-volume: spec exists (sensei repo); large feature, spike-gated.
- Sensei #11 Linux window bug (sensei parked core-first unless picked).

**Next command:** #20 blast-radius enumeration (SchemaFact sites, schema DDL, persist writer), then red importer test.

**Open (user taps):** website PR #42 merge (then close sensei #25); core hosted CI already runs (PR #32 checks green); fixed-name asset aliases (offered).

**Known broken:** nothing in code. Flakes under load: watcher timing (documented), dojo_sync offer (passes standalone). Corpus tests need SENSEI_FRONT_ENDS absolute locally. Sensei release clean unlinks target/ — relink after every release.
