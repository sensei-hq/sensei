/**
 * Daemon response contracts — source of truth for API shapes.
 * Every interface maps to what the daemon returns over HTTP.
 */

/** A watch root directory (folders_to_watch row). */
export interface DaemonWatchRoot {
  id: string;
  path: string;
  name: string;
  status: 'scanning' | 'watching' | 'paused';
  excluded: string[];
  repos_found: number;
  scanned: boolean;
  modified_at: string;
}

/** One detected variant within an assistant family (e.g. "Claude Code", "Claude Desktop"). */
export interface AssistantVariant {
  id: string;
  name: string;
  installed: boolean;
  /** True when sensei is integrated with this variant — mirrors AssistantStatus.configured. */
  configured: boolean;
}

/** Capability area an Assistant configures (mirror of daemon AssistantPart). */
export interface DaemonAssistantPart {
  id: string;
  label: string;
}

/** An AI coding assistant product family (e.g. "Claude", "Cursor"). */
export interface DaemonAssistantFamily {
  id: string;        // family key: "claude", "cursor", "zed", etc.
  name: string;      // display name: "Claude", "Cursor", etc.
  selected: boolean;
  variants: AssistantVariant[];
  /** Per-capability chips shown on the wizard card. Union of parts across
   *  every variant in the family. Drives both the chip list rendering and
   *  the keys used by the assistant-event reducer. */
  parts: DaemonAssistantPart[];
}

/** A workspace with its folders. */
export interface DaemonWorkspace {
  id: string;
  name: string;
  description: string | null;
  client: string | null;
  goal: string | null;
  stack: { languages: string[]; frameworks: string[]; runtimes: string[]; services: string[] };
  icon: { kind: string; value: string };
  folders: DaemonWorkspaceFolder[];
}

export interface DaemonWorkspaceFolder {
  id: string;
  name: string;
  path: string;
  /** Absolute on this machine; `path` is relative to the folder's root. */
  abs_path: string;
  kind: string;
  role: string | null;
  /** Canonical `sensei.repositories.id` for git/subtree roots (#19 2.1);
   *  null until the scan registers the repository. */
  repository_id?: string | null;
}

/** One canonical repository as the membership picker lists it (#19 2.1). */
export interface CanonicalRepository {
  id: string;
  /** Null for remote-less checkouts (no normalized remote key). */
  repo_key: string | null;
  name: string;
}

/** One member's outcome in a group-together run (#19 2.2). */
export interface GroupTogetherResult {
  repo_key: string | null;
  name?: string;
  action: 'moved' | 'cloned' | 'already_grouped' | 'missing_local' | 'error';
  from?: string;
  to?: string;
  error?: string;
}

/** `POST /api/workspaces/{id}/group-together` response (#19 2.2). */
export interface GroupTogetherResponse {
  ok: boolean;
  workspace_id: string;
  watch_root: string;
  results: GroupTogetherResult[];
}

/** One dōjō-suggested workspace group held locally (#19 2.3). */
export interface WorkspaceProposal {
  id: string;
  owner: string;
  provider: string;
  repo_keys: string[];
  active_repos: number;
  last_activity_at: string | null;
  status: 'open' | 'accepted' | 'dismissed';
  workspace_id: string | null;
  created_at: string;
}

/** The GitHub team suggestion carried by an accept response (#19 2.3):
 *  a deep link only — nothing is created on the forge. */
export interface TeamSuggestion {
  org: string;
  suggested_slug: string;
  url: string;
}

/** `POST /api/workspace-proposals/{id}/accept` response (#19 2.3). */
export interface AcceptProposalResponse {
  ok: boolean;
  proposal_id: string;
  workspace_id: string;
  workspace_created: boolean;
  workspace_name: string;
  linked: string[];
  not_local: string[];
  link_errors: Array<{ repo_key: string; error: string }>;
  team_suggestion: TeamSuggestion | null;
}

/** A detected library — what `GET /api/libs` actually returns now. The
 *  daemon joins `libraries` ⨝ `referenced_libraries` ⨝ `folders` so every
 *  entry carries its ecosystem (npm/pypi/cargo/go/docs), latest known
 *  version, optional description, and the folders that reference it.
 *  `enabled` is the user's intent for whether sensei should wrap this
 *  library, persisted as a set in the `setup.libraries` config key. */
