/**
 * Wizard data loaders — fetch all wizard data from daemon in parallel.
 *
 * Config table uses jsonb — values are native JSON objects, not strings.
 */

import { failureNotice } from '@sensei/ui';
import { senseiApi, failureReason, dataOrThrow } from '$lib/api.js';
import { DEFAULT_PREFERENCES } from './preferences.js';
import { glyphMode } from '$lib/glyphs';
import type { AssistantFamily, LibEntry } from '$lib/types.js';
import type { DaemonAssistantFamily, DaemonLibEntry, PreferencesData, WizardLoadData } from './contracts.js';

const STAGES = [
  'welcome', 'preferences', 'assistants', 'roots', 'scan',
  'workspaces', 'libraries', 'instruments', 'inference', 'assignments', 'done',
];


/** Parse setup.* config keys into a completion map. */
export function extractCompletion(config: Record<string, unknown>): Record<string, 'pending' | 'done'> {
  const result: Record<string, 'pending' | 'done'> = {};
  for (const s of STAGES) {
    result[s] = config[`setup.${s}`] === 'done' ? 'done' : 'pending';
  }
  return result;
}

/** Read the daemon's `setup_complete` flag — `'1'` means the wizard
 *  finished end-to-end. Any other value (missing key, empty string, an
 *  explicit `'0'`) reads as not-complete, which is the right behaviour
 *  after a DB drop or a fresh install. */
export function extractSetupComplete(config: Record<string, unknown>): boolean {
  return config['setup_complete'] === '1';
}

/** Parse the setup.preferences config key into PreferencesData. */
export function extractPreferences(config: Record<string, unknown>): PreferencesData {
  const stored = config['setup.preferences'];
  const merged: PreferencesData =
    stored && typeof stored === 'object'
      ? { ...DEFAULT_PREFERENCES, ...(stored as Partial<PreferencesData>) }
      : { ...DEFAULT_PREFERENCES };
  // Its own key (#133), read the same way Settings → General reads it.
  merged.glyphs = glyphMode(config as Record<string, string>);
  return merged;
}

/** Map daemon AssistantFamily[] to app DaemonAssistantFamily[]. */
function mapFamilies(families: AssistantFamily[]): DaemonAssistantFamily[] {
  return families.map(f => ({
    id: f.family,
    name: f.name,
    selected: f.installed,
    variants: f.members.map(m => ({ id: m.id, name: m.name, installed: m.installed, configured: m.configured })),
    // `parts` is the per-capability chip list from the daemon. Pass it
    // through as-is — order is already canonical at the daemon layer.
    // Older daemon builds without the field default to an empty list so
    // mismatched-version installs degrade gracefully (chips just don't
    // render) rather than throwing.
    parts: (f.parts ?? []).map(p => ({ id: p.id, label: p.label })),
  }));
}

/**
 * Map raw daemon library entries to DaemonLibEntry, restoring the per-library
 * `enabled` flag from the persisted `setup.libraries` config key. Library
 * identity is the name (daemon doesn't issue ids). New libs default to enabled.
 */
export function mapLibraries(libs: LibEntry[], config: Record<string, unknown>): DaemonLibEntry[] {
  const stored = config['setup.libraries'];
  const wrapped: Set<string> = new Set();
  const disabled: Set<string> = new Set();
  // Daemon's `set_config_handler` stores non-string values via serde's
  // `to_string`, so jsonb-typed values come back as JSON strings. Parse
  // both forms for safety.
  let parsed: { wrapped?: string[]; disabled?: string[] } | null = null;
  if (typeof stored === 'string') {
    try { parsed = JSON.parse(stored); } catch { /* malformed, treat as empty */ }
  } else if (stored && typeof stored === 'object') {
    parsed = stored as { wrapped?: string[]; disabled?: string[] };
  }
  if (parsed) {
    (parsed.wrapped ?? []).forEach(n => wrapped.add(n));
    (parsed.disabled ?? []).forEach(n => disabled.add(n));
  }
  return libs.map(l => ({
    id: l.id || l.name,
    name: l.name,
    ecosystem: l.ecosystem ?? '',
    version: l.version ?? null,
    description: l.description ?? null,
    pageCount: l.pageCount ?? 0,
    skillCount: l.skillCount ?? 0,
    agentCount: l.agentCount ?? 0,
    repos: l.repos ?? [],
    repoCount: l.repoCount ?? (l.repos?.length ?? 0),
    // Enabled when on the wrapped list, OR a new lib that hasn't been
    // touched (not on disabled list). Default-on so a fresh scan offers
    // everything by default.
    enabled: wrapped.has(l.name) || !disabled.has(l.name),
  }));
}

