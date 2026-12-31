// Settings · Workspaces — what the screen lists, and saving a repository's role (#271).
//
// A workspace's REPOSITORIES are its git checkouts and subtrees. `GET /api/workspaces`
// returns the workspace's whole folder tree, and the screen used to list every
// entry: a monorepo's workspace modules and plain folders read as "19 repos".
//
// A role chosen here is saved at once, through the daemon. It used to change
// only local wizard state, which the Settings screen never commits, so it was
// gone on reload. A failed save is rolled back and reported, not left on screen.
//
// A failed load is an error state. `api.listWorkspaces` turned any failure into
// `[]`, which read as "no workspaces" — a fabricated empty.
import { failureNotice } from '@sensei/ui';
import { failureReason, type ApiResult } from '$lib/api.js';
import type {
  AcceptProposalResponse,
  CanonicalRepository,
  DaemonWatchRoot,
  DaemonWorkspace,
  DaemonWorkspaceFolder,
  GroupTogetherResult,
  GroupTogetherResponse,
  TeamSuggestion,
  WorkspaceProposal,
} from '$lib/setup/contracts.js';
import { ROLES } from '$lib/setup/types.js';
import type { GlyphMode } from '$lib/glyphs';

/** Folder kinds that are a repository of their own. */
const REPOSITORY_KINDS = new Set(['git', 'subtree']);

/** Pure: a workspace's repositories — its git checkouts and subtrees. */
export function repositoriesOf(p: DaemonWorkspace): DaemonWorkspaceFolder[] {
  return p.folders.filter((f) => REPOSITORY_KINDS.has(f.kind));
}

const inside = (dir: string, path: string) => path.startsWith(`${dir}/`);

/** Pure: the roles the scan inferred for the packages inside a repository,
 *  distinct and in picker order. A package belongs to the nearest repository
 *  that holds it, so a subtree's packages are not also its parent's. */
export function derivedRoles(p: DaemonWorkspace, repoId: string): string[] {
  const repos = repositoriesOf(p);
  const repo = repos.find((r) => r.id === repoId);
  if (!repo) return [];
  const nearest = (f: DaemonWorkspaceFolder) =>
    repos
      .filter((r) => inside(r.abs_path, f.abs_path))
      .reduce<DaemonWorkspaceFolder | null>(
        (best, r) => (best && best.abs_path.length >= r.abs_path.length ? best : r),
        null,
      );
  const found = new Set(
    p.folders
      .filter((f) => f.kind === 'module' && f.role && nearest(f)?.id === repo.id)
      .map((f) => f.role as string),
  );
  return ROLES.map((r) => r.id).filter((id) => found.has(id));
}

/** Pure: workspaces with at least one repository on this machine, and those
 *  without (their checkouts were removed, or never scanned here). */
export function partitionWorkspaces(workspaces: DaemonWorkspace[]): {
  placed: DaemonWorkspace[];
  unplaced: DaemonWorkspace[];
} {
  const placed: DaemonWorkspace[] = [];
  const unplaced: DaemonWorkspace[] = [];
  for (const p of workspaces) (repositoriesOf(p).length > 0 ? placed : unplaced).push(p);
  return { placed, unplaced };
}

/** Pure: does the workspace match the search — its name, or a repository's name
 *  or path — ignoring case? A blank query matches everything. */
export function matchesSearch(p: DaemonWorkspace, query: string): boolean {
  const q = query.trim().toLowerCase();
  if (q === '') return true;
  if (p.name.toLowerCase().includes(q)) return true;
  return repositoriesOf(p).some(
    (r) => r.name.toLowerCase().includes(q) || r.path.toLowerCase().includes(q),
  );
}