export interface DaemonLibEntry {
  id: string;        // = library uuid (stable across refreshes)
  name: string;
  ecosystem: string; // "npm" | "pypi" | "cargo" | "go" | "docs"
  version: string | null;
  description: string | null;
  pageCount: number;
  skillCount: number;
  agentCount: number;
  repos: string[];
  repoCount: number;
  enabled: boolean;
}

/** An MCP server entry from the registry. */
export interface DaemonMcpEntry {
  id: string;
  name: string;
  publisher: string;
  kind: string;
  summary: string;
  tools: number;
  verified: boolean;
  installed: boolean;
  recommended: boolean;
  selected: boolean;
  workspace_count: number;
}

/** A gateway router — endpoint that may front multiple providers. */
export interface DaemonRouter {
  id: string;
  name: string;
  providers: string[];
  capabilities: string[];
  needs_key: boolean;
  /** `null` when the key is set but could not be read (#285). */
  configured: boolean | null;
  /** Why the key could not be read; `null` otherwise. */
  key_error?: string | null;
  /** Configured credential kind (openspec assistant-auth-modes); absent
   *  on a daemon predating the field — read as `api_key`. */
  auth_mode?: string;
}

/** One credential flow a surface bills: pay-as-you-go key, or the
 *  provider's subscription login/bearer credential. */
export type AuthMode = 'api_key' | 'subscription';

/** One committed transition, as the daemon reports it. */
export interface DaemonAuthTransition {
  from_mode: string;
  to_mode: string;
  actor: string;
  reason: string | null;
  created_at: string;
}

/** One auth-health check for an assistant's configured mode. */
export interface DaemonAuthCheck {
  id: string;
  label: string;
  status: 'ok' | 'warn' | 'fail' | 'unknown';
  detail: string | null;
}

/** One assistant's auth standing (`GET /api/assistants/auth`). */
export interface DaemonAssistantAuth {
  id: string;
  mode: string;
  drift: boolean;
  since: string | null;
  last_transition: DaemonAuthTransition | null;
  checks: DaemonAuthCheck[];
}

/** What a mode-transition POST answered: committed, already so, or —
 *  on a refused transition — carried in the error result instead. */
export interface DaemonAuthTransitionReply {
  outcome: 'committed' | 'noop';
  from?: string;
  to?: string;
  mode?: string;
}

/** One entry in a fallback chain's ordered model list. `routerName` is
 *  the router id (matches `DaemonRouter.id`). `memberId` is the row's
 *  UUID in `gateway.fallback_chain_models` — used as the target for
 *  remove / move / (reorder) writes. */
export interface DaemonChainModel {
  memberId: string;
  sequenceOrder: number;
  modelName: string;
  routerName: string;
}

/** A gateway fallback chain surfaced to the Model Assignments wizard.
 *  `role` is null for utility chains (consensus-* / classify) that the
 *  gateway invokes by name — those never show up in the role picker. */
export interface DaemonChain {
  id: string;
  name: string;
  capability: string;
  role: SenseiRole | null;
  description: string | null;
  maxFallbackAttempts: number;
  isActive: boolean;
  models: DaemonChainModel[];
}

/** Sensei roles surfaced by the Model Assignments wizard. Mirrors the
 *  daemon's `SUPPORTED_ROLES` constant; `default_fallback` is
 *  intentionally omitted. */
export const SENSEI_ROLES = ['inference', 'consolidation', 'embedding', 'voice'] as const;
export type SenseiRole = typeof SENSEI_ROLES[number];

/** Scan baseline — derived from loaded data at hydration time. */
export interface ScanBaseline {
  rootCount: number;
  repoCount: number;
  fileCount: number;
  scannedRootIds: string[];
}

/** Preferences stored as a single JSON object in daemon config. */
export interface PreferencesData {
  displayName: string;
  contributeLearnings: boolean;
  reviewBeforeShare: boolean;
  shareSchedule: string;
  downloadCollective: string;
  correctionAggressiveness: string;
  digestCadence: string;
  nudgeOnRegression: boolean;
  anonymizedTelemetry: boolean;
  showWelcome: boolean;
  /** Kanji or icons across the app (#133). Stored as `ui.glyphs`. */
  glyphs: import('$lib/glyphs').GlyphMode;
}

