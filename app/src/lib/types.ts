// ─── Stage pattern ─────────────────────────────────────────────────────────────

import type { EventManager } from './events.js';
import type { Component } from 'svelte';

export interface Stage {
  id: string;
  title: string;
  icon: string;
  description: string;
  watermark?: boolean;
  component: Component;
  canAdvance: () => boolean;
  load?: () => Promise<void>;
  source?: EventManager<any>;
}

export type { StateEvent } from '@sensei/state';

// ─── Scan ──────────────────────────────────────────────────────────────────────
// Shapes live in @sensei/state (#496); every importer still finds them here.
export type {
  FolderStatus,
  WorkspaceStatus,
  ActivityLevel,
  ScanWorkspaceFolder,
  ScanFolderEvent,
  ScanWorkspace,
  ActivityEvent,
} from '@sensei/state';

// ─── Assistants (AI coding tools) ──────────────────────────────────────────────

/** One stored install (#455): the catalogue tool, and what detection found on this
 *  machine at `detected_at`. Nulls are not reported (D83). */
export interface AssistantInstall {
  id: string;
  name: string;
  kind: 'assistant' | 'editor';
  installed: boolean;
  version: string | null;
  path: string | null;
  config_path: string | null;
  configured: boolean;
  configured_at: string | null;
  configured_version: string | null;
  detected_at: string;
}

export interface AssistantStatus {
  id: string;
  name: string;
  family: string;
  installed: boolean;
  /** True when sensei is integrated with this assistant. The integration
   *  mechanism varies — Claude Code installs a plugin (skills, commands,
   *  agents, hooks, MCP all bundled); others register sensei as an MCP
   *  server in their config file. This flag is the unified signal. */
  configured: boolean;
  config_path: string;
}

/** Capability area an Assistant configures — drives the per-part chips
 *  on each AssistantCard. Stable across detect() so chip order doesn't
 *  flicker when variants come and go. */
export interface AssistantPart {
  id: string;
  label: string;
}

export interface AssistantFamily {
  family: string;
  name: string;
  members: AssistantStatus[];
  installed: boolean;
  config_path: string;
  /** Union of parts across every variant in the family, in canonical order. */
  parts: AssistantPart[];
}

/** Per-part status emitted by the daemon over SSE. Matches the wizard's
 *  AssistantCard chip vocabulary. `idle` is the resting / unconfigured
 *  state — the daemon emits it after a successful remove(), and the app
 *  defaults to it when no event has arrived for a part yet. */
export type AssistantPartStatus = 'idle' | 'configuring' | 'done' | 'error';

/** Payload of StateEvent { entity: "assistant" } — one event per
 *  family×part transition. The aggregated family-level error shown under
 *  the chip strip is derived on the client by collecting messages from
 *  parts whose status is `error`. */
export interface AssistantPartEvent {
  family: string;
  part: string;
  status: AssistantPartStatus;
  error?: string;
}

export interface AssistantConfigureResult {
  configured: string[];
  skipped: string[];
  errors: string[];
}

// ─── Installer ────────────────────────────────────────────────────────────────

export interface InstallResult {
  hooks_installed: number;
  skills_installed: number;
  commands_installed: number;
  stale_commands_removed: number;
  stale_skills_removed: number;
  /** `POST /api/install` (installer::InstallResult) names this `acps_configured`. */
  acps_configured: string[];
  errors: string[];
  /** The install landed but a follow-up (e.g. the install re-detect) failed. */
  warnings: string[];
  marketplace_version: string;
}

export interface RemoveResult {
  /** `POST /api/remove` (installer::RemoveResult) names this `acps_removed`. */
  acps_removed: string[];
  plugin_removed: boolean;
  commands_removed: number;
  skills_removed: number;
  agents_removed: number;
  hooks_removed: boolean;
  cache_cleared: boolean;
  workspaces_cleaned: string[];
  /** The removal failed for these. */
  errors: string[];
  /** The removal landed but a follow-up (the install re-detect) failed. */
  warnings: string[];
}

export interface AssistantRemoveResult {
  assistants_removed: string[];
  /** The removal failed for these. */
  errors: string[];
  /** The removal landed but a follow-up (the install re-detect) failed. */
  warnings: string[];
}

export interface InstalledItem {
  name: string;
  kind: string;
  path: string;
  /** Live in `~/.claude/<kind>s/` (true) or moved to sibling `disabled/`
   *  (false). Toggled via `PUT /api/install/installed/{name}/enabled`. */
  enabled: boolean;
}

export interface MarketplaceCatalogItem {
  name: string;
  kind: string;
  description: string;
  scope: string;
  path: string;
  recommended_for: string[];
  stage: string[];
}

export interface MarketplaceCatalog {
  version: string | null;
  items: MarketplaceCatalogItem[];
}

// ─── Scanned Repo (from Tauri analyze_folder) ─────────────────────────────────

export type RepoStatus = 'active' | 'recent' | 'stale' | 'archived' | 'abandoned' | 'unknown';

export interface ScannedRepo {
  name: string;
  path: string;
  repoId?: string;
  remote?: string | null;
  description?: string | null;
  categories: string[];
  status: RepoStatus;
  last_commit_days?: number | null;
  tech_stack: string[];
  commit_count: number;
  duplicate_of?: string | null;
  variant_group?: string | null;
  client?: string;
}

// ─── Indexing ─────────────────────────────────────────────────────────────────

export interface IndexQueueStatus {
  current: { repo_id: string; repo_path: string; status: string } | null;
  queued: Array<{ repo_id: string; repo_path: string; status: string }>;
  recent: Array<{ repo_id: string; repo_path: string; status: string }>;
}

export interface IndexProgressEvent {
  type: 'queued' | 'started' | 'progress' | 'completed' | 'failed';
  repo_id?: string;
  position?: number;
  files_total?: number;
  current_file?: string;
  files_processed?: number;
  files_indexed?: number;
  functions_indexed?: number;
  types_indexed?: number;
  edges_created?: number;
  duration_ms?: number;
  error?: string;
}

export interface DirtyStatus {
  repoId: string;
  codeFiles: number;
  docFiles: number;
  total: number;
}

// ─── Workspace Model (group of 1+ repos) ──────────────────────────────────────

export type RepoRole =
  | 'backend' | 'frontend' | 'mobile' | 'middleware'
  | 'infra' | 'docs' | 'library' | 'shared' | 'unknown';

export type WorkspaceCategory = 'active' | 'side' | 'idea';

export interface WorkspaceRepo {
  repoId: string;
  path: string;
  role: RepoRole;
  label?: string;
}

export interface Workspace {
  id: string;
  name: string;
  description?: string;
  client?: string;
  category: WorkspaceCategory;
  repos: WorkspaceRepo[];
  createdAt: string;
  updatedAt: string;
}

/** @deprecated Use Workspace instead */
export type Solution = Workspace;
/** @deprecated Use WorkspaceRepo instead */
export type SolutionRepo = WorkspaceRepo;
/** @deprecated Use WorkspaceCategory instead */
export type SolutionCategory = WorkspaceCategory;

// ─── Server API response shapes ──────────────────────────────────────────────

export interface ServerWorkspace {
  repo_id: string;
  name: string;
  path: string;
  stack: string[];
  libs: string[];
  tags: string[];
  status: string;
  indexed_at?: string;
  last_error?: string;
  // Aliases for existing UI code (populated by API client)
  repoId: string;
  indexedAt?: string;
  lastError?: string;
  partiallyIndexed?: boolean;
}

/** Shape returned by GET /api/workspaces (workspace groups, not individual repos). */
/** The resolved workflow config as the daemon serves it (#76): shipped
 *  defaults under global `workflow.*` settings under the workspace's ACP
 *  overrides; `acp` names the override source, null for globals only. */
export interface WorkflowConfigView {
  issue_tool: string;
  spec_tool: string;
  flow: string;
  parallel: string;
  pr_approval: string;
  command_approval: string;
  review_depth: string;
  review_adversarial: string;
  acp: string | null;
}

export interface WorkspaceListItem {
  id: string;
  name: string;
  description?: string | null;
  client?: string | null;
  goal?: string | null;
  maturity: string;
  stack: { languages?: string[]; frameworks?: string[]; runtimes?: string[]; services?: string[] };
  /** Small icon union. `kind:"kanji"` → `value` is a single glyph;
   *  `kind:"image"` → `value` is a URL/path from the workspace-icon pipeline.
   *  The wire may send an empty `{}` (nothing inferred yet) or `null`. */
  icon?: { kind?: string; value?: string; /** For an image: whether the daemon can serve it. */ available?: boolean } | null;
  preferred_acp?: string;
  /** Workspace "purpose" text — sourced from `sensei.workspaces.goal` and
   *  exposed by the list endpoint as `vision`. Null when absent. */
  vision?: string | null;
  /** The Dōjō membership this workspace is bound to (`workspaces.dojo_id`), or null
   *  when unbound. Drives the About-panel binding chip's confirmed state. */
  dojo_id?: string | null;
  /** COUNT of the workspace's repo-root folders (not nested subfolders). */
  repos_count?: number;
  /** COUNT of the workspace's linked libraries. */
  libs_count?: number;
  /** MAX(sessions.started_at) for the workspace, ISO. Null when never run. */
  last_session_at?: string | null;
  /** COUNT of sessions in the last 7 days. Also available via the /ftr fanout. */
  sessions7d?: number;
  [key: string]: unknown;
}