/** The calls the screen needs, injected so the state is testable. */
export interface WorkspacesApi {
  tryListWorkspaces: () => Promise<ApiResult<DaemonWorkspace[]>>;
  tryUpdateFolder: (id: string, patch: { role?: string | null }) => Promise<ApiResult<void>>;
  tryUpdateWorkspace: (id: string, patch: object) => Promise<ApiResult<void>>;
  /** Membership (#19 phase 2.1): link/unlink one canonical repository. */
  tryLinkRepository: (workspaceId: string, repositoryId: string) => Promise<ApiResult<unknown>>;
  tryUnlinkRepository: (workspaceId: string, repositoryId: string) => Promise<ApiResult<unknown>>;
  tryListCandidateRepositories: (workspaceId: string) => Promise<ApiResult<CanonicalRepository[]>>;
  tryMergeWorkspaces: (targetId: string, sourceIds: string[]) => Promise<ApiResult<unknown>>;
  /** Watch roots + group-together (#19 2.2). */
  tryGetScanRoots: () => Promise<ApiResult<DaemonWatchRoot[]>>;
  tryGroupWorkspaceTogether: (
    workspaceId: string,
    watchRootId: string,
    cloneMissing: boolean,
  ) => Promise<ApiResult<GroupTogetherResponse>>;
  /** Dōjō workspace suggestions (#19 2.3). */
  tryListWorkspaceProposals: (status?: string) => Promise<ApiResult<WorkspaceProposal[]>>;
  tryAcceptWorkspaceProposal: (
    proposalId: string,
    name?: string,
  ) => Promise<ApiResult<AcceptProposalResponse>>;
  tryDismissWorkspaceProposal: (proposalId: string) => Promise<ApiResult<unknown>>;
}

export class WorkspacesSectionState {
  workspaces = $state<DaemonWorkspace[]>([]);
  loading = $state(true);
  error = $state<string | null>(null);
  /** The last failed role save, shown until the next attempt. */
  roleError = $state<string | null>(null);
  /** The last failed rename, shown until the next attempt. */
  renameError = $state<string | null>(null);
  /** The last failed membership change (remove/add/merge, #19 2.1). */
  membershipError = $state<string | null>(null);
  /** Add-picker candidates per workspace, loaded lazily on first use. */
  candidates = $state<Record<string, CanonicalRepository[]>>({});
  /** Membership control arm/open state (#19 2.1): removal and merge are
   *  two-click (arm, then confirm) so a stray click never detaches or
   *  absorbs a workspace. Lives here because the component's `state`
   *  prop name collides with the `$state` rune. */
  confirmRemoveId = $state<string | null>(null);
  addOpenForId = $state<string | null>(null);
  mergeForId = $state<string | null>(null);
  mergeArmedId = $state<string | null>(null);
  mergeTarget = $state<Record<string, string>>({});
  /** Watch roots for the group-together picker — `null` until loaded,
   *  which is NOT an empty root list (a failed load stays retryable). */
  watchRoots = $state<DaemonWatchRoot[] | null>(null);
  /** Per-workspace chosen group-together root; unset = the first root. */
  groupRootId = $state<Record<string, string>>({});
  /** Whether group-together clones members that are not on disk. */
  groupCloneMissing = $state(false);
  /** Two-click arm for group-together, like removal (#19 2.2). */
  groupArmedId = $state<string | null>(null);
  /** Open dōjō workspace suggestions (#19 2.3) — `null` until loaded,
   *  which is NOT an empty list. */
  proposals = $state<WorkspaceProposal[] | null>(null);
  /** Per-proposal workspace name being edited before accepting. */
  proposalNames = $state<Record<string, string>>({});
  /** The GitHub team suggestion from the last accepted proposal, shown
   *  until dismissed (#19 2.3). */
  teamSuggestion = $state<TeamSuggestion | null>(null);
  /** What the last failed save names, and why — for its Notice. */
  #saveTitle = $state<string | null>(null);
  #saveWhy = $state<string | null>(null);

  /** Called after a mutation the daemon accepted, so the app-wide workspace
   *  store re-reads (#115). Injected: the page wires appState's notify, which
   *  also broadcasts to the other windows. */
  readonly #onChanged: (() => void) | undefined;

  constructor(onChanged?: () => void) {
    this.#onChanged = onChanged;
  }

