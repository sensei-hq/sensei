// Settings · Workspaces — what the screen shows and how a role is saved (#271).
//
// The defects this pins: every FOLDER of a workspace was listed as a repository
// (a monorepo's 18 workspace modules read as "19 repos"); a role set here only
// changed local state, so it was gone on reload; a role the daemon stored but
// the picker did not list (tool, website, …) showed as blank; and a failed load
// read as "no workspaces".
import { readFileSync } from 'node:fs';
import { describe, expect, it } from 'vitest';
import { readCoreFile } from '../../../../../packages/testing/core';
import { ROLES } from '$lib/setup/types.js';
import { isSolarBoldDuotone } from '$lib/glyphs';
import type { DaemonWorkspace, DaemonWorkspaceFolder } from '$lib/setup/contracts.js';
import {
  derivedRoles,
  roleOptions,
  matchesSearch,
  partitionWorkspaces,
  summarizeGroupResults,
  WorkspacesSectionState,
  repositoriesOf,
} from './workspaces-section-state.svelte.js';

const folder = (over: Partial<DaemonWorkspaceFolder>): DaemonWorkspaceFolder => ({
  id: 'f',
  name: 'f',
  path: '/w/f',
  abs_path: '/w/f',
  kind: 'folder',
  role: null,
  ...over,
});

const workspace = (over: Partial<DaemonWorkspace>): DaemonWorkspace => ({
  id: 'p',
  name: 'p',
  description: null,
  client: null,
  goal: null,
  stack: { languages: [], frameworks: [], runtimes: [], services: [] },
  icon: { kind: 'kanji', value: '型' },
  folders: [],
  ...over,
});

const sensei = workspace({
  id: 'sensei',
  name: 'sensei',
  folders: [
    folder({ id: 'root', name: 'sensei', path: '/w/sensei', kind: 'git' }),
    folder({ id: 'mod', name: 'senseid', path: '/w/sensei/crates/senseid', kind: 'module' }),
    folder({ id: 'dir', name: 'src', path: '/w/sensei/crates/senseid/src', kind: 'folder' }),
    folder({ id: 'sub', name: 'vendored', path: '/w/sensei/vendored', kind: 'subtree' }),
  ],
});

describe('repositoriesOf', () => {
  it('lists only git checkouts and subtrees, never modules or plain folders', () => {
    expect(repositoriesOf(sensei).map((f) => f.id)).toEqual(['root', 'sub']);
  });
});

describe('derivedRoles', () => {
  // The scan infers a role for each workspace package from its manifest, but a
  // monorepo's repository row has none, so its card read "Unassigned" while its
  // packages were a website, two tools and six libraries.
  const mono = workspace({
    folders: [
      folder({ id: 'r', kind: 'git', abs_path: '/w/mono' }),
      folder({ id: 'a', kind: 'module', abs_path: '/w/mono/app', role: 'website' }),
      folder({ id: 'b', kind: 'module', abs_path: '/w/mono/crates/b', role: 'tool' }),
      folder({ id: 'c', kind: 'module', abs_path: '/w/mono/crates/c', role: 'tool' }),
      folder({ id: 'd', kind: 'module', abs_path: '/w/mono/crates/d', role: null }),
      folder({ id: 's', kind: 'subtree', abs_path: '/w/mono/vendored' }),
      folder({ id: 'v', kind: 'module', abs_path: '/w/mono/vendored/lib', role: 'library' }),
      folder({ id: 'x', kind: 'module', abs_path: '/w/mono-other/x', role: 'docs' }),
    ],
  });

  it('lists the distinct roles of the packages inside a repository, in role order', () => {
    expect(derivedRoles(mono, 'r')).toEqual(['tool', 'website']);
  });

  it('gives a package to the nearest repository that holds it, never to both', () => {
    expect(derivedRoles(mono, 's')).toEqual(['library']);
  });

  it('does not take a sibling whose path only shares a prefix', () => {
    expect(derivedRoles(mono, 'r')).not.toContain('docs');
  });
});

describe('partitionWorkspaces', () => {
  it('separates workspaces with a repository on this machine from those without', () => {
    const stale = workspace({ id: 'stale', folders: [folder({ kind: 'module' })] });
    const { placed, unplaced } = partitionWorkspaces([sensei, stale]);
    expect(placed.map((p) => p.id)).toEqual(['sensei']);
    expect(unplaced.map((p) => p.id)).toEqual(['stale']);
  });
});