/** Bundle returned by layout load — assembled from parallel daemon fetches. */
export interface WizardLoadData {
  completion: Record<string, 'pending' | 'done'>;
  /** Daemon's `config['setup_complete']` — true when the user finished the
   *  wizard end-to-end. Sourced from the same getConfig() call that
   *  populates `completion`; we surface it separately so wizardState can
   *  reconcile its `setupComplete` $state (and the localStorage cache)
   *  against daemon truth on every load. */
  setupComplete: boolean;
  preferences: PreferencesData;
  assistantFamilies: DaemonAssistantFamily[];
  roots: DaemonWatchRoot[];
  workspaces: DaemonWorkspace[];
  libraries: { total: number; libs: DaemonLibEntry[] };
  mcps: DaemonMcpEntry[];
  /** `null` when the read failed — never an invented empty list (#286). */
  routers: DaemonRouter[] | null;
  /** Why the routers could not be read; `null` when they were. */
  routersError?: string | null;
  /** Every assistant's auth standing (openspec assistant-auth-modes);
   *  `null` when the read failed — the cards then show no auth state. */
  assistantAuth: DaemonAssistantAuth[] | null;
  /** Why the assistant auth standing could not be read; `null` when it was. */
  assistantAuthError?: string | null;
}

// ── Knowledge plane (Phase 0) ─────────────────────────────────────────

export type MemoryStatus =
    | 'proposed' | 'active' | 'reinforced' | 'challenged'
    | 'battle_tested' | 'archived' | 'rejected';

export type MemoryScope = 'global' | 'workspace' | 'stack' | 'task_type' | 'module';

export type OutcomeKind = 'applied' | 'consulted' | 'violated' | 'ignored';

export interface Memory {
    id:               string;
    workspace_id:       string | null;
    scope:            MemoryScope;
    scope_filter:     string | null;
    type:             string;
    title:            string;
    content:          string;
    impact:           string | null;
    strength:         number;
    status:           MemoryStatus;
    applied_count:    number;
    violated_count:   number;
    last_relevant_at: string | null;
    tags:             string[];
    triage_signal:    string | null;
    modified_at:      string;
}

export interface MemoryEvidence {
    session_id:  string | null;
    note:        string | null;
    recorded_at: string;
}

export interface MemoryExample {
    node_id:  string | null;
    is_good:  boolean;
    note:     string | null;
}

export interface MemoryOutcomeRecord {
    outcome:     OutcomeKind;
    session_id:  string | null;
    context:     string | null;
    recorded_at: string;
}

export interface MemoryDetail {
    memory:    Memory;
    evidence:  MemoryEvidence[];
    examples:  MemoryExample[];
    outcomes:  MemoryOutcomeRecord[];
    /** Times this memory was surfaced into a session in the last 7 days. */
    loaded_last_7d:   number;
    /** Outcomes 'applied' in the last 7 days. */
    followed_last_7d: number;
    /** Outcomes 'ignored' in the last 7 days. */
    skipped_last_7d:  number;
}

export interface MemoryListResponse { memories: Memory[]; }

export interface ContextResponse {
    version:     string;
    memories:    Memory[];
    cache_until: string;
}

export interface ProposalCreateBody {
    workspace_id?:   string;
    scope:         MemoryScope;
    scope_filter?: string;
    type:          string;
    title:         string;
    content:       string;
    impact?:       string;
    tags?:         string[];
    triage_signal: string;
}

export interface MemoryCreateBody {
    workspace_id?:   string;
    scope:         MemoryScope;
    scope_filter?: string;
    type:          string;
    title:         string;
    content:       string;
    impact?:       string;
    tags?:         string[];
}

export interface OutcomeBody {
    memory_id:   string;
    outcome:     OutcomeKind;
    session_id?: string;
    context?:    string;
}

export interface OutcomesBatchResponse {
    recorded: number;
    skipped:  { memory_id: string; reason: string }[];
}
