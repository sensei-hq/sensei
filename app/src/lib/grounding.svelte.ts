// Grounding screen state (#47): the workspace picker + the refocus
// pack for the selected workspace — "what's grounding this session":
// guardrails, workflow state, latest memory, and known tooling, in one
// daemon-composed read. Presentation only; the read itself lives in
// grounding-load.ts so the parse/failure semantics are unit-tested
// without mounting the page.
import type { SenseiApi } from './api.js';
import type { WorkspaceListItem } from './types.js';
import {
  firstFolderPath,
  readGroundingPack,
  type GroundingPack,
} from '../routes/(observatory)/grounding/grounding-load.js';

type GroundingApi = Pick<SenseiApi, 'tryGetRefocus' | 'tryGetWorkspace'>;

export class GroundingState {
  /** Workspace choices from the loader's list read. */
  workspaces = $state<WorkspaceListItem[]>([]);
  /** Why the workspace list could not be read, or null. */
  listError = $state<string | null>(null);
  selectedId = $state<string>('');
  pack = $state<GroundingPack | null>(null);
  loading = $state(false);

  /** Seed from the loader's list read (data or its failure, verbatim). */
  setRead(read: { data: WorkspaceListItem[] | null; error: string | null }) {
    this.workspaces = read.data === null ? [] : read.data;
    this.listError = read.error;
    if (!this.selectedId && this.workspaces.length > 0) {
      this.selectedId = this.workspaces[0].id;
    }
  }

  get selected(): WorkspaceListItem | undefined {
    return this.workspaces.find((w) => w.id === this.selectedId);
  }

  /** Fetch the refocus pack for the selected workspace. The folder is
   *  derived from the workspace detail (folders ride the list payload
   *  too, but the detail is the shape `firstFolderPath` is written
   *  against); no folder path is an honest error, never a guess. */
  async loadPack(api: GroundingApi) {
    const ws = this.selected;
    if (!ws) {
      this.pack = { title: '', sections: [], error: 'Select a workspace first.' };
      return;
    }
    this.loading = true;
    try {
      const detail = await api.tryGetWorkspace(ws.id);
      const folder = firstFolderPath(detail.ok ? detail.data : ws);
      this.pack = folder
        ? await readGroundingPack(api, folder, ws.name)
        : {
            title: '',
            sections: [],
            error: 'This workspace has no folder path to ground against.',
          };
    } finally {
      this.loading = false;
    }
  }
}
