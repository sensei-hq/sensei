import { describe, it, expect } from 'vitest';
import type { SenseiApi } from '$lib/api.js';
import { readWorkflowConfig, WorkflowSectionState } from './about-workflow-state.svelte.js';

const CONFIG = {
  issue_tool: 'gh',
  spec_tool: 'adr',
  flow: 'git-flow',
  parallel: 'worktrees',
  pr_approval: 'solo',
  command_approval: 'inbox-approve',
  review_depth: 'required',
  review_adversarial: 'risk-scaled',
  acp: 'claude-code',
};

function fakeApi(result: unknown): SenseiApi {
  return {
    tryGetWorkflowConfig: async () => result,
  } as unknown as SenseiApi;
}

describe('readWorkflowConfig', () => {
  it('returns the resolved config on success', async () => {
    const read = await readWorkflowConfig(fakeApi({ ok: true, data: CONFIG }), 'ws1');
    expect(read.config).toEqual(CONFIG);
    expect(read.workflowError).toBeNull();
    expect(read.workflowNotice).toBeNull();
  });

  it('surfaces the failure as the error, never a default config', async () => {
    const read = await readWorkflowConfig(
      fakeApi({ ok: false, error: { status: 500, message: 'boom' } }),
      'ws1',
    );
    expect(read.config).toBeNull();
    expect(read.workflowError).toBe('boom');
    expect(read.workflowNotice).not.toBeNull();
  });
});

describe('WorkflowSectionState', () => {
  it('seeds from the loader read and reloads through the same read', async () => {
    const state = new WorkflowSectionState();
    state.seed(await readWorkflowConfig(fakeApi({ ok: true, data: CONFIG }), 'ws1'));
    expect(state.config?.spec_tool).toBe('adr');
    expect(state.error).toBeNull();
    await state.reload(fakeApi({ ok: false, error: { status: 500, message: 'boom' } }), 'ws1');
    expect(state.config).toBeNull();
    expect(state.error).toBe('boom');
  });
});