export interface WorkspaceSummary {
  repoId: string;
  name: string;
  path: string;
  stack: string[];
  libs: string[];
  tags: string[];
  status: string;
  indexedAt?: string;
  functions: number;
  types: number;
  packages: number;
  modules: number;
  edges: number;
  solutions: Array<{ solutionId: string; solutionName: string; role: string }>;
}

export interface WorkspaceAnalysis {
  workspace_id: string;
  links: Array<{
    from_repo: string; to_repo: string; link_type: string;
    details: string[]; strength: number;
  }>;
  inferred_roles: InferredRole[];
  shared_libs: Array<{ name: string; repos: string[] }>;
}

/** @deprecated Use WorkspaceAnalysis instead */
export type SolutionAnalysis = WorkspaceAnalysis;

export interface InferredRole {
  repo_id: string;
  role: string;
  confidence: number;
  reasons: string[];
}

// ─── Graph Queries ───────────────────────────────────────────────────────────

/**
 * One end of a `calls` edge, as `/api/graph/callers` and `/api/graph/callees`
 * return it.
 *
 * NOT `FunctionDetail`, which is what both were typed as. The daemon sends
 * `file_path`/`line_start` and no `id` or `complexity`, so every field a reader
 * would reach for was `undefined` — silently, because the wrong type made it
 * look typed. Nothing consumed these yet, which is the only reason it never
 * surfaced.
 *
 * The verdict pair is the point of the row. `resolved: boolean` cannot tell
 * `declared_here` — the file declares the target itself — from `in_the_prelude`,
 * where the "target" is a guess at which identically-named thing was meant;
 * both are `true`. On the other side `no_import_in_scope` is a gap someone can
 * close and `external_boundary` is the indexed world ending, and a reader
 * triaging one wants nothing to do with the other. Exactly one of the pair is
 * ever set. Both vocabularies are `sensei.reason_codes`, keyed by
 * `code_graph_rung` and `code_graph`.
 */
export interface CallNeighbour {
  name: string;
  kind: string | null;
  file_path: string | null;
  line_start: number | null;
  resolved: boolean;
  /** Which rung of the ladder placed the edge. `null` when it missed. */
  resolved_via: string | null;
  /** Where the ladder stopped. `null` when the edge was placed. */
  unresolved_reason: string | null;
  edge_kind: string;
  /**
   * Callees only. `indexer` — the ladder decided at scan time. `receiver_chain`
   * — the read path chased the receiver's type just now, which is why such a
   * row is `resolved` while claiming no rung.
   *
   * Absent on callers because that side deliberately does not chase: healing it
   * would put a placed row in the same payload as a coverage count that says
   * otherwise.
   */
  placed_by?: 'indexer' | 'receiver_chain';
  /** Callees only. `internal` | `external` | `unknown` (no target node). */
  locality?: string;
}

export interface TypeDetail {
  id: string;
  name: string;
  file: string;
  line: number;
  kind: string;
}

export interface DocDrift {
  doc_id: string;
  doc_path: string;
  edge_type: string;
  changed_target: string;
}

// ─── Libraries ───────────────────────────────────────────────────────────────

export interface LibEntry {
  id: string;
  name: string;
  ecosystem?: string;
  version?: string | null;
  description?: string | null;
  pageCount?: number;
  repos: string[];
  repoCount: number;
  /** The packages the library publishes (from its manifest), folded into it. */
  packages?: string[];
  skillCount?: number;
  agentCount?: number;
}

/** A skill or agent a library provides (its `sensei.library.json`). */
export interface LibCapability {
  name: string;
  focus: string | null;
  body: string | null;
  source?: string | null;
  version_range?: string | null;
}

/** One doc page a library's docs hold. */
export interface LibPage {
  title: string;
  component: string | null;
  description?: string | null;
  content: string | null;
  location?: string | null;
}

export interface LibDoc {
  id: string;
  title: string;
  url: string;
  summary: string;
  content?: string;
  source_type: string;
  component: string;
  indexed_at: string;
}

export interface DepVersion {
  lib_name: string;
  version: string;
  raw_version: string;
  source: string;
  dev: boolean;
}

// ─── Sessions ────────────────────────────────────────────────────────────────

export interface SessionData {
  stats: Record<string, unknown> | null;
  sessions: Array<{
    // workspace is LEFT JOINed from the session's workspace_id, so it can be null
    // for a session whose folder isn't linked to a workspace yet.
    id: string; task: string; workspace: string | null; startedAt: string;
    completedAt?: string; outcome?: string; summary?: string;
    cost?: number; tokensIn?: number; tokensOut?: number; ftr?: number | null;
    // First-try-right feed carries a rework count (rendered by lib/ftr correctionsView).
    // Optional on the wire so pre-fix daemons still parse.
    corrections?: number;
  }>;
  toolUsage: unknown[];
  benchmarkPairs: unknown[];
}

// ── Observatory · Sessions digest (Slot 6) ────────────────────────────────
// Wire shape for the range/workspace-scoped `GET /api/sessions?range=&workspace=`.
// `outcome` is the real `sensei.session_outcome` enum; `agent` is the captured
// assistant family ("claude" / "zed"). `ftr` is a boolean on this endpoint
// (true = first-try-right) or null when the session isn't scored yet.
export type SessionOutcome =
  | 'completed' | 'corrected' | 'blocked' | 'partial' | 'abandoned';

export interface SessionRow {
  id: string;
  workspace: string | null;
  task: string;
  summary: string | null;
  // Kept string-tolerant so an unrecognized daemon enum value renders neutral
  // rather than throwing — the quality mapper handles the known five.
  outcome: SessionOutcome | string;
  ftr: boolean | null;
  turns: number;
  corrections: number;
  startedAt: string;
  completedAt: string | null;
  agent: string | null;
  // Populated only for multi-repo workspaces once the daemon LEFT JOINs
  // sensei.folders for `role`. Absent on the current endpoint, so the
  // session row's folder-role chip stays dormant until then.
  folderRole?: string | null;
  // Transcript-captured usage (null when the source carried none — never a
  // fabricated 0): input/output tokens, gap-aware active duration (seconds),
  // and the inference provider/model that ran the session.
  tokensIn?: number | null;
  tokensOut?: number | null;
  durationSecs?: number | null;
  provider?: string | null;
  model?: string | null;
  /** Active time filed by the hour it happened: `[epoch hour, agent ms, user ms]`.
   *  null until the session is analysed — unknown, never an empty day. */
  activeByHour?: [number, number, number][] | null;
}

/** Work in one hour: `[epoch hour, turns, corrected turns, tokens in, tokens out]`;
 *  tokens are null where no transcript turn was captured (unknown, not 0). */
export type HourActivity = [number, number, number, number | null, number | null];

export interface SessionsDigest {
  sessions: SessionRow[];
  /** The work by the hour it happened — what the day charts file by local day. */
  activity: HourActivity[];
}

// ── Observatory · Today (home screen) ──────────────────────────────────────
// Wire shapes for GET /api/observatory/today and /api/observatory/ftr. The
// daemon owns the early/mature decision and the koan/insights/adopted
// assembly — the screen renders these fields, it does not derive them.
export interface ObservatoryTodayHero {
  kanji: string;
  koan: string;
  body: string;
  /** Projected effect, e.g. "Projected FTR +14%". Null when not quantified. */
  impact: string | null;
  /** Next-step CTA label. Null in the early state (no confident action yet). */
  action: string | null;
  /** Provenance, e.g. "from s-2891 · s-2889". May be empty. */
  source: string;
  /** Relative recency, e.g. "noticed 2 days ago". May be empty. */
  noticed: string;
}

export interface ObservatoryInsight {
  kanji: string;
  label: string;
  text: string;
  tag: string;
  tone: 'warn' | 'good' | 'mute';
}

export interface ObservatoryAdopted {
  when: string;
  what: string;
  scope: string;
  source: string;
}

export interface ObservatoryToday {
  greeting: string;
  today: string;
  dataMaturity: 'early' | 'mature';
  hero: ObservatoryTodayHero;
  insights: ObservatoryInsight[];
  adopted: ObservatoryAdopted[];
  // Daemon-selected recent sessions in the standard wire-session shape; the
  // page re-shapes them via toRecentSessions for the RecentSessions template.
  recentSessions: SessionData['sessions'];
}

export interface ObservatoryFtr {
  /** 14-day FTR, 0..1 — null when there are no analyzed sessions in the window
   *  (honest no-data, rendered "—"; never a fabricated 0%). */
  ftr14d: number | null;
  /** Prior-14d FTR for the trend arrow — null when the prior window is empty. */
  ftr14dPrev: number | null;
  ftrTrend: number[];
  sessions7d: number;
}

