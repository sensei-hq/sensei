# Spec Delta

## Purpose

Core detection decides whether the current checkout is the sensei core itself or a consumer (the public sensei shell, the dojo) that reads the pinned core at `.core`, so frontend specs and the e2e harness always read the core's schema at the pinned tag and never a shell-local lookalike.

## ADDED Requirements

### Requirement: Core checkout identified by schema marker, not folder presence

The system SHALL treat a checkout as the core only when its `database/design.yaml` exists; a checkout whose `database/` holds anything else (backups, assets, editor output) SHALL be treated as a consumer and read from `.core`.

#### Scenario: Shell with stray database directory reads pinned core

- **WHEN** the shell checkout contains a `database/` folder without `database/design.yaml` and `.core` holds the pinned core
- **THEN** core resolution returns `.core` and schema resolution returns `.core/database`, and a spec asserting the schema file exists passes

#### Scenario: True core checkout resolves to itself

- **WHEN** the checkout holds `database/design.yaml`
- **THEN** core resolution returns the checkout itself and schema resolution returns its `database/`

### Requirement: Missing core fails by name, never by a placeholder path

When neither a marker-bearing checkout nor a `.core` with the schema marker is present, core resolution SHALL fail naming the fetch step (`scripts/fetch-core.sh`) and SHALL NOT return a path that callers can deploy or assert against. `schemaDirFor` SHALL require `.core/database/design.yaml` in the consumer case: a `.core` directory without the marker is the same as no core and fails the same way.

#### Scenario: No core checked out names the fix

- **WHEN** resolution runs with no marker and no `.core/database`
- **THEN** the caller receives an error naming `fetch-core` and no schema directory is returned

#### Scenario: Bare .core folder without schema marker names the fix

- **WHEN** resolution runs where `.core/database/` exists but `.core/database/design.yaml` does not
- **THEN** the caller receives an error naming `fetch-core` and no schema directory is returned

### Requirement: Fetch step and unit helper agree on the marker

`scripts/fetch-core.sh` and the TypeScript helpers SHALL use the same marker rule, so `make fetch-core` followed by `bun run test:unit` is green in the same checkout without manual environment tweaks.

#### Scenario: fetch then test in a polluted shell checkout

- **WHEN** a shell checkout carries a stray `database/` folder, `CORE_DIR=../sensei-core make fetch-core` runs (link path, no network), then `bun run test:unit` runs from `app/`
- **THEN** `make fetch-core` links the sibling core at `.core` (instead of exiting "this checkout is the core") and `app/e2e/lib/schema-dir.spec.ts`, `app/src/lib/components/settings/workspaces-section-state.spec.svelte.ts`, and `app/src/routes/(workspace)/workspace/[id]/integrations/integrations-state.spec.svelte.ts` pass
