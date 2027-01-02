# Checkpoint (current)

**Slice:** consume core v0.29.58 (Go adapter, sensei-core#92) — done 91f180bb9.

**Done:** core tag bumped + knowledge.rs conflicts-field fix. Senseid baseline unchanged (264 pass / 330 fail pre-existing — store tests need live Postgres).

**Remain:** sensei umbrellas #143 e2e linkage, #145 bind wiring, #146 footprint wiring, #147 M-8, #148 subtree-prune wiring, #149/#150/#151/#152/#153/#154/#155/#156/#157/#158/#159/#160/#161/#162. Core next: #91 C++ decision, #93 semantic, #94 benchmarks, #95 relay, #96 planning/targets, #46 B3b/B5, #98-104, #84 owner decision.

**Next command:** push sensei main; core #94 benchmarks scoping.

**Open questions:** 1.0.0 scope call (core #84 + which umbrellas block); #46 pilot gates need shadow run.

**Known-broken:** senseid store tests red without Postgres (pre-existing, proven on untouched base).
