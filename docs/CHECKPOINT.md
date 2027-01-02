# Checkpoint (current)

**Slice:** consume core v0.29.59 + structural third arm in hybrid search (#93) — done d21f5d2a5.

**Done:** core v0.29.58 (Go) + v0.29.59 (fusion/structural) consumed; query.rs fuses lexical+semantic+structural via core RRF, fail-open per arm.

**Remain:** sensei umbrellas #143 e2e linkage, #145 bind wiring, #146 footprint wiring, #147 M-8, #148 subtree-prune wiring, #149/#150/#151/#152/#153/#154/#155/#156/#157/#158/#159/#160/#161/#162. Core next: #95 relay, #96 planning/targets, #46 B3b/B5, #98-104, #84 owner decision.

**Next command:** push sensei main; core #95 relay scoping.

**Open questions:** 1.0.0 scope call; #84 promote-vs-retire; #46 pilot gates need shadow run.

**Known-broken:** senseid store tests red without Postgres (pre-existing, proven on untouched base).