/** Fetch all wizard data from daemon in parallel.
 *
 *  `gatedModules` are release-toggle modules the daemon reports OFF (#549):
 *  their routes 404 at the guard, so the wizard — a core flow that is never
 *  itself gated — must not call them. The gated stages seed empty instead
 *  of rejecting the whole load. */
export async function loadWizardData(
  port: number,
  gatedModules: ReadonlySet<string> = new Set(),
): Promise<WizardLoadData> {
  const api = senseiApi(port);
  const [configRead, familiesRead, rootsRead, workspacesRead, libsRead, instrumentsRead, routers, assistantAuth] = await Promise.all([
    // Error-propagating: the config says whether setup is complete, and a
    // fallback `{}` reads as "incomplete" — sending a set-up user back to setup.
    api.tryGetConfig(),
    api.tryDetectAssistantFamilies(),
    api.tryGetScanRoots(),
    api.tryListWorkspaces(),
    gatedModules.has('libraries-docs')
      ? Promise.resolve({ ok: true as const, data: { total: 0, libs: [] } })
      : api.tryGetLibs(),
    gatedModules.has('instruments-marketplace')
      ? Promise.resolve({ ok: true as const, data: { total: 0, mcps: [], stack: [] } })
      : api.tryListInstruments(),
    api.tryListGatewayRouters(),
    api.tryListAssistantAuth(),
  ]);

  if (!configRead.ok) {
    throw new Error(`wizard: reading the daemon config failed (${configRead.error.status}): ${configRead.error.message}`);
  }
  const config = configRead.data;
  // Each of these seeds a wizard stage: an empty fallback read as "none" and
  // was then committed as the user's answer (#288). A failed read rejects.
  const families = dataOrThrow(familiesRead, 'assistants');
  const roots = dataOrThrow(rootsRead, 'roots');
  const workspaces = dataOrThrow(workspacesRead, 'workspaces');
  const libs = dataOrThrow(libsRead, 'libraries');
  const instruments = dataOrThrow(instrumentsRead, 'instruments');

  return {
    completion: extractCompletion(config),
    setupComplete: extractSetupComplete(config),
    preferences: extractPreferences(config),
    assistantFamilies: mapFamilies(families),
    roots: roots as any[],
    workspaces: workspaces as any[],
    libraries: { total: libs.total, libs: mapLibraries(libs.libs, config) },
    mcps: instruments.mcps,
    routers: routers.ok ? routers.data.routers : null,
    routersError: routers.ok ? null : failureReason(routers.error),
    // Advisory only: a failed auth read leaves the cards without auth
    // state, never blocks the wizard (#286 applies to seeding reads).
    assistantAuth: assistantAuth.ok ? assistantAuth.data.assistants : null,
    assistantAuthError: assistantAuth.ok ? null : failureReason(assistantAuth.error),
  };
}

/** First run (#455): store this machine's installs — the assistants stage posts the
 *  detection on entry. Null when stored, else why not (the cards' live probe is
 *  unaffected; the failure is the page's to show). */
export async function storeAssistantInstalls(port: number): Promise<string | null> {
  const answer = await senseiApi(port).tryDetectAssistantInstalls();
  return answer.ok ? null : failureReason(answer.error);
}

/** Notice props for a detection that could not be stored (#455), or null. Shared by
 *  the wizard's assistants stage and Settings → Assistants' Detect again. */
export function detectFailedNotice(error: string | null) {
  return failureNotice("Couldn't store what was detected on this machine", error);
}