export interface IndexError {
  repo_id: string;
  file_path: string;
  error: string;
  adapter?: string;
  timestamp: string;
}

// ── Workspace detail types ──────────────────────────────────────────────────
export interface WorkspaceMemory {
  id: string;
  name: string;
  title: string;
  kind: string;
  type: string;
  strength: number;
  scope: string;
  // Anatomy fields — surfaced by the Memory Anatomy detail drawer.
  // `content` is the What/Because body the analyzer stored, `impact`
  // is the Consequence, and the two counts are the evidence tally.
  content?: string;
  impact?: string | null;
  reinforcedCount?: number;
  violatedCount?: number;
  scopeFilter?: string | null;
  // Ready-to-share lane — `generalised` is sensei's assessment that this memory
  // has been rewritten stack-agnostic and is safe to widen up the scope ladder;
  // `generalisedContent` carries that portable rewrite (null until generalised).
  // Both are served by GET /api/workspaces/{id}/memories.
  generalised?: boolean;
  generalisedContent?: string | null;
  /** MAX(reinforced_at, violated_at) — null for freshly minted memories. */
  lastRelevantAt?: string | null;
}

export interface DriftItem {
  id: string;
  file: string;
  status: string;
  confidence: number;
  detail?: string;
  /** What the doc claims the referenced symbol looks like. */
  expectedSignature?: string | null;
  /** What the code actually has. Null when `status = broken` (the target
   *  was deleted or renamed). */
  actualSignature?: string | null;
}

export interface PatternEntry {
  id: string;
  name: string;
  kind: string;
  members: string[];
  confidence: number;
  is_anti_pattern: boolean;
  lifecycle?: string;
  /** Human-readable description of the pattern and why it matters. */
  description?: string | null;
  /** Code example showing the pattern (or the anti-pattern to avoid). */
  example?: string | null;
  /** Free-form enforcement guidance surfaced when lifecycle = rule. */
  enforcement?: string | null;
  /** Signed FTR delta between the pattern's folder and the workspace baseline.
   *  Positive → the pattern's locus performs above the workspace average;
   *  negative → below. Null when either baseline can't be computed. */
  ftrDelta?: number | null;
  /** How many code sites carry this pattern (or the anti-pattern). */
  instanceCount?: number;
  /** For the folded "rework hotspots" anti-pattern (#287): its files, grouped
   *  by top-level directory, largest group first. */
  groups?: Array<{ directory: string; files: string[] }>;
}

export interface Recommendation {
  id: string;
  title: string;
  description?: string;
  why?: string;
  impact?: string;
  status: string;
  priority?: number;
  verdict?: string;
  urgency?: string;
  baseline_ftr?: number | null;
  current_ftr?: number | null;
  acted_at?: string | null;
  measured_at?: string | null;
  /** What the recommendation asks for (`revise_rule`, `write_skill`, `audit_stale`, …). */
  actionType?: string | null;
  /** The absolute path of the file a rework hotspot is about; null when it is not
   *  about one file, or the file could not be resolved. */
  file?: string | null;
}

// ── Observatory · Insights (Learnings triage) ──────────────────────────────
// Wire shapes for `GET /api/insights` — the server-side triage aggregator.
// Every item carries a server-assigned `column` ("now" | "soon" | "settled");
// the client trusts that label and never re-buckets.

export type InsightColumn = 'now' | 'soon' | 'settled';

/** Workspace reference for the filter-chip strip. */
export interface InsightWorkspaceRef {
  id: string;
  name: string;
  kanji: string;
  /** MAX(sessions.started_at), ISO — drives the Insights filter's "recent 3"
   *  chips. Null when the workspace has never run a session. */
  last_session_at?: string | null;
}

/** A pending recommendation, pre-bucketed. `name` is the workspace name;
 *  `impact` is a plain-language sentence (may be null). */
export interface InsightRecommendation {
  id: string;
  urgency: string;
  title: string;
  why: string | null;
  impact: string | null;
  evidence: string[];
  workspace_id: string;
  name: string;
  column: InsightColumn;
}

/** A memory row. Violated (`violated_count > 0`) memories land in Now;
 *  in-force memories in Settled sorted by strength. */
export interface InsightMemory {
  id: string;
  status: string;
  title: string;
  content: string;
  violated_count: number;
  strength: number;
  scope: string;
  workspace_id: string;
  column: InsightColumn;
}

/** A detected pattern. `lifecycle` = "suggested" (Soon) | "rule" (Settled). */
export interface InsightPattern {
  id: string;
  name: string;
  family: string | null;
  lifecycle: string;
  instance_count: number;
  workspace_id: string;
  column: InsightColumn;
}

/** A recurring correction cluster (top-N by count → Now). */
export interface InsightCorrection {
  id: string;
  text: string;
  suggestion: string | null;
  count: number;
  column: InsightColumn;
}

/** The whole triage board in one payload. */
export interface InsightsBoard {
  counts: { now: number; soon: number; settled: number };
  workspaces: InsightWorkspaceRef[];
  recommendations: InsightRecommendation[];
  memories: InsightMemory[];
  patterns: InsightPattern[];
  corrections: InsightCorrection[];
}

export interface WorkspaceSession {
  id: string;
  task: string;
  outcome: string | null;
  ftr: boolean | null;
  turns: number;
  corrections: number;
  provider: string | null;
  model: string | null;
  startedAt: string;
  completedAt: string | null;
}

// ── Diagnostic Log Types ──────────────────────────────────────────────────

export interface SystemInfo {
    os:        string;
    arch:      string;
    ram_gb:    number;
    cpu_cores: number;
}

export interface LogEntry {
    id:     string;
    ts:     string;
    level:  'info' | 'warn' | 'error';
    layer:  'ui' | 'api' | 'sidecar' | 'data_load';
    step:   string;
    msg:    string;
    data?:  Record<string, unknown>;
    err?:   string;
    stack?: string;
}

export interface BootstrapTrace {
    id:            string;
    ts:            string;
    action_type:   'check' | 'resolve' | 'instruct';
    step:          string;
    desc:          string;
    cmd:           string;
    exit:          number | null;
    out:           string;
    err:           string;
    ms:            number;
    ok:            boolean;
    fix_attempted: boolean;
    fix_approach:  string | null;
    fix_ok:        boolean | null;
}

export interface LogSession {
    id:          string;
    module:      string;
    started_at:  string;
    app_version: string;
    system_info: SystemInfo;
    // 'blocked' is a legacy bootstrap-engine (≤v0.2.2) outcome still present in
    // old session files — kept so the viewer can label it instead of falling
    // through to the generic "fail" styling.
    outcome:     'success' | 'partial' | 'failed' | 'blocked';
    duration_ms: number;
    traces:      (BootstrapTrace | LogEntry)[];
}

// ─── Knowledge plane — federation sources ────────────────────────────────────

export interface KnowledgeSource {
  id: string;
  kind: string;
  name: string;
  url: string;
  namespace_id: string | null;
  direction: string;
  last_seq: number | null;
  enabled: boolean;
}

export interface NewKnowledgeSourceBody {
  url: string;
  name: string;
  namespace_id?: string;
}

export interface SyncStats {
  [k: string]: unknown;
}

// ─── Dōjō connections (memberships) ──────────────────────────────────────────
//
// Wire shape returned by `GET /api/dojo/memberships` — a top-level array whose
// items mirror `ConnectionView` in `crates/senseid/src/dojo/memberships.rs`.
// Each membership arrives with the signed-in persona's sync (#236 step 4e);
// nothing here carries a credential.

/** A local workspace bound to a membership via `workspaces.dojo_id`. */
export interface DojoBoundWorkspace {
  id: string;
  name: string;
}

/** One Dōjō connection as surfaced by `GET /api/dojo/memberships`. */
export interface DojoMembership {
  id: string;
  registry_url: string;
  tenant_key: string;
  dojo_url: string;
  /** employer | client | community | personal. */
  kind: string;
  /** contributor | maintainer | lead | admin. */
  role: string;
  /** sso | github_oauth | device_code. */
  authenticated_via: string;
  /** named | anonymous | dereferenced. */
  attribution_default: string;
  /** Git-remote owner slugs this membership covers (lowercased) — the
   *  org-tagging that drives infer-at-detect auto-bind. */
  org_slugs: string[];
  /** healthy | stale | error | authenticating. */
  sync_status: string;
  last_seq: number;
  last_heartbeat_at: string | null;
  enabled: boolean;
  bound_workspaces: DojoBoundWorkspace[];
  /** The session slot of the identity this membership belongs to — the key the
   *  identity list (`sessionSlot`) and sync rows (`persona`) use. `null` when no
   *  identity is bound or the bound one is signed out. */
  persona_slot: string | null;
}

/** The inferred (confirm-inferred) workspace→Dōjō binding surfaced in the workspace
 *  About panel — `GET /api/workspaces/{id}/dojo-suggestion`. The user confirms it
 *  (`POST …/dojo-binding`); it is never auto-committed. */
export interface DojoBindingSuggestion {
  membership_id: string;
  /** employer | client | community | personal. */
  kind: string;
  /** The workspace's git-remote owner slug that matched the membership. */
  matched_slug: string;
  tenant_key: string;
  dojo_url: string;
}