describe('matchesSearch', () => {
  it('matches the workspace name, a repository name or a repository path, any case', () => {
    expect(matchesSearch(sensei, 'SENS')).toBe(true);
    expect(matchesSearch(sensei, 'vendored')).toBe(true);
    expect(matchesSearch(sensei, '/w/sensei/vend')).toBe(true);
  });

  it('does not match on a folder that is not a repository', () => {
    expect(matchesSearch(sensei, 'crates/senseid/src')).toBe(false);
  });

  it('matches everything when the query is blank', () => {
    expect(matchesSearch(sensei, '   ')).toBe(true);
  });
});

describe('ROLES', () => {
  it('offers exactly the roles the daemon can store (sensei.folder_role)', () => {
    // The picker listed 5 of the enum's values, so a stored `tool` or `website`
    // rendered as blank. Reading the DDL keeps the two from drifting again.
    const ddl = readCoreFile('database/ddl/enum/sensei/folder_role.ddl');
    const stored = [...ddl.matchAll(/'([a-z]+)'/g)].map((m) => m[1]).sort();
    expect(ROLES.map((r) => r.id).sort()).toEqual(stored);
  });
});

// #133: each role carries a kanji AND an installed Solar Bold Duotone icon.
describe('ROLES glyphs', () => {
  const solar = new Set(
    Object.keys(JSON.parse(readFileSync('node_modules/@iconify-json/solar/icons.json', 'utf8')).icons),
  );
  it('gives every role a kanji and a Solar Bold Duotone icon', () => {
    for (const r of ROLES) {
      expect(r.kanji, r.id).toMatch(/^\p{Script=Han}$/u);
      expect(isSolarBoldDuotone(r.icon, solar), `${r.id}: ${r.icon}`).toBe(true);
    }
  });
});

describe('roleOptions', () => {
  it('prefixes the kanji in kanji mode and hands the icon to the Select in icon mode', () => {
    const k = roleOptions('kanji');
    expect(k[0]).toEqual({ label: 'Unassigned', value: '' });
    expect(k[1]).toEqual({ label: '後 Backend', value: 'backend' });
    const i = roleOptions('icon');
    expect(i[0]).toEqual({ label: 'Unassigned', value: '' });
    expect(i[1]).toEqual({ label: 'Backend', value: 'backend', icon: 'i-solar-server-bold-duotone' });
    expect(i).toHaveLength(ROLES.length + 1);
  });
});

