# Checkpoint (current)

**Slice:** assistant-auth-modes (subscription + api-key auth) — all 5 phases shipped and pushed.
**State:** core v0.29.24 pinned in sensei. Spec: sensei-core/openspec/changes/assistant-auth-modes. Waiting on user review/confirmation.

**Done (pushed):**
- Gateway `feat/assistant-auth-modes` (no tag by design): bearer refresh + Anthropic subscription-bearer auth on pinned slots.
- Core phase 1 (v0.29.21): DDL (`auth_type` += subscription, `sensei.assistant_auth_transitions`), AuthMode + one transition service, trait auth_health/shadow checks, kind-aware keychain slots + loader kinds.
- Sensei phase 2: `GET /api/assistants/auth`, `POST /api/assistants/auth-mode`, `POST /api/gateway/routers/{id}/auth-mode`, kind-aware router keys/list, `sensei doctor` auth section, `sensei auth-mode` CLI verb.
- Core phase 3 (v0.29.22): pure mode-authoritative `spawn_env_edits`/`spawn_env_for` + `EnvEdit::apply` (no daemon session-spawn sites exist today; helper ready to wire).
- App phase 4: router cards + wizard/assistant cards + settings assistants show mode, shadow, drift; kind-aware key save; transition buttons with daemon refusals surfaced.
- Core+sensei phase 5 (v0.29.23/.24): `split_cost_by_kind` (subscription side = plan allocation, api-key side = tokens only), `assistant_token_totals`, `GET /api/cost/report` (module metrics-impact).

**Gates (final):** core `make ci` green; senseid 563 + CLI suites green; app 3568 unit + svelte-check clean; clippy/fmt clean in all touched crates. Live DB verified current (enum + transitions table present; `dbd diff` clean except pre-existing orphan staging.finding_classes).

**Open questions:** none blocking. User taps still open: website PR #42 merge; Docker Desktop restart (wedged).

**Known broken:** nothing from this slice. Pre-existing: Builds volume ~89% full (16G free) — purge incremental before big builds, never plain `cargo clean`.

**Exact next command:** user review — e.g. run `sensei auth-mode` and `sensei doctor` against a fresh daemon build, then confirm backlog closure.