// ─── A tool run through its MCP server (Instruments Playground) ──────────────
//
// `POST /api/instruments/mcp-servers/{id}/call`: the server's `tools/call`
// result as it sent it, its own `isError`, and the round trip in ms.

export interface McpToolCallResult {
  result: unknown;
  isError: boolean;
  duration_ms: number;
}

// ─── Session tool timeline (Instruments Replay tab) ──────────────────────────
//
// Wire shape returned by `GET /api/sessions/{id}/tool-timeline`. One row per
// tool call, PreToolUse ↔ PostToolUse paired by `tool_use_id`; `durationMs` is the
// engine's measure. Mirrors the JSON keys the
// daemon emits from `pg_store::get_session_tool_calls`.

export interface SessionToolCall {
  callId: number;
  toolName: string;
  family: string;
  request: unknown;
  response: unknown | null;
  success: boolean | null;
  startedAtMs: number;
  completedAtMs: number | null;
  durationMs: number | null;
  startedAt: string;
  completedAt: string | null;
  /** True when the PostToolUse hasn't landed yet (call in-flight or aborted). */
  inFlight: boolean;
  /** Claude Code's id for the call — what pairs request and response (#238).
   *  Null on a call captured without one, which is then shown unpaired. */
  toolUseId: string | null;
  /** The subagent that made the call; null for the main loop. */
  agentId: string | null;
  agentType: string | null;
}

export interface SessionToolTimeline {
  sessionId: string;
  calls: SessionToolCall[];
  count: number;
}

// ─── #84 T2 Slice C — Replay tab session timeline (with #90 verdicts) ────────
// Response shape of GET /api/sessions/{id}/replay. Each call row is the
// paired PreToolUse↔PostToolUse pair plus the tool_call_verdicts join
// (verdict / confidence / verdictReason are null when unclassified).

export interface SessionReplayCall extends SessionToolCall {
  /** PostToolUse event id — the join key for the verdict. */
  postEventId: number | null;
  /** #90 classification: 'used' | 'partial' | 'ignored' | null. */
  verdict: 'used' | 'partial' | 'ignored' | null;
  /** Classifier confidence in [0, 1], or null when unclassified. */
  confidence: number | null;
  /** Short human-readable reason string from the classifier. */
  verdictReason: string | null;
}

export interface SessionReplayResponse {
  sessionId: string;
  calls: SessionReplayCall[];
  count: number;
  /** #90 session-level verdict summary. */
  summary: { used: number; partial: number; ignored: number; total: number };
  /** Number of verdict rows written by the classify pass (0 unless
   *  `?classify=true` was set on the request). */
  classified: number;
}

// ─── #84 T2 Slice A — discovered MCP servers ─────────────────────────────────

export interface McpServerRow {
  id: string;
  acp_family: string;
  mcp_key: string;
  /** Claude Code's MCP config scope (`.mcp.json` in the repo is its `project`). */
  scope: 'user' | 'project';
  workspace_id: string | null;
  config_source: string;
  command: string;
  args: unknown[];
  env: Record<string, unknown>;
  enabled: boolean;
  connection_state: 'unknown' | 'connected' | 'error' | 'disabled';
  last_error: string | null;
  last_seen_at: string;
  discovered_at: string;
}

// ─── #84 T2 Slice B — per-server tool manifest cache ─────────────────────────

export interface McpServerToolsManifest {
  id: string;
  server_id: string;
  tools: unknown[];
  tool_count: number;
  probed_at: string;
  ttl_seconds: number;
  error: string | null;
  protocol_version: string | null;
  server_name: string | null;
  server_version: string | null;
  age_seconds: number;
  /** Only present when the caller asked to skip probing and got stale cache. */
  stale?: boolean;
}

// ─── Memory share batches (T3 Slice 2.2) ─────────────────────────────────────

export type MemoryShareBatchStatus = 'proposed' | 'approved' | 'rejected' | 'withdrawn';

export interface MemoryShareBatch {
  id: string;
  status: MemoryShareBatchStatus;
  note: string | null;
  createdAt: string;
  decidedAt: string | null;
  memberCount: number;
}

// ─── Manual impact-verdict log (T3 Slice 3) ──────────────────────────────────

export type ImpactVerdict = 'pending' | 'success' | 'mixed' | 'failure';

export interface ImpactVerdictEntry {
  id: string;
  sessionId: string | null;
  memoryId: string | null;
  title: string;
  note: string | null;
  verdict: ImpactVerdict;
  createdAt: string;
  decidedAt: string | null;
  /** Daemon-suggested next action (#569 D74): 'retire' on a mixed verdict
   *  linked to a memory, else null. The UI offers, never auto-applies. */
  suggestedAction: 'retire' | null;
}

// ─── Workspace-scoped MCP tool stats (T2 Slice F) ──────────────────────────────

/** Whether a sensei tool reads (`query`) or changes something (`action`). */
export type McpToolKind = 'query' | 'action';

export interface WorkspaceMcpToolStat {
  id: string;
  name: string;
  mcp: string;
  kind: McpToolKind;
  summary: string;
  calls: number;
  errors: number;
  avgDurationMs: number | null;
  ftr: number | null;
  lastUsedAt: string | null;
}

// ─── Observatory tool signals (T2 Slice D-lite) ──────────────────────────────

export type SignalVariant = 'warn' | 'opportunity' | 'unused' | 'win';

export interface ToolSignal {
  tool_name: string;
  variant: SignalVariant;
  title: string;
  detail: string;
}

// ─── Service scoping (T2 Slice B) ────────────────────────────────────────────

export interface WorkspaceService {
  id: string;
  name: string;
  displayName: string;
  publisher: string | null;
  protocol: string;
  kind: string;
  summary: string | null;
  toolsCount: number;
  verified: boolean;
  installed: boolean;
  /** Effective enable state (scoped > global > default true). */
  enabledForWorkspace: boolean;
  /** Raw scoped override for this workspace; null when no override row exists. */
  scopedEnabled: boolean | null;
  /** Raw global scope; null when no global row exists. */
  globalEnabled: boolean | null;
}

// ─── Instruments · Health L1 source grid ─────────────────────────────────────
// Shape of GET /api/instruments/tools-health — one row per registered source
// (a builtin assistant tool set, or a probed MCP server). Drives the L1
// "which sources earn their keep?" grid on the Instruments · Health surface.

export interface ToolHealthSource {
  assistant_family: string;
  source_type: 'mcp' | 'builtin';
  source_key: string;
  name: string;
  /** Normalised connection flag — the UI's primary discriminator. */
  connected: boolean;
  /** Raw enum from sensei.mcp_servers (unknown|connected|error|disabled), or
   *  null for builtin / never-probed sources. */
  connection_state: string | null;
  server_id: string | null;
  /** Null when the server was never probed — the card must then show
   *  `registered —` and omit the share bar (share_invoked is also null). */
  tools_registered: number | null;
  tools_invoked_14d: number;
  calls_14d: number;
  /** tools_invoked_14d / tools_registered for probed sources; null otherwise. */
  share_invoked: number | null;
}

export interface ToolsHealth {
  sources: ToolHealthSource[];
}

// ─── Cached tool insights (T2 Slice D) ───────────────────────────────────────

export interface ToolInsight {
  toolName: string;
  computedAt: string;
  metrics: {
    callCount?: number;
    errorCount?: number;
    errorRate?: number;
    avgDurationMs?: number | null;
    lastUsedAt?: string;
    // #84 T2 Slice D — 14d verdict split merged in by
    // aggregate_tool_insights. Present on every metrics row after the
    // Slice D commit, defaulting to 0 for tools with no classified
    // verdicts in the window.
    usedCount?: number;
    partialCount?: number;
    ignoredCount?: number;
    verdictTotal?: number;
    usedPct?: number;
    partialPct?: number;
    ignoredPct?: number;
    verdictWindowDays?: number;
  };
  variant: SignalVariant | null;
  title: string | null;
  detail: string | null;
}

// ─── Workspace window · Overview (Slot 4) ──────────────────────────────────────
// Shape of GET /api/workspaces/{id}/overview — a server-side assembler that
// composes the workspace window's landing pane from several sources. The wire is
// camelCase throughout, except the top-level `top_recommendation` key.

export interface WorkspaceOverviewFolder {
  id: string;
  name: string;
  /** Folder-workspace membership role (backend/frontend/library/…); null when
   *  the folder has no assigned role. */
  role: string | null;
  primary: boolean;
}

export interface WorkspaceOverviewHeader {
  id: string;
  name: string;
  /** Single glyph from the workspace's icon; 場 when nothing is set. */
  kanji: string;
  client: string | null;
  goal: string | null;
  /** 14-day rolling FTR, 0..1 — the same store-backed FTR number
   *  (workspace_metrics, metric='ftr') the workspaces-index card reads, so the
   *  two numbers never disagree. Null when the workspace has no analyzed sessions
   *  in the window (honest no-data, rendered "—"; never a fabricated 0%). */
  ftr: number | null;
  warn: boolean;
  sessions7d: number;
  folders: WorkspaceOverviewFolder[];
}

