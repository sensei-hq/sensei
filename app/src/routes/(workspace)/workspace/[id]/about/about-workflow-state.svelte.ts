// Workspace · About — the workflow section's read (#76): the resolved
// `workflow.*` config for this workspace (ACP overrides from its
// `preferred_acp` over global settings over shipped defaults), and the
// Retry a failed read offers. Same shape as the repos/binding reads in
// about-reads-state: a failed read is its error, never a default config
// standing in for one the daemon could not resolve.
import { failureNotice } from '@sensei/ui';
import type { SenseiApi } from '$lib/api.js';
import type { WorkflowConfigView } from '$lib/types.js';

/** The workflow read: the resolved config, or the error it failed with. */
export interface WorkflowRead {
  config: WorkflowConfigView | null;
  workflowError: string | null;
  workflowNotice: ReturnType<typeof failureNotice>;
}

/** Read this workspace's resolved workflow config. */
export async function readWorkflowConfig(
  api: SenseiApi,
  workspaceId: string,
): Promise<WorkflowRead> {
  const res = await api.tryGetWorkflowConfig(workspaceId);
  const error = res.ok ? null : res.error.message;
  return {
    config: res.ok ? res.data : null,
    workflowError: error,
    workflowNotice: failureNotice("Couldn't read this workspace's workflow config", error),
  };
}

/** The About page's workflow section state, seeded from the loader's
 *  read; a Retry re-reads through the same function (never a full
 *  navigation) and joins an in-flight read instead of doubling it. */
export class WorkflowSectionState {
  config = $state<WorkflowConfigView | null>(null);
  error = $state<string | null>(null);
  notice = $state<ReturnType<typeof failureNotice>>(null);
  #inFlight: Promise<void> | null = null;

  seed(read: WorkflowRead | undefined) {
    if (!read) return;
    this.config = read.config;
    this.error = read.workflowError;
    this.notice = read.workflowNotice;
  }

  async reload(api: SenseiApi, workspaceId: string): Promise<void> {
    if (this.#inFlight) return this.#inFlight;
    this.#inFlight = (async () => {
      this.seed(await readWorkflowConfig(api, workspaceId));
    })().finally(() => {
      this.#inFlight = null;
    });
    return this.#inFlight;
  }
}