  #changed(): void {
    this.#onChanged?.();
  }

  /** Notice props for a rename or role save the daemon refused (packages/ui/notice.js). */
  get saveNotice() {
    return this.#saveTitle ? failureNotice(this.#saveTitle, this.#saveWhy) : null;
  }
  query = $state('');

  readonly placed = $derived(
    partitionWorkspaces(this.workspaces).placed.filter((p) => matchesSearch(p, this.query)),
  );
  readonly unplaced = $derived(
    partitionWorkspaces(this.workspaces).unplaced.filter((p) => matchesSearch(p, this.query)),
  );

  async load(api: WorkspacesApi): Promise<void> {
    this.loading = true;
    const res = await api.tryListWorkspaces();
    if (res.ok) {
      this.workspaces = res.data.map((p) => ({ ...p, folders: p.folders ?? [] }));
      this.error = null;
    } else {
      this.error = `Could not load workspaces: ${failureReason(res.error)}`;
    }
    this.loading = false;
  }

  /** Rename a workspace, saved at once; the old name comes back if the daemon
   *  refuses it. A blank or unchanged name is not sent. */
  async rename(api: WorkspacesApi, workspaceId: string, name: string): Promise<void> {
    const target = this.workspaces.find((p) => p.id === workspaceId);
    const next = name.trim();
    if (!target || next === '' || next === target.name) return;
    const previous = target.name;
    target.name = next;
    this.renameError = null;
    this.#saveTitle = null;
    this.#saveWhy = null;
    const res = await api.tryUpdateWorkspace(workspaceId, { name: next });
    if (!res.ok) {
      target.name = previous;
      this.renameError = `Could not rename ${previous}: ${failureReason(res.error)}`;
      this.#saveTitle = `Couldn't rename ${previous}`;
      this.#saveWhy = failureReason(res.error);
    } else {
      this.#changed();
    }
  }

  /** Save a repository's role. The screen shows the new role at once and puts
   *  the old one back if the daemon refuses it. `''` clears the role. */
  async setRole(api: WorkspacesApi, folderId: string, role: string): Promise<void> {
    const target = this.workspaces.flatMap((p) => p.folders).find((f) => f.id === folderId);
    if (!target) return;
    const previous = target.role;
    target.role = role === '' ? null : role;
    this.roleError = null;
    this.#saveTitle = null;
    this.#saveWhy = null;
    const res = await api.tryUpdateFolder(folderId, { role: target.role });
    if (!res.ok) {
      target.role = previous;
      this.roleError = `Could not save the role for ${target.name}: ${failureReason(res.error)}`;
      this.#saveTitle = `Couldn't save the role for ${target.name}`;
      this.#saveWhy = failureReason(res.error);
    } else {
      this.#changed();
    }
  }

  /** The add-picker candidates for a workspace — `undefined` until
   *  loaded, which is NOT the same as an empty candidate list. */
  candidatesFor(workspaceId: string): CanonicalRepository[] | undefined {
    return this.candidates[workspaceId];
  }

  /** Load a workspace's add-candidates once; a failure is a Notice, not
   *  a cached empty (the next focus retries). */
  async loadCandidates(api: WorkspacesApi, workspaceId: string): Promise<void> {
    if (workspaceId in this.candidates) return;
    const res = await api.tryListCandidateRepositories(workspaceId);
    if (res.ok) {
      this.candidates[workspaceId] = res.data;
    } else {
      this.#membershipFail(`Couldn't list repositories to add`, failureReason(res.error));
    }
  }

  /** Remove a folder's canonical repository from its workspace (#19 2.1):
   *  optimistic — every folder row of that repository leaves the card at
   *  once, and comes back if the daemon refuses. */
  async removeRepository(
    api: WorkspacesApi,
    workspaceId: string,
    folderId: string,
  ): Promise<void> {
    const ws = this.workspaces.find((w) => w.id === workspaceId);
    const folder = ws?.folders.find((f) => f.id === folderId);
    if (!ws || !folder) return;
    const repositoryId = folder.repository_id;
    if (!repositoryId) {
      this.#membershipFail(
        `Couldn't remove ${folder.name}`,
        'it has no canonical repository id yet — rescan the folder first',
      );
      return;
    }
    const previous = ws.folders;
    ws.folders = ws.folders.filter((f) => f.repository_id !== repositoryId);
    this.membershipError = null;
    this.#saveTitle = null;
    this.#saveWhy = null;
    const res = await api.tryUnlinkRepository(workspaceId, repositoryId);
    if (!res.ok) {
      ws.folders = previous;
      this.#membershipFail(
        `Couldn't remove ${folder.name} from ${ws.name}`,
        failureReason(res.error),
      );
    } else {
      delete this.candidates[workspaceId];
      this.#changed();
    }
  }

  /** Add a canonical repository to a workspace (#19 2.1): links, drops
   *  the stale candidate cache, and reloads so the card shows the
   *  repository's real folder rows. */
  async addRepository(
    api: WorkspacesApi,
    workspaceId: string,
    repositoryId: string,
  ): Promise<void> {
    if (!repositoryId) return;
    this.membershipError = null;
    this.#saveTitle = null;
    this.#saveWhy = null;
    const res = await api.tryLinkRepository(workspaceId, repositoryId);
    if (!res.ok) {
      this.#membershipFail(`Couldn't add that repository`, failureReason(res.error));
      return;
    }
    delete this.candidates[workspaceId];
    await this.load(api);
    this.#changed();
  }

  /** Merge one workspace into another (#19 2.1): the source workspace
   *  is absorbed by the target. Reloads on success; a refusal is a
   *  Notice and nothing reloads. */
  async mergeInto(
    api: WorkspacesApi,
    sourceId: string,
    targetId: string,
  ): Promise<void> {
    if (sourceId === targetId) return;
    this.membershipError = null;
    this.#saveTitle = null;
    this.#saveWhy = null;
    const res = await api.tryMergeWorkspaces(targetId, [sourceId]);
    if (!res.ok) {
      const src = this.workspaces.find((w) => w.id === sourceId)?.name ?? 'workspace';
      const tgt = this.workspaces.find((w) => w.id === targetId)?.name ?? 'target';
      this.#membershipFail(
        `Couldn't merge ${src} into ${tgt}`,
        failureReason(res.error),
      );
      return;
    }
    await this.load(api);
    this.#changed();
  }

  /** Load the watch roots once for the group-together picker; a failure
   *  is a Notice and leaves `watchRoots` null so the next focus retries. */
  async loadWatchRoots(api: WorkspacesApi): Promise<void> {
    if (this.watchRoots !== null) return;
    const res = await api.tryGetScanRoots();
    if (res.ok) {
      this.watchRoots = res.data;
    } else {
      this.#membershipFail(`Couldn't list watch roots`, failureReason(res.error));
    }
  }

  /** The root a group-together run for this workspace would use: the
   *  chosen one, else the first loaded root, else ''. */
  groupRootFor(workspaceId: string): string {
    const chosen = this.groupRootId[workspaceId];
    if (chosen !== undefined && chosen !== '') return chosen;
    if (this.watchRoots !== null && this.watchRoots.length > 0) return this.watchRoots[0].id;
    return '';
  }

  /** Gather a workspace's repositories under the chosen watch root
   *  (#19 2.2): directories move (or clone, when asked); the card list
   *  reloads so new paths show. Partial outcomes — missing members,
   *  per-repo errors — are reported in the summary, never hidden. */
  async groupTogether(api: WorkspacesApi, workspace: DaemonWorkspace): Promise<void> {
    const rootId = this.groupRootFor(workspace.id);
    this.membershipError = null;
    this.#saveTitle = null;
    this.#saveWhy = null;
    if (rootId === '') {
      this.#membershipFail(
        `Couldn't group ${workspace.name} together`,
        'no watch root is loaded yet — try again in a moment',
      );
      return;
    }
    const res = await api.tryGroupWorkspaceTogether(workspace.id, rootId, this.groupCloneMissing);
    if (!res.ok) {
      this.#membershipFail(
        `Couldn't group ${workspace.name} together`,
        failureReason(res.error),
      );
      return;
    }
    const summary = summarizeGroupResults(res.data.results);
    if (summary.errors.length > 0) {
      this.#membershipFail(
        `Grouping ${workspace.name} hit errors`,
        `${summary.errors[0]} (${summaryLine(summary)})`,
      );
    } else if (summary.missing.length > 0) {
      this.#membershipFail(
        `Grouped ${workspace.name} — some members are not on disk`,
        `${summaryLine(summary)}. Not on disk: ${summary.missing.join(', ')} — enable “clone missing” to fetch them.`,
      );
    }
    this.groupArmedId = null;
    await this.load(api);
    this.#changed();
  }

  /** Load open proposals once; a failure is a Notice and leaves
   *  `proposals` null so the next focus retries (#19 2.3). */
  async loadProposals(api: WorkspacesApi): Promise<void> {
    if (this.proposals !== null) return;
    const res = await api.tryListWorkspaceProposals();
    if (res.ok) {
      this.proposals = res.data;
    } else {
      this.#membershipFail(`Couldn't list workspace suggestions`, failureReason(res.error));
    }
  }

  /** Accept a proposal (#19 2.3): the daemon creates/reuses the
   *  workspace and links the local repos; the team suggestion (when
   *  the service made one) is held for the banner. Proposal and
   *  workspace lists both reload so cards reflect the new state. */
  async acceptProposal(api: WorkspacesApi, proposal: WorkspaceProposal): Promise<void> {
    this.membershipError = null;
    this.#saveTitle = null;
    this.#saveWhy = null;
    const name = this.proposalNames[proposal.id]?.trim() || proposal.owner;
    const res = await api.tryAcceptWorkspaceProposal(proposal.id, name);
    if (!res.ok) {
      this.#membershipFail(
        `Couldn't accept the ${proposal.owner} suggestion`,
        failureReason(res.error),
      );
      return;
    }
    this.teamSuggestion = res.data.team_suggestion;
    if (this.proposals !== null) {
      this.proposals = this.proposals.filter((p) => p.id !== proposal.id);
    }
    await this.load(api);
    this.#changed();
  }

  /** Dismiss a proposal (#19 2.3): terminal — the same group will not
   *  be offered again. The card leaves the list at once. */
  async dismissProposal(api: WorkspacesApi, proposal: WorkspaceProposal): Promise<void> {
    this.membershipError = null;
    this.#saveTitle = null;
    this.#saveWhy = null;
    const res = await api.tryDismissWorkspaceProposal(proposal.id);
    if (!res.ok) {
      this.#membershipFail(
        `Couldn't dismiss the ${proposal.owner} suggestion`,
        failureReason(res.error),
      );
      return;
    }
    if (this.proposals !== null) {
      this.proposals = this.proposals.filter((p) => p.id !== proposal.id);
    }
  }

  #membershipFail(title: string, why: string): void {
    this.membershipError = `${title}: ${why}`;
    this.#saveTitle = title;
    this.#saveWhy = why;
  }
}

