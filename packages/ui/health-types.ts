// packages/ui/health-types.ts — the setup/health ledger's shared types (#109),
// moved here from the sensei app so every shell renders the same gate row:
// status vocabulary, component identity, and the row shape. The app's
// $lib/health-types re-exports these and adds its wire-payload types.

export type ComponentStatus =
  | 'pending' | 'checking' | 'installing' | 'ready' | 'warn' | 'failed';

export type ComponentId      = 'postgres' | 'ollama' | 'sensei' | 'database' | 'daemon';
export type PackageManagerId = 'homebrew' | 'winget';

// ── Component (both ledger rows and package manager use this shape) ──────

export interface Component {
  id: ComponentId | PackageManagerId;
  label: string;
  note: string | null;
  status: ComponentStatus;
  version: string | null;
  detail: string | null;
  /** Verb shown when status is 'installing'. Source of truth is the Rust
   *  `DependencySpec::installing_verb` — carried on the wire so this file
   *  doesn't duplicate the mapping. */
  installingVerb: string;
  /** Poetic one-liner per gate, shown beneath the label in the ledger.
   *  Frontend-only: hydrated by the host shell's health state from its
   *  DESCRIPTIONS map. The wire never has to carry it; if it does, the
   *  state still overwrites with the canonical line so copy stays in
   *  one place. */
  description: string;
}