describe('WorkspacesSectionState', () => {
  const okApi = (workspaces: DaemonWorkspace[]) => ({
    tryListWorkspaces: async () => ({ ok: true as const, data: workspaces }),
    tryUpdateFolder: async () => ({ ok: true as const, data: undefined }),
    tryUpdateWorkspace: async () => ({ ok: true as const, data: undefined }),
    tryLinkRepository: async () => ({ ok: true as const, data: { ok: true } }),
    tryUnlinkRepository: async () => ({ ok: true as const, data: { ok: true } }),
    tryListCandidateRepositories: async () => ({ ok: true as const, data: [] }),
    tryMergeWorkspaces: async () => ({ ok: true as const, data: { ok: true } }),
    tryGetScanRoots: async () => ({ ok: true as const, data: [] }),
    tryGroupWorkspaceTogether: async () => ({ ok: true as const, data: { ok: true, workspace_id: '', watch_root: '', results: [] } }),
    tryListWorkspaceProposals: async () => ({ ok: true as const, data: [] }),
    tryAcceptWorkspaceProposal: async () => ({ ok: true as const, data: { ok: true, proposal_id: '', workspace_id: '', workspace_created: true, workspace_name: '', linked: [], not_local: [], link_errors: [], team_suggestion: null } }),
    tryDismissWorkspaceProposal: async () => ({ ok: true as const, data: { ok: true } }),
  });

  it('reports a failed load as an error, not as no workspaces', async () => {
    const s = new WorkspacesSectionState();
    await s.load({
      tryListWorkspaces: async () => ({ ok: false as const, error: { status: 500, message: 'boom' } }),
      tryUpdateFolder: async () => ({ ok: true as const, data: undefined }),
      tryUpdateWorkspace: async () => ({ ok: true as const, data: undefined }),
      tryLinkRepository: async () => ({ ok: true as const, data: { ok: true } }),
      tryUnlinkRepository: async () => ({ ok: true as const, data: { ok: true } }),
      tryListCandidateRepositories: async () => ({ ok: true as const, data: [] }),
      tryMergeWorkspaces: async () => ({ ok: true as const, data: { ok: true } }),
      tryGetScanRoots: async () => ({ ok: true as const, data: [] }),
      tryGroupWorkspaceTogether: async () => ({ ok: true as const, data: { ok: true, workspace_id: '', watch_root: '', results: [] } }),
      tryListWorkspaceProposals: async () => ({ ok: true as const, data: [] }),
      tryAcceptWorkspaceProposal: async () => ({ ok: true as const, data: { ok: true, proposal_id: '', workspace_id: '', workspace_created: true, workspace_name: '', linked: [], not_local: [], link_errors: [], team_suggestion: null } }),
      tryDismissWorkspaceProposal: async () => ({ ok: true as const, data: { ok: true } }),
    });
    expect(s.error).toContain('boom');
    expect(s.loading).toBe(false);
  });

  it('saves a role to the daemon when it changes', async () => {
    const saved: Array<[string, string | null]> = [];
    const api = {
      ...okApi([sensei]),
      tryUpdateFolder: async (id: string, patch: { role?: string | null }) => {
        saved.push([id, patch.role ?? null]);
        return { ok: true as const, data: undefined };
      },
    };
    const s = new WorkspacesSectionState();
    await s.load(api);
    await s.setRole(api, 'root', 'backend');
    expect(saved).toEqual([['root', 'backend']]);
    expect(repositoriesOf(s.workspaces[0])[0].role).toBe('backend');
    expect(s.roleError).toBeNull();
  });

  it('rolls a role back and says so when the save fails', async () => {
    const api = {
      ...okApi([workspace({ ...sensei, folders: [folder({ id: 'root', kind: 'git', role: 'library' })] })]),
      tryUpdateFolder: async () => ({ ok: false as const, error: { status: 400, message: 'Bad Request' } }),
    };
    const s = new WorkspacesSectionState();
    await s.load(api);
    await s.setRole(api, 'root', 'quality');
    expect(repositoriesOf(s.workspaces[0])[0].role).toBe('library');
    expect(s.roleError).toContain('Bad Request');
  });

  it('says a refused save through the shared Notice: what failed, then why', async () => {
    const api = {
      ...okApi([workspace({ ...sensei, folders: [folder({ id: 'root', kind: 'git', role: 'library' })] })]),
      tryUpdateFolder: async () => ({ ok: false as const, error: { status: 400, message: 'Bad Request' } }),
    };
    const s = new WorkspacesSectionState();
    await s.load(api);
    expect(s.saveNotice).toBeNull();
    await s.setRole(api, 'root', 'quality');
    expect(s.saveNotice).toMatchObject({ tone: 'fault', title: expect.stringMatching(/^Couldn't save the role for /) });
    expect(s.saveNotice!.detail).toContain('Bad Request');
  });

  it('filters the placed and unplaced lists by the search query', async () => {
    const stale = workspace({ id: 'stale', name: 'old-thing', folders: [] });
    const s = new WorkspacesSectionState();
    await s.load(okApi([sensei, stale]));
    s.query = 'old';
    expect(s.placed.map((p) => p.id)).toEqual([]);
    expect(s.unplaced.map((p) => p.id)).toEqual(['stale']);
  });

  it('saves a rename to the daemon, and rolls it back when the save fails', async () => {
    const saved: Array<[string, unknown]> = [];
    let fail = false;
    const api = {
      ...okApi([sensei]),
      tryUpdateWorkspace: async (id: string, patch: object) => {
        saved.push([id, patch]);
        return fail
          ? { ok: false as const, error: { status: 500, message: 'down' } }
          : { ok: true as const, data: undefined };
      },
    };
    const s = new WorkspacesSectionState();
    await s.load(api);
    await s.rename(api, 'sensei', 'sensei core');
    expect(saved).toEqual([['sensei', { name: 'sensei core' }]]);
    expect(s.workspaces[0].name).toBe('sensei core');

    fail = true;
    await s.rename(api, 'sensei', 'oops');
    expect(s.workspaces[0].name).toBe('sensei core');
    expect(s.renameError).toContain('down');
  });

  // #115: an accepted mutation must reach the app-wide store (badge, palette,
  // index) — a refused one must not.
  it('fires onChanged only when the daemon accepted a mutation', async () => {
    let fail = false;
    const api = {
      ...okApi([sensei]),
      tryUpdateWorkspace: async () =>
        fail
          ? { ok: false as const, error: { status: 500, message: 'down' } }
          : { ok: true as const, data: undefined },
    };
    let changes = 0;
    const s = new WorkspacesSectionState(() => {
      changes += 1;
    });
    await s.load(api);
    expect(changes).toBe(0);
    await s.rename(api, 'sensei', 'sensei core');
    expect(changes).toBe(1);
    fail = true;
    await s.rename(api, 'sensei', 'oops');
    expect(changes).toBe(1);
  });

  describe('membership (#19 phase 2.1)', () => {
    const memberFolder = folder({
      id: 'root',
      name: 'sensei',
      path: '/w/sensei',
      kind: 'git',
      repository_id: 'repo-1',
    });
    const wsx = workspace({ id: 'ws1', name: 'one', folders: [memberFolder] });
    const empty2 = workspace({ id: 'ws2', name: 'two', folders: [] });

    it('removes a repository by canonical id, optimistically', async () => {
      const removed: Array<[string, string]> = [];
      const api = {
        ...okApi([wsx]),
        tryUnlinkRepository: async (w: string, r: string) => {
          removed.push([w, r]);
          return { ok: true as const, data: { ok: true } };
        },
        tryLinkRepository: async () => ({ ok: true as const, data: { ok: true } }),
        tryMergeWorkspaces: async () => ({ ok: true as const, data: { ok: true } }),
      tryGetScanRoots: async () => ({ ok: true as const, data: [] }),
      tryGroupWorkspaceTogether: async () => ({ ok: true as const, data: { ok: true, workspace_id: '', watch_root: '', results: [] } }),
      tryListWorkspaceProposals: async () => ({ ok: true as const, data: [] }),
      tryAcceptWorkspaceProposal: async () => ({ ok: true as const, data: { ok: true, proposal_id: '', workspace_id: '', workspace_created: true, workspace_name: '', linked: [], not_local: [], link_errors: [], team_suggestion: null } }),
      tryDismissWorkspaceProposal: async () => ({ ok: true as const, data: { ok: true } }),
        tryListCandidateRepositories: async () => ({ ok: true as const, data: [] }),
      };
      const s = new WorkspacesSectionState();
      await s.load(api);
      await s.removeRepository(api, 'ws1', 'root');
      expect(removed).toEqual([['ws1', 'repo-1']]);
      expect(repositoriesOf(s.workspaces[0])).toEqual([]);
      expect(s.membershipError).toBeNull();
    });

    it('rolls a removal back and says so when the daemon refuses', async () => {
      const api = {
        ...okApi([wsx]),
        tryUnlinkRepository: async () => ({
          ok: false as const,
          error: { status: 500, message: 'down' },
        }),
        tryLinkRepository: async () => ({ ok: true as const, data: { ok: true } }),
        tryMergeWorkspaces: async () => ({ ok: true as const, data: { ok: true } }),
      tryGetScanRoots: async () => ({ ok: true as const, data: [] }),
      tryGroupWorkspaceTogether: async () => ({ ok: true as const, data: { ok: true, workspace_id: '', watch_root: '', results: [] } }),
      tryListWorkspaceProposals: async () => ({ ok: true as const, data: [] }),
      tryAcceptWorkspaceProposal: async () => ({ ok: true as const, data: { ok: true, proposal_id: '', workspace_id: '', workspace_created: true, workspace_name: '', linked: [], not_local: [], link_errors: [], team_suggestion: null } }),
      tryDismissWorkspaceProposal: async () => ({ ok: true as const, data: { ok: true } }),
        tryListCandidateRepositories: async () => ({ ok: true as const, data: [] }),
      };
      const s = new WorkspacesSectionState();
      await s.load(api);
      await s.removeRepository(api, 'ws1', 'root');
      expect(repositoriesOf(s.workspaces[0]).map((f) => f.id)).toEqual(['root']);
      expect(s.membershipError).toContain('down');
      expect(s.saveNotice).toMatchObject({
        tone: 'fault',
        title: expect.stringMatching(/^Couldn't remove /),
      });
    });

    it('adds a repository by id and reloads the truth', async () => {
      const linked: string[] = [];
      let lists = 0;
      const api = {
        tryListWorkspaces: async () => {
          lists += 1;
          return { ok: true as const, data: [wsx, empty2] };
        },
        tryUpdateFolder: async () => ({ ok: true as const, data: undefined }),
        tryUpdateWorkspace: async () => ({ ok: true as const, data: undefined }),
        tryUnlinkRepository: async () => ({ ok: true as const, data: { ok: true } }),
        tryLinkRepository: async (_w: string, r: string) => {
          linked.push(r);
          return { ok: true as const, data: { ok: true } };
        },
        tryMergeWorkspaces: async () => ({ ok: true as const, data: { ok: true } }),
      tryGetScanRoots: async () => ({ ok: true as const, data: [] }),
      tryGroupWorkspaceTogether: async () => ({ ok: true as const, data: { ok: true, workspace_id: '', watch_root: '', results: [] } }),
      tryListWorkspaceProposals: async () => ({ ok: true as const, data: [] }),
      tryAcceptWorkspaceProposal: async () => ({ ok: true as const, data: { ok: true, proposal_id: '', workspace_id: '', workspace_created: true, workspace_name: '', linked: [], not_local: [], link_errors: [], team_suggestion: null } }),
      tryDismissWorkspaceProposal: async () => ({ ok: true as const, data: { ok: true } }),
        tryListCandidateRepositories: async () => ({ ok: true as const, data: [] }),
      };
      const s = new WorkspacesSectionState();
      await s.load(api);
      await s.addRepository(api, 'ws2', 'repo-9');
      expect(linked).toEqual(['repo-9']);
      expect(lists).toBe(2); // initial load plus the post-add reload
    });

    it('merges a workspace into its target by id and reloads', async () => {
      const merged: Array<[string, string[]]> = [];
      const api = {
        ...okApi([wsx, empty2]),
        tryUnlinkRepository: async () => ({ ok: true as const, data: { ok: true } }),
        tryLinkRepository: async () => ({ ok: true as const, data: { ok: true } }),
        tryMergeWorkspaces: async (t: string, sources: string[]) => {
          merged.push([t, sources]);
          return { ok: true as const, data: { ok: true } };
        },
        tryListCandidateRepositories: async () => ({ ok: true as const, data: [] }),
      };
      const s = new WorkspacesSectionState();
      await s.load(api);
      await s.mergeInto(api, 'ws1', 'ws2');
      expect(merged).toEqual([['ws2', ['ws1']]]);
    });

    it('loads candidates once per workspace and caches them', async () => {
      let calls = 0;
      const api = {
        ...okApi([wsx]),
        tryUnlinkRepository: async () => ({ ok: true as const, data: { ok: true } }),
        tryLinkRepository: async () => ({ ok: true as const, data: { ok: true } }),
        tryMergeWorkspaces: async () => ({ ok: true as const, data: { ok: true } }),
      tryGetScanRoots: async () => ({ ok: true as const, data: [] }),
      tryGroupWorkspaceTogether: async () => ({ ok: true as const, data: { ok: true, workspace_id: '', watch_root: '', results: [] } }),
      tryListWorkspaceProposals: async () => ({ ok: true as const, data: [] }),
      tryAcceptWorkspaceProposal: async () => ({ ok: true as const, data: { ok: true, proposal_id: '', workspace_id: '', workspace_created: true, workspace_name: '', linked: [], not_local: [], link_errors: [], team_suggestion: null } }),
      tryDismissWorkspaceProposal: async () => ({ ok: true as const, data: { ok: true } }),
        tryListCandidateRepositories: async () => {
          calls += 1;
          return {
            ok: true as const,
            data: [{ id: 'repo-9', repo_key: 'github.com/o/r', name: 'r' }],
          };
        },
      };
      const s = new WorkspacesSectionState();
      await s.load(api);
      await s.loadCandidates(api, 'ws1');
      await s.loadCandidates(api, 'ws1');
      expect(calls).toBe(1);
      expect(s.candidatesFor('ws1')?.map((c) => c.id)).toEqual(['repo-9']);
      expect(s.candidatesFor('ws2')).toBeUndefined(); // not loaded ≠ empty
    });
  });

  describe('group together (#19 phase 2.2)', () => {
    const roots = [
      { id: 'root-1', path: '/home/u/Developer', name: 'Developer', status: 'watching' as const, excluded: [], repos_found: 3, scanned: true, modified_at: '' },
      { id: 'root-2', path: '/home/u/Work', name: 'Work', status: 'watching' as const, excluded: [], repos_found: 1, scanned: true, modified_at: '' },
    ];

    it('loads watch roots once and defaults a workspace to the first root', async () => {
      let calls = 0;
      const api = {
        ...okApi([sensei]),
        tryGetScanRoots: async () => {
          calls += 1;
          return { ok: true as const, data: roots };
        },
      };
      const s = new WorkspacesSectionState();
      await s.load(api);
      expect(s.watchRoots).toBeNull();
      expect(s.groupRootFor('ws1')).toBe('');
      await s.loadWatchRoots(api);
      await s.loadWatchRoots(api);
      expect(calls).toBe(1);
      expect(s.groupRootFor('ws1')).toBe('root-1');
      s.groupRootId['ws1'] = 'root-2';
      expect(s.groupRootFor('ws1')).toBe('root-2');
    });

    it('reports a failed roots load instead of caching an empty list', async () => {
      const api = {
        ...okApi([sensei]),
        tryGetScanRoots: async () => ({ ok: false as const, error: { status: 500, message: 'roots down' } }),
      };
      const s = new WorkspacesSectionState();
      await s.load(api);
      await s.loadWatchRoots(api);
      expect(s.watchRoots).toBeNull();
      expect(s.membershipError).toContain('roots down');
    });

    it('groups with the chosen root and clone flag, then reloads', async () => {
      const seen: Array<[string, string, boolean]> = [];
      let loads = 0;
      const api = {
        ...okApi([sensei]),
        tryListWorkspaces: async () => {
          loads += 1;
          return { ok: true as const, data: [sensei] };
        },
        tryGetScanRoots: async () => ({ ok: true as const, data: roots }),
        tryGroupWorkspaceTogether: async (ws: string, root: string, clone: boolean) => {
          seen.push([ws, root, clone]);
          return {
            ok: true as const,
            data: {
              ok: true,
              workspace_id: ws,
              watch_root: '/home/u/Work',
              results: [{ repo_key: 'github.com/o/r', action: 'moved' as const, to: '/home/u/Work/ws/r' }],
            },
          };
        },
      };
      const s = new WorkspacesSectionState();
      await s.load(api);
      await s.loadWatchRoots(api);
      s.groupRootId['sensei'] = 'root-2';
      s.groupCloneMissing = true;
      await s.groupTogether(api, s.workspaces[0]);
      expect(seen).toEqual([['sensei', 'root-2', true]]);
      expect(s.membershipError).toBeNull();
      expect(loads).toBe(2); // initial load + reload after grouping
    });

    it('surfaces missing members and per-repo errors in the notice', async () => {
      const api = {
        ...okApi([sensei]),
        tryGetScanRoots: async () => ({ ok: true as const, data: roots }),
        tryGroupWorkspaceTogether: async () => ({
          ok: true as const,
          data: {
            ok: true,
            workspace_id: 'ws1',
            watch_root: '/home/u/Developer',
            results: [
              { repo_key: 'github.com/o/a', action: 'moved' as const },
              { repo_key: 'github.com/o/b', action: 'missing_local' as const },
              { repo_key: 'github.com/o/c', action: 'error' as const, error: 'cross-device move' },
            ],
          },
        }),
      };
      const s = new WorkspacesSectionState();
      await s.load(api);
      await s.loadWatchRoots(api);
      await s.groupTogether(api, s.workspaces[0]);
      expect(s.membershipError).toContain('cross-device move');
      expect(s.saveNotice?.title).toContain('hit errors');
    });

    it('loads proposals once and keeps failures retryable', async () => {
      const proposal = {
        id: 'prop-1',
        owner: 'acme',
        provider: 'github',
        repo_keys: ['github.com/acme/api', 'github.com/acme/web'],
        active_repos: 2,
        last_activity_at: '2026-12-01T10:00:00Z',
        status: 'open' as const,
        workspace_id: null,
        created_at: '2026-12-10T00:00:00Z',
      };
      let calls = 0;
      const api = {
        ...okApi([sensei]),
        tryListWorkspaceProposals: async () => {
          calls += 1;
          return { ok: true as const, data: [proposal] };
        },
      };
      const s = new WorkspacesSectionState();
      await s.load(api);
      expect(s.proposals).toBeNull();
      await s.loadProposals(api);
      await s.loadProposals(api);
      expect(calls).toBe(1);
      expect(s.proposals?.map((p) => p.id)).toEqual(['prop-1']);

      const failing = {
        ...okApi([sensei]),
        tryListWorkspaceProposals: async () => ({
          ok: false as const,
          error: { status: 500, message: 'suggestions down' },
        }),
      };
      const s2 = new WorkspacesSectionState();
      await s2.load(failing);
      await s2.loadProposals(failing);
      expect(s2.proposals).toBeNull();
      expect(s2.membershipError).toContain('suggestions down');
    });

    it('accepts a proposal with the edited name and holds the team suggestion', async () => {
      const proposal = {
        id: 'prop-1',
        owner: 'acme',
        provider: 'github',
        repo_keys: ['github.com/acme/api'],
        active_repos: 1,
        last_activity_at: null,
        status: 'open' as const,
        workspace_id: null,
        created_at: '2026-12-10T00:00:00Z',
      };
      const seen: Array<[string, string | undefined]> = [];
      const api = {
        ...okApi([sensei]),
        tryListWorkspaceProposals: async () => ({ ok: true as const, data: [proposal] }),
        tryAcceptWorkspaceProposal: async (id: string, name?: string) => {
          seen.push([id, name]);
          return {
            ok: true as const,
            data: {
              ok: true,
              proposal_id: id,
              workspace_id: 'ws-new',
              workspace_created: true,
              workspace_name: name ?? '',
              linked: ['github.com/acme/api'],
              not_local: [],
              link_errors: [],
              team_suggestion: {
                org: 'acme',
                suggested_slug: 'my-team',
                url: 'https://github.com/orgs/acme/teams/new',
              },
            },
          };
        },
      };
      const s = new WorkspacesSectionState();
      await s.load(api);
      await s.loadProposals(api);
      s.proposalNames['prop-1'] = 'My Team';
      await s.acceptProposal(api, s.proposals![0]);
      expect(seen).toEqual([['prop-1', 'My Team']]);
      expect(s.teamSuggestion?.suggested_slug).toBe('my-team');
      expect(s.proposals).toEqual([]);
      expect(s.membershipError).toBeNull();
    });

    it('dismisses a proposal and drops its card; failures surface', async () => {
      const proposal = {
        id: 'prop-1',
        owner: 'acme',
        provider: 'github',
        repo_keys: ['github.com/acme/api'],
        active_repos: 1,
        last_activity_at: null,
        status: 'open' as const,
        workspace_id: null,
        created_at: '2026-12-10T00:00:00Z',
      };
      const api = {
        ...okApi([sensei]),
        tryListWorkspaceProposals: async () => ({ ok: true as const, data: [proposal] }),
      };
      const s = new WorkspacesSectionState();
      await s.load(api);
      await s.loadProposals(api);
      await s.dismissProposal(api, s.proposals![0]);
      expect(s.proposals).toEqual([]);

      const failing = {
        ...api,
        tryDismissWorkspaceProposal: async () => ({
          ok: false as const,
          error: { status: 409, message: 'already decided' },
        }),
      };
      const s2 = new WorkspacesSectionState();
      await s2.load(failing);
      await s2.loadProposals(failing);
      await s2.dismissProposal(failing, s2.proposals![0]);
      expect(s2.proposals?.map((p) => p.id)).toEqual(['prop-1']);
      expect(s2.membershipError).toContain('already decided');
    });

    it('labels a null-key result by name, never "null"', () => {
      const s = summarizeGroupResults([
        { repo_key: null, name: 'local-thing', action: 'missing_local' },
        { repo_key: null, action: 'error', error: 'boom' },
      ]);
      expect(s.missing).toEqual(['local-thing']);
      expect(s.errors).toEqual(['(unnamed repository): boom']);
    });

    it('summarizes a run by outcome', () => {
      const s = summarizeGroupResults([
        { repo_key: 'a', action: 'moved' },
        { repo_key: 'b', action: 'cloned' },
        { repo_key: 'c', action: 'already_grouped' },
        { repo_key: 'd', action: 'missing_local' },
        { repo_key: 'e', action: 'error', error: 'boom' },
      ]);
      expect(s).toEqual({
        moved: 1,
        cloned: 1,
        alreadyGrouped: 1,
        missing: ['d'],
        errors: ['e: boom'],
      });
    });
  });
});
