import { describe, it, expect } from 'vitest';
import {
  firstFolderPath,
  parseRefocusMarkdown,
  readGroundingPack,
  type RefocusApi,
} from './grounding-load.js';

const PACK = `# Sensei refocus

Repo: /repo/path

## Guardrails (mandatory + required)

- rule one

## Memory (latest active)

- [convention] note: body text
`;

describe('parseRefocusMarkdown', () => {
  it('splits title, preamble, and sections', () => {
    const { title, sections } = parseRefocusMarkdown(PACK);
    expect(title).toBe('Sensei refocus');
    expect(sections.map((s) => s.title)).toEqual([
      '',
      'Guardrails (mandatory + required)',
      'Memory (latest active)',
    ]);
    expect(sections[0].body).toContain('Repo: /repo/path');
    expect(sections[1].body).toContain('rule one');
    expect(sections[2].body).toContain('note: body text');
  });

  it('is empty on an empty pack', () => {
    expect(parseRefocusMarkdown('')).toEqual({ title: '', sections: [] });
  });
});

describe('readGroundingPack', () => {
  it('returns the parsed pack on success', async () => {
    const api: RefocusApi = {
      tryGetRefocus: async () => ({ ok: true, data: PACK }),
    };
    const pack = await readGroundingPack(api, '/repo/path', 'ws');
    expect(pack.error).toBeNull();
    expect(pack.title).toBe('Sensei refocus');
    expect(pack.sections).toHaveLength(3);
  });

  it('surfaces the read failure, never an empty pack', async () => {
    const api: RefocusApi = {
      tryGetRefocus: async () => ({ ok: false, error: { status: 500, message: 'boom' } }),
    };
    const pack = await readGroundingPack(api, '/repo/path', 'ws');
    expect(pack.sections).toEqual([]);
    expect(pack.error).toContain('boom');
  });
});

describe('firstFolderPath', () => {
  it('prefers abs_path, falls back to an absolute path', () => {
    expect(firstFolderPath({ folders: [{ path: '/a' }, { abs_path: '/b' }] })).toBe('/b');
    expect(firstFolderPath({ folders: [{ path: '/a' }] })).toBe('/a');
    expect(firstFolderPath({ folders: [{ path: 'relative' }] })).toBeNull();
    expect(firstFolderPath({ folders: [] })).toBeNull();
    expect(firstFolderPath({})).toBeNull();
    expect(firstFolderPath(null)).toBeNull();
  });
});