export interface WorkspaceOverviewTopRec {
  id: string;
  title: string;
  why: string;
  /** Session ids backing the recommendation; may be empty. */
  evidence: string[];
  /** Preferred ACP to route the rec to; null when none is set. */
  defaultAcp: string | null;
}

export interface WorkspaceOverviewStats {
  sessions7d: number;
  sessions7dCorrected: number;
  memories: { total: number; readyToShare: number; toMerge: number };
  docDrift: { open: number; referencedDocs: number };
}

export interface WorkspaceOverviewSession {
  id: string;
  title: string;
  startedAt: string;
  completedAt: string | null;
  corrections: number;
  ftr: boolean;
  /** Folder role for the repo this session touched; null for single-repo
   *  workspaces or unassigned folders. */
  role: string | null;
}

export interface WorkspaceOverview {
  workspace: WorkspaceOverviewHeader;
  top_recommendation: WorkspaceOverviewTopRec | null;
  stats: WorkspaceOverviewStats;
  recentSessions: WorkspaceOverviewSession[];
}

// ─── Dōjō downstream inbox (Observatory · Upgrades · C7) ──────────────────────
//
// Wire shape returned by `GET /api/upgrades[?include_muted=1]` — the daemon's
// downstream inbox of APPROVED Dōjō / Collective artifacts pulled back for the
// user to Apply / Mute / Pin. Mirrors `InboxItem` in
// `crates/senseid/src/collective/inbox.rs` (serde renames `kind` → `type`) plus
// the `ArtifactScope` / `Attribution` jsonb shapes from the `dojo-protocol`
// crate. Muted items are hidden unless `include_muted`; pinned float to the top;
// `unread_count` is the number of items still `pending`.

/** The six downstream artifact kinds — `dojo.artifact_kind`. */
export type DojoUpgradeType = 'principle' | 'pattern' | 'prompt' | 'guard' | 'skill' | 'agent';

/** Local override state of an inbox item — `dojo_inbox.state`. */
export type DojoUpgradeState = 'pending' | 'applied' | 'muted' | 'pinned';

/** Scope tag deciding where an artifact applies — the `dojo.artifacts.scope`
 *  jsonb. Every field is optional (an unscoped artifact applies everywhere). */
export interface DojoUpgradeScope {
  company?: string;
  team?: string;
  /** The dōjō wire's word (dojo-protocol `ArtifactScope.project`): a workspace name. */
  project?: string;
  stack?: string;
}

/** How the artifact is credited — the `dojo.artifacts.attribution` jsonb.
 *  `dereferenced: true` marks client-work whose source reference was stripped. */
export interface DojoUpgradeAttribution {
  /** named | anonymous | dereferenced (string-tolerant on the wire). */
  mode: DojoUpgradeAttributionMode | string;
  author?: string;
  org?: string;
  anonymous_id?: string;
  dereferenced: boolean;
}

export type DojoUpgradeAttributionMode = 'named' | 'anonymous' | 'dereferenced';

/** One downstream artifact as surfaced by `GET /api/upgrades`. `type` and
 *  `state` are kept string-tolerant so a new wire value renders neutral rather
 *  than throwing — wire-API-wins. */
export interface DojoUpgrade {
  id: string;
  membership_id: string;
  type: DojoUpgradeType | string;
  title: string;
  body: string;
  scope: DojoUpgradeScope;
  attribution: DojoUpgradeAttribution;
  state: DojoUpgradeState | string;
  /** Why an Apply didn't land (a deferred kind, or a scope mismatch). */
  note?: string;
  /** Set once an Applied principle/pattern lands as a `sensei.memories` row. */
  applied_memory_id?: string;
  received_at?: string;
}

/** Response shape of `GET /api/upgrades`. */
export interface DojoUpgradesResponse {
  artifacts: DojoUpgrade[];
  unread_count: number;
}

// ─── Share review (Observatory · Share review · C11) ─────────────────────────
//
// Wire shapes of `GET /api/share-review/next-batch` and
// `POST /api/share-review/{batch}/publish`. Derived from the Rust `BatchPreview`
// / `ItemPreview` / `ContributeOutcome` / `ItemOutcome` structs in
// `crates/senseid/src/dojo/contribute.rs`. The upstream publish-gate: the next
// approved-but-unsent batch with its per-item dereference PREVIEW. `type`,
// `state`, attribution.mode and `result` stay string-tolerant so a new wire
// value renders neutral rather than throwing — wire-API-wins. Attribution reuses
// `DojoUpgradeAttribution` (the same `dojo.artifacts.attribution` jsonb shape as
// the downstream Upgrades inbox).

/** One item as previewed on the share-review surface — the redacted text about
 *  to leave, plus whether it is held for residual identifier risk. `held` items
 *  never ship this batch; `queued` items ship on publish. `will_dereference`
 *  marks client-work whose source reference is stripped (mandatory — the user
 *  cannot override it). */
export interface ShareReviewItem {
  memory_id: string;
  type: DojoUpgradeType | string;
  title: string;
  body: string;
  /** The synthetic example shipping alongside `body` — invented to illustrate
   *  the rule, never taken from the raw memory. Absent when the generalisation
   *  produced none, and always absent on a `held` item. */
  example?: string;
  attribution: DojoUpgradeAttribution;
  will_dereference: boolean;
  /** `queued` (ships next batch) or `held` (won't ship — residual risk, or
   *  nothing generalised for this memory yet). */
  state: 'queued' | 'held' | string;
}

/** The next approved-but-unsent batch preview surfaced by
 *  `GET /api/share-review/next-batch`. */
export interface ShareReviewBatch {
  batch_id: string;
  /** The routed destination tenant keys (`[]` when unbound / no memberships). */
  destination: string[];
  /** Cadence controls (Observatory · Collective / C9) are not modelled yet —
   *  currently always `manual`. */
  cadence: string;
  next_batch_at?: string;
  items: ShareReviewItem[];
}

/** Response of `GET /api/share-review/next-batch` — `batch: null` when nothing
 *  is pending. */
export interface ShareReviewResponse {
  batch: ShareReviewBatch | null;
}

/** Per-item outcome kind of a publish — the `result` tag of the Rust
 *  `ItemResult`. `published` landed (with `seq`/`remote_id`);
 *  `held_residual_risk` was refused by the confidentiality gate;
 *  `queued_retry` left queued after a transient failure; `already_sent` was
 *  deduped; `error` carries a `message`; `no_destination` had no routed Dōjō. */
export type PublishResultKind =
  | 'published'
  | 'staged'
  | 'held_residual_risk'
  | 'queued_retry'
  | 'already_sent'
  | 'error'
  | 'no_destination';

/** The outcome of contributing one memory to one destination — the Rust
 *  `ItemOutcome` (`result` flattened onto the row). */
export interface PublishItemOutcome {
  memory_id: string;
  membership_id?: string;
  tenant_key?: string;
  kind: DojoUpgradeType | string;
  result: PublishResultKind | string;
  /** Present when `result === 'published'`. */
  seq?: number;
  remote_id?: string;
  /** Present when `result === 'error'`. */
  message?: string;
}

/** Response of `POST /api/share-review/{batch}/publish` — the Rust
 *  `ContributeOutcome` (per-item outcomes plus roll-up counts). */
export interface PublishBatchOutcome {
  batch_id: string;
  published: number;
  held: number;
  queued: number;
  errored: number;
  already_sent: number;
  items: PublishItemOutcome[];
}

// ─── Collective sharing preferences (Observatory · Collective · C9) ──────────
//
// Wire shape of `GET/PUT /api/preferences/collective`. The daemon always
// returns a FULL object — the stored row, or the defaults when unset — and PUT
// is a whole-object full-replace (any omitted field takes its default), echoing
// back the saved object with a fresh `updated_at`. A bad enum / unknown category
// key / non-boolean category value is a 400 `{ "error": "..." }`. So the client
// holds the full object and does read-modify-write: mutate one field, PUT the
// whole thing, adopt the returned saved object as the new truth.

/** Where shared insight leaves the machine. `both` = global + dojo at once —
 *  a single enum here, not two independent toggles on the wire. */
export type CollectiveDestination = 'none' | 'global' | 'dojo' | 'both';

/** How often batches are prepared. */
export type CollectiveCadence = 'manual' | 'daily' | 'weekly';

/** Default authorship applied to what is shared. `dereferenced` (strip the
 *  source reference) is the safest and the wire default. */
export type CollectiveAttribution = 'named' | 'anonymous' | 'dereferenced';

/** The seven share categories — all keys always present, stable order. */
export type CollectiveCategoryKey =
  | 'memory'
  | 'pattern'
  | 'rule'
  | 'prompt'
  | 'guard'
  | 'skill'
  | 'agent';

/** Per-category share on/off. Every key is always present on the wire. */
export type CollectiveCategories = Record<CollectiveCategoryKey, boolean>;