/** A result's human label: its repo_key, else its name (remote-less
 *  repositories have no key), else a plain unnamed marker. */
function resultLabel(r: GroupTogetherResult): string {
  return r.repo_key ?? r.name ?? '(unnamed repository)';
}

/** Pure: counts and member lists of a group-together run's outcomes. */
export function summarizeGroupResults(results: GroupTogetherResult[]): {
  moved: number;
  cloned: number;
  alreadyGrouped: number;
  missing: string[];
  errors: string[];
} {
  const missing: string[] = [];
  const errors: string[] = [];
  let moved = 0;
  let cloned = 0;
  let alreadyGrouped = 0;
  for (const r of results) {
    if (r.action === 'moved') moved += 1;
    else if (r.action === 'cloned') cloned += 1;
    else if (r.action === 'already_grouped') alreadyGrouped += 1;
    else if (r.action === 'missing_local') missing.push(resultLabel(r));
    else errors.push(r.error ? `${resultLabel(r)}: ${r.error}` : resultLabel(r));
  }
  return { moved, cloned, alreadyGrouped, missing, errors };
}

function summaryLine(s: ReturnType<typeof summarizeGroupResults>): string {
  return `${s.moved} moved, ${s.cloned} cloned, ${s.alreadyGrouped} already grouped`;
}

/** The role picker's items for a glyph mode (#133). */
export function roleOptions(mode: GlyphMode): { label: string; value: string; icon?: string }[] {
  return [
    { label: 'Unassigned', value: '' },
    ...ROLES.map((r) =>
      mode === 'icon'
        ? { label: r.label, value: r.id, icon: r.icon }
        : { label: `${r.kanji} ${r.label}`, value: r.id },
    ),
  ];
}