/** The full collective-sharing preferences object. */
export interface CollectivePreferences {
  destination: CollectiveDestination;
  cadence: CollectiveCadence;
  categories: CollectiveCategories;
  attribution_default: CollectiveAttribution;
  /** RFC-3339 once saved; null while still on defaults. */
  updated_at: string | null;
}

// ── Observatory · Logs (activity logs) ─────────────────────────────────────
// Wire shape of a `GET /api/logs` row (see senseid logs handler `query_logs`).
// The daemon SELECTs `id, level, running_on, logged_at, message, context,
// data, error` and re-labels `running_on` → `source` in the JSON.

/** Ordered severity levels the daemon writes. `level` is kept as `string`
 *  on the row for forward-compatibility, but these are the known values. */
export type LogLevel = 'trace' | 'debug' | 'info' | 'warn' | 'error';

/** One structured log row from `GET /api/logs`. `context` is always an object
 *  (defaults to `{}`); `data`/`error` are null unless the writer set them.
 *  `source` (the daemon's `running_on`) is null until the writer populates it. */
export interface LogRow {
  id: string;
  /** One of `LogLevel` in practice; typed wide so an unknown level renders. */
  level: string;
  /** `running_on` — daemon / cli / mcp / app. Null when the writer omits it. */
  source: string | null;
  /** Top-level `module` column (tasks / scanner / analyzer / …) — a first-class
   *  field like `source`, not a `context` prop. Null when the writer omits it. */
  module: string | null;
  /** RFC-3339 timestamp. */
  logged_at: string;
  message: string;
  /** Free-form jsonb; carries `folder`, `path`, `method`, etc. */
  context: Record<string, unknown> | null;
  data: Record<string, unknown> | null;
  error: Record<string, unknown> | null;
}

/** One background worker from `GET /api/tasks/scheduled` (#96). Health fields
 *  (last_ok/last_error/next_run_at/interval_secs/avg_ms) are null until the
 *  daemon records run outcomes — render them as "—", not "healthy". */
/** One row of `GET /api/tasks/scheduled`, which reads `sensei.schedules`.
 *
 *  `enabled`, `window` and `days` are the three fields
 *  `PATCH /api/tasks/scheduled/{name}` can set. Before schedules became data the
 *  wire carried only a cadence, so a row could say how OFTEN a worker ran but
 *  not WHEN, or whether it was going to run at all. */
export interface ScheduledTask {
  name: string;
  description: string;
  /** False = never run on a schedule. On-demand paths are unaffected:
   *  disabling a SCHEDULE does not disable a CAPABILITY. */
  enabled: boolean;
  interval_secs: number | null;
  /** The allowed time-of-day window as the daemon labelled it (`22:00-05:00`),
   *  or null for any time. A window whose start is after its end wraps
   *  midnight — the daemon formats it, so this end never re-derives it. */
  window: string | null;
  /** ISO weekdays the worker may run on (1 = Mon … 7 = Sun). Null or empty
   *  means EVERY day — never "never". */
  days: number[] | null;
  /** RFC-3339, or null when the worker persists no last-run watermark. */
  last_run_at: string | null;
  last_ok: boolean | null;
  last_error: string | null;
  /** When it runs next (RFC-3339), from the daemon's own schedule rules —
   *  null when the schedule is disabled (#96). */
  next_run_at: string | null;
  /** Mean duration of the timed passes, in ms — null before the first (#96). */
  avg_ms: number | null;
  /** When the pass now in progress started (RFC-3339); null when idle (#283). */
  running_since: string | null;
}

// ─── Metric computation status (sensei.metric_status) ────────────────────────

/** One `sensei.reason_codes` entry, as served with either metric-status read.
 *
 *  `kind` is the axis that lets the UI tell fine from broken WITHOUT a rule of
 *  its own: `normal` clears itself (plain text), `refusal` is somebody's
 *  decision (show the remedy), `fault` needs attention. A `normal` code carries
 *  no `remedy` and no `actor` — the DDL enforces it — so `remedy === null` is
 *  never a gap to fill in with a guess.
 *
 *  `precedence` orders codes WITHIN this domain, lower = fix first. The client
 *  ranks with it rather than hardcoding an order, because the registry owns it. */
export interface MetricReason {
  code: string;
  kind: 'normal' | 'refusal' | 'fault';
  precedence: number;
  summary: string;
  detail: string;
  remedy: string | null;
  actor: string | null;
}

/** One (repository × metric) row of `GET /api/metrics/status?repo=`.
 *
 *  `sealed_through` / `watermark_updated_at` are null for a metric whose group
 *  has never run — an honest gap (`reason_code` says `never_computed`), never a
 *  fabricated date. `last_sha` is null everywhere today: the commit cadence the
 *  watermark table documents is unimplemented, which is why `cadence` is read
 *  off the column rather than a group name. */
export interface MetricStatusRow {
  repository_id: string;
  /** Null for a local-only repository — see MetricStatusResponse.repo_key. */
  repo_key: string | null;
  repository_name: string;
  metric: string;
  metric_group: string;
  /** `snapshot` = the group keeps no cursor: it computes current state only.
   *  Read off the DATA (which cursor columns are set), never a group list. */
  cadence: 'day' | 'commit' | 'snapshot';
  sealed_through: string | null;
  last_sha: string | null;
  watermark_updated_at: string | null;
  effective_from: string;
  effective_until: string | null;
  /** True = every consuming dōjō switched this metric off for this repository.
   *  The daemon MIRRORS the ruling; the write goes to the dōjō that owns it. */
  deactivated: boolean;
  deactivated_observed_at: string | null;
  /** A key into `MetricStatusResponse.reasons`. Never rendered raw. */
  reason_code: string;
  /** The last day this pair actually produced a value, independent of any cursor.
   *  The evidence that separates "never ran" from "runs, but keeps no cursor" —
   *  keying that on the watermark alone described 12 working pairs as never-run. */
  last_computed_on: string | null;
}

/** `GET /api/metrics/status?repo=<repo_key|uuid>` — one repository's metrics.
 *
 *  `repo_key` is null for a local-only repository (no remote, so no key). That
 *  is not missing data: it is the reason no dōjō can rule on its metrics, so the
 *  activation toggle does not apply. `repository_id` always addresses it. */
export interface MetricStatusResponse {
  repository_id: string;
  repo_key: string | null;
  name: string | null;
  metrics: MetricStatusRow[];
  reasons: Record<string, MetricReason>;
  count: number;
}

/** One repository in `GET /api/metrics/status/summary`. `by_reason` is a
 *  code → count map; `total` is the sum, which equals the registry size. */
export interface MetricStatusSummaryRow {
  repository_id: string;
  repo_key: string | null;
  name: string;
  by_reason: Record<string, number>;
  total: number;
}

/** `GET /api/metrics/status/summary` — the whole estate, aggregated. Bounded by
 *  repository count, unlike the per-metric read (`repositories × metrics`). */
export interface MetricStatusSummary {
  count: number;
  repositories: MetricStatusSummaryRow[];
  reasons: Record<string, MetricReason>;
}

/** What `PATCH /api/dojo/metric-activation` reports back — the tenant's ruling
 *  as the dōjō re-read it, never an echo of the request.
 *
 *  `enabled: true` means NO stored row, which IS the default: the dōjō deletes
 *  rather than storing `true`, so a metric catalogued later is on everywhere
 *  without anyone touching a row. */
export interface MetricActivationOutcome {
  repoKey: string;
  metric: string;
  enabled: boolean;
  tenant: string;
}

// ─── Dōjō sync state (sensei.sync_state) ─────────────────────────────────────

/** One row of `GET /api/dojo/sync-state` — what has been agreed with the dōjō.
 *
 *  Both timestamps travel and answer different questions: `synced_at` is when the
 *  two sides last AGREED, `attempted_at` is when it was last TRIED. A failed row
 *  KEEPS its `synced_at` (the writer does not clear it), which is what separates
 *  "broken since Tuesday" from "never synced".
 *
 *  `state` is a four-value vocabulary, not a boolean, because `skipped` is
 *  deliberate (a private repository) and `error` is a fault. Collapsing them
 *  would either cry wolf about every private repo or hide real failures. */
export interface SyncStateRow {
  entity: string;
  entity_key: string;
  direction: 'push' | 'pull';
  /** `partial`: agreed except what `last_error` names; `synced_at` is set. */
  state: 'pending' | 'synced' | 'partial' | 'error' | 'skipped';
  /** The failure message, or on a `skipped` row the REASON — which is not a
   *  fault. Null on `synced`: the writer clears it, because a stale message
   *  beside a success reads as "it failed". */
  last_error: string | null;
  attempted_at: string | null;
  synced_at: string | null;
  updated_at: string;
  /** The identity (its Keychain session slot) whose sync last wrote this row;
   *  null on a row no sync has written since identities were recorded. */
  persona: string | null;
  /** What the reader can do about a `skipped` row, joined server-side from
   *  `sensei.reason_codes` (domain `repository_sharing`) — null when the
   *  reason names no code. The screen never keeps its own copy of this text. */
  remedy: string | null;
}

/** `GET /api/dojo/sync-state`. Rows arrive worst-first (error, pending, partial, skipped,
 *  synced) so a caller rendering the head of the list sees what needs attention
 *  without re-ranking. `counts` is the by-state tally for a summary line. */
export interface SyncStateResponse {
  count: number;
  counts: Record<string, number>;
  entities: SyncStateRow[];
}

// ─── On-demand local-model provisioning ──────────────────────────────────────

/** The phase of an on-demand local-model pull — the serde shape of
 *  `kernel::ProvisionPhase` (internally tagged on `phase`, snake_case) as
 *  returned by `GET /api/gateway/models/provision/status`. Discriminated union
 *  on `phase` so callers narrow to the payload-carrying variants. */
export type ProvisionPhase =
  | { phase: 'absent' }
  | { phase: 'queued' }
  | { phase: 'downloading'; done: number; total: number | null }
  | { phase: 'verifying' }
  | { phase: 'loading' }
  | { phase: 'ready' }
  | { phase: 'failed'; error: string };

/** One provisionable local model — a catalog entry with its current phase. The
 *  status endpoint lists every pullable model (phase `absent` before any pull),
 *  overlaying the supervisor's live phase once a pull is in flight. */
export interface ProvisionModel {
  id: string;
  name: string;
  phase: ProvisionPhase;
}

// ── Diagrams · Schema (#221) ────────────────────────────────────────────────
//
// The ER half of dbd's `SchemaModel` v2, as `GET …/diagrams/schema` serves it
// and `@rokkit/graph/schema`'s `toGraphInput` reads it. Spelled exactly as dbd
// serializes: a `false` flag and an absent note are OMITTED, so every flag is
// optional and absent means false.

export interface SchemaColumn {
  name: string;
  type: string;
  pk?: boolean;
  nn?: boolean;
  /** Typed by an enum. */
  en?: boolean;
  def?: string;
  fk?: boolean;
  uq?: boolean;
  note?: string;
}

export interface SchemaIndex {
  def: string;
  unique?: boolean;
  name?: string;
}

export interface SchemaTable {
  schema: string;
  name: string;
  kind: 'table';
  note?: string;
  noteMd?: string;
  columns: SchemaColumn[];
  indexes?: SchemaIndex[];
}

/** A view, materialized view, function or procedure — no columns. */
export interface SchemaEntity {
  schema: string;
  name: string;
  kind: 'view' | 'materialized_view' | 'function' | 'procedure';
  note?: string;
  noteMd?: string;
}

export interface SchemaRefEnd {
  s: string;
  t: string;
  c: string;
}

/** One column pair of a foreign key. */
export interface SchemaRef {
  from: SchemaRefEnd;
  to: SchemaRefEnd;
  action?: 'cascade' | 'restrict' | 'set_null' | 'set_default' | 'no_action';
}

export interface SchemaDep {
  from: { s: string; n: string };
  to: { s: string; n: string };
  kind: 'reads' | 'writes' | 'calls' | 'member';
  /** The target is no described object — a built-in or a dangle. Dim, never drop. */
  unresolved?: boolean;
}

export interface SchemaPayload {
  version: number;
  tables: SchemaTable[];
  refs: SchemaRef[];
  entities: SchemaEntity[];
  deps: SchemaDep[];
  /** dbd's v3 `enums`: each enum and its values, in order. */
  enums: SchemaEnum[];
}

export interface SchemaEnum {
  schema: string;
  name: string;
  values: string[];
  note?: string;
  noteMd?: string;
}

// ── Pruner (#247) ───────────────────────────────────────────────────────────

/** What one prune removed: folders (with their files and graph), repository
 *  rows no other checkout still uses, and workspaces that prune left empty. */
export interface PruneReport {
  folders: number;
  repositories: number;
  workspaces: number;
}

/** A repository root under a watch root — what stops syncing if the root goes. */
export interface RootRepository {
  name: string;
  path: string;
  kind: 'git' | 'standalone';
}

/** Removing a root REQUIRES a decision: keep the data and stop syncing, or
 *  remove everything it held. */
export type RootRemovalDecision = 'keep' | 'remove';

export type RootRemovalResult =
  | { ok: true; kept: true }
  | { ok: true; kept: false; pruned: PruneReport };

export interface PruneResult {
  ok: true;
  /** The exclusion now on the root, relative to it. */
  excluded: string;
  pruned: PruneReport;
}

/** A watch root absorbed by a newly added parent: the row is gone, its
 *  folders and exclusions moved to the parent. */
export interface AbsorbedWatchRoot {
  id: string;
  path: string;
  status: string;
}

/** What a parent add consolidated, for the notice that says so. */
export interface RootConsolidation {
  parent: string;
  absorbed: AbsorbedWatchRoot[];
}

// ── Issue trackers (docs/spec/daemon/tracker-jira-linkage.md R8, R9) ─────────

/** A workspace's tracker connection as `GET /api/workspaces/{id}/trackers` returns
 *  it. Never the token, never the keyring name. */
/** What a board serves in its workspace (D40): the `sensei.tracker_level` enum. */
export type TrackerLevel = 'epic' | 'sprint' | 'task';

/** A `sensei.tracker_kind` label: the trackers sensei has an adapter for. */
export type TrackerKind = 'jira' | 'gitlab' | 'github';

export interface TrackerConnection {
  id: string;
  kind: TrackerKind;
  level: TrackerLevel;
  /** Normalised by the daemon, e.g. `https://acme.atlassian.net`. */
  base_url: string;
  /** The account the token belongs to (Jira: the Atlassian email; GitLab: the token's username; GitHub: its login). */
  account: string;
  /** Jira project key, or the board name for a cross-project board; GitLab: the full path at connect; GitHub: `<owner>/<number>`. */
  external_scope: string;
  board_ref: string;
  board_name: string | null;
  /** GitLab: where sprints come from; null for Jira. */
  sprint_source: 'iteration' | 'milestone' | null;
  /** GitLab: when the sprint source last changed (ISO); null when it never has. */
  sprint_source_changed_at: string | null;
  /** GitLab: the board's current full path; null for Jira. */
  full_path: string | null;
  /** GitHub: the project's address (Replace token re-sends it); null otherwise. */
  url: string | null;
  /** GitHub: the project's Iteration field the sprints come from; null when it has none, and for Jira and GitLab. */
  iteration_field: string | null;
  status: 'pending' | 'connected' | 'stale' | 'error';
  last_success_at: string | null;
  /** A fixed `tracker_error` code, never a raw message. */
  last_error: string | null;
  counts: { tasks: number; sprints: number };
  /** Usage and SDLC write-back (tracker-metrics-writeback W8, tracker-sdlc-metrics S9). */
  writeback: TrackerWriteback;
  /** The board's project figures (tracker-sdlc-metrics S6). */
  sdlc_project: ProjectSdlc;
}

/** Each null figure's reason code, by figure key (tracker-sdlc-metrics S6). */
export type SdlcReasons = Record<string, string>;

/** A ticket's SDLC figures (S6). Every `null` has a `reasons` entry. Percents are
 *  0–100, times are minutes or hours as named, instants are ISO. */
export interface TicketSdlc {
  worked_minutes: number | null;
  prompts: number | null;
  ai_token_cost: number | null;
  cost_per_prompt_cycle: number | null;
  escaped_task_defects: number | null;
  compile_defects: number | null;
  test_defects: number | null;
  review_fixes: number | null;
  review_defects: number | null;
  total_defects: number | null;
  testing_efficiency: number | null;
  review_efficiency: number | null;
  build_runs: number | null;
  runs_unknown: number | null;
  unclassified_failures: number | null;
  build_failure_rate: number | null;
  mean_build_recovery_minutes: number | null;
  build_unrecovered: number | null;
  work_started_at: string | null;
  submitted_at: string | null;
  submitted_via: string | null;
  execution_hours: number | null;
  lead_hours: number | null;
  on_hold_minutes: number | null;
  on_hold_count: number | null;
  on_hold_by_reason: Record<string, number> | null;
  on_hold_ratio: number | null;
  rework_minutes: number | null;
  rework_cycles: number | null;
  post_review_rework_ratio: number | null;
  estimated_points: number | null;
  expected_minutes: number | null;
  time_variance_minutes: number | null;
  effort_cost: number | null;
  rework_cost: number | null;
  /** Worked minutes per phase (ticket-phase-inference P5). */
  analyze_minutes: number | null;
  plan_minutes: number | null;
  execute_minutes: number | null;
  review_minutes: number | null;
  /** Where each phase began, in phase order; empty while the phases are null (P6). */
  phase_boundaries: PhaseBoundary[];
  reasons: SdlcReasons;
}

/** Where a ticket's phase began and why (ticket-phase-inference P6). */
export interface PhaseBoundary {
  phase: 'analyze' | 'plan' | 'execute' | 'review';
  /** RFC 3339. */
  at: string;
  source: 'marker' | 'inferred' | 'clamped';
  /** A stage-table entry name, or `slice`, `spec_edit`, `code_edit`, `pr_created`, `pushed`. */
  evidence: string;
}

/** A sprint's replayed sets (S5), as counts. */
export interface SprintFacts {
  committed: number;
  added: number;
  removed: number;
  completed_committed: number;
  completed_added: number;
  carried_over: number;
  /** Tickets whose status category is unknown at the sprint's end (a data-quality count). */
  unknown_status: number;
}

/** A sprint's SDLC figures (S6); `facts` is `null` when the sprint has no replay. */
export interface SprintSdlc {
  commitment_reliability: number | null;
  total_completion: number | null;
  scope_change: number | null;
  carry_over_rate: number | null;
  unplanned_work_ratio: number | null;
  velocity: number | null;
  points_commitment_reliability: number | null;
  facts: SprintFacts | null;
  reasons: SdlcReasons;
}

/** A board's project figures (S6). */
export interface ProjectSdlc {
  predictability: number | null;
  tokens_per_ticket: number | null;
  prompts_per_ticket: number | null;
  tickets_with_sessions: number;
  sessions_without_tokens: number;
  reasons: SdlcReasons;
}

/** A workspace's SDLC metric settings (S1): project-level, never per person. */
export interface MetricSettings {
  hourly_rate: number | null;
  minutes_per_point: number | null;
  idle_threshold_minutes: number;
}

/** A board's write-back state, first that applies (W8). */
export type TrackerWritebackState =
  | 'disabled'
  | 'pass_failed'
  | 'owner_not_a_person'
  | 'owner_lookup_failed'
  | 'owner_unknown'
  | 'nothing_assigned'
  | 'active';

export interface TrackerWriteback {
  enabled: boolean;
  state: TrackerWritebackState;
  surface: 'comment' | 'fields';
  /** Mapped custom fields; `fields` surface when > 0. */
  mapped: number;
  /** Live tickets assigned to the token owner. */
  assigned: number;
  /** The assigned tickets whose last write failed (a `not_private` skip is no failure). */
  failing: number;
  /** Assigned tickets skipped because their repository or project is public or internal
   *  (tracker-forge-comment-writeback F7). */
  not_private: number;
  /** What this tracker's adapter can write: the comment, mapped fields (F1). */
  supports: { comment: boolean; fields: boolean };
  /** A fixed `tracker_error` code for `pass_failed` / `owner_lookup_failed`, else null. */
  error: string | null;
}

/** A metric a tracker field can be mapped to: the `sensei.tracker_metric` enum
 *  (usage W3, then SDLC S9, in the daemon's write order). */
export type TrackerMetric =
  | 'sessions'
  | 'active_hours'
  | 'claude_hours'
  | 'user_hours'
  | 'wall_hours'
  | 'cycle_hours'
  | 'tokens_fresh'
  | 'cache_read'
  | 'cache_write'
  | 'tokens_out'
  | 'tokens_reasoning'
  | 'metered_cost'
  | 'api_cost'
  | 'compile_defects'
  | 'test_defects'
  | 'review_fixes'
  | 'escaped_task_defects'
  | 'review_defects'
  | 'total_defects'
  | 'build_runs'
  | 'rework_cycles'
  | 'prompts'
  | 'testing_efficiency'
  | 'review_efficiency'
  | 'build_failure_rate'
  | 'on_hold_ratio'
  | 'post_review_rework_ratio'
  | 'mean_build_recovery_minutes'
  | 'on_hold_minutes'
  | 'rework_minutes'
  | 'worked_minutes'
  | 'execution_hours'
  | 'lead_hours'
  | 'cost_per_prompt_cycle'
  | 'analyze_minutes'
  | 'plan_minutes'
  | 'execute_minutes'
  | 'review_minutes';

/** One mapped field (W7): `metric` is written into the tracker field `field_ref`. */
export interface TrackerFieldMapping {
  metric: TrackerMetric;
  field_ref: string;
}

/** A ticket's last write-back outcome: the `sensei.tracker_writeback_status` enum. */
export type TrackerWritebackStatus =
  | 'ok'
  | 'forbidden'
  | 'field_invalid'
  | 'comment_removed'
  | 'not_found'
  | 'rate_limited'
  | 'error'
  | 'not_private';

/** What `POST …/trackers/sync` counted. */
export interface TrackerSyncCounts {
  sprints: number;
  tasks: number;
  removed: number;
  links: number;
  skipped_members: number;
}

/** R7 usage of a set of sessions. A sum over no known values is `null` (never
 *  0); every sum carries the count it summed (`_n`). */
export interface TrackerUsage {
  sessions: number;
  /** Sessions with a link of each source; `fetch` = the assistant fetched the ticket (get_ticket). */
  by_source: { branch: number; prompt: number; fetch: number };
  /** Sessions in the set linked to two or more of the tracker's tickets. */
  shared: number;
  active_secs: number | null;
  active_n: number;
  tokens_fresh: number | null;
  tokens_fresh_n: number;
  cache_read: number | null;
  cache_read_n: number;
  cache_write: number | null;
  cache_write_n: number;
  tokens_out: number | null;
  tokens_out_n: number;
  tokens_reasoning: number | null;
  tokens_reasoning_n: number;
  metered_cost: number | null;
  metered_cost_n: number;
  /** Active time's split (spec R12): Claude working, and you. */
  claude_secs: number | null;
  claude_n: number;
  user_secs: number | null;
  user_n: number;
  /** Each ended session's clock time, idle inside it included. */
  wall_secs: number | null;
  wall_n: number;
  /** The first session's start and the last ended one's end (ISO): the cycle time's span. */
  first_at: string | null;
  last_at: string | null;
  /** API cost at list prices (session-api-cost C5), over `api_cost_n` sessions;
   *  `api_cost_partial` of them had work that could not be priced (a lower bound). */
  api_cost: number | null;
  api_cost_n: number;
  api_cost_partial: number;
}

/** One sprint as `GET …/sprints` returns it. Without a window the count and the
 *  three parts are `null` and `reason` says why. */
export interface SprintUsageRow {
  id: string;
  name: string;
  state: 'future' | 'active' | 'closed';
  start_at: string | null;
  end_at: string | null;
  complete_at: string | null;
  /** Tickets the sprint lists. */
  tasks: number;
  candidates_in_window: number | null;
  linked_sprint: TrackerUsage | null;
  linked_other: TrackerUsage | null;
  unlinked: TrackerUsage | null;
  reason: 'not_started' | 'no_dates' | null;
  /** The sprint's replayed figures (S5, S6). */
  sdlc: SprintSdlc;
}

export interface NamedRef {
  id: string;
  name: string;
}

/** One ticket as `GET …/tracker-tasks` returns it. */
export interface TrackerTaskRow {
  key: string;
  summary: string | null;
  issue_type: string | null;
  status: string | null;
  current_sprint: NamedRef | null;
  sprints: NamedRef[];
  removed: boolean;
  /** Whether the token owner is the assignee; `null` while the owner is unknown. */
  assigned_to_me: boolean | null;
  /** The last write-back outcome; `null` when never attempted. */
  writeback_status: TrackerWritebackStatus | null;
  /** When a write-back last landed. */
  writeback_at: string | null;
  usage: TrackerUsage;
  sdlc: TicketSdlc;
}

/** `GET …/tracker-tasks/{key}`. */
export interface TrackerTaskDetail {
  task: {
    key: string;
    summary: string | null;
    issue_type: string | null;
    status: string | null;
    removed: boolean;
    /** Whether the token owner is the assignee; `null` while the owner is unknown. */
    assigned_to_me: boolean | null;
    writeback_status: TrackerWritebackStatus | null;
    writeback_at: string | null;
  };
  usage: TrackerUsage;
  sdlc: TicketSdlc;
  by_repo: Array<{ repository_id: string; name: string; usage: TrackerUsage }>;
  sessions: Array<{
    id: string;
    started_at: string | null;
    links: Array<{ source: 'branch' | 'prompt' | 'fetch' | 'commit'; matched_key: string; mentions: number }>;
  }>;
}

/** `GET …/backlog`: the tickets in no sprint, and their all-time usage. */
export interface BacklogUsage {
  tickets: number;
  usage: TrackerUsage;
}

/** A sprint's `unlinked` session (`GET …/sessions/unlinked`). */
export interface UnlinkedSession {
  id: string;
  started_at: string;
  task: string;
}

// ── Transcript consent (#218) ───────────────────────────────────────────────

/** One source sensei can read conversation history from, and whether the user
 *  said yes. Separate from configuring the assistant's hooks. */
export interface TranscriptSourceConsent {
  /** The capture source: `claude_code`, `zed`, … */
  source: string;
  /** What a person calls it. */
  label: string;
  consented: boolean;
}

/** One repository as the person's dōjō rules on it (`GET /api/dojo/repositories`,
 *  from `dojo.all_my_repositories`). Only the fields the sync switch reads. */
export interface DojoRepositoryRow {
  repo_key: string;
  /** Whoever holds authority chose to share it. */
  elected: boolean;
  /** `may_share AND elected`: it syncs. */
  sync_enabled: boolean;
  /** This person may turn its sync on or off (their own repository, or an
   *  organisation's as its admin). The switch shows only where this is true. */
  configurable_by_me: boolean;
}
