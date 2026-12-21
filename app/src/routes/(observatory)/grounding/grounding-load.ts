// The grounding (refocus) pack read, shared by the route's loader path
// and the screen's state. The daemon composes one Markdown pack
// (guardrails + workflow state + memory + tooling); this module splits
// it into sections for display. A pack that could not be read is the
// error it was, never an empty pack the screen would render as
// "nothing grounds this session" (#288 pattern).
import { failureReason, type SenseiApi } from '$lib/api.js';

/** The read the screen makes — injected so a spec can fail it. */
export type RefocusApi = Pick<SenseiApi, 'tryGetRefocus'>;

export interface GroundingSection {
  title: string;
  body: string;
}

export interface GroundingPack {
  title: string;
  sections: GroundingSection[];
  error: string | null;
}

/** Split a refocus pack by its `##` headings. Lines before the first
 *  heading (the repo line) form a leading section body under the title. */
export function parseRefocusMarkdown(md: string): { title: string; sections: GroundingSection[] } {
  let title = '';
  const sections: GroundingSection[] = [];
  let current: GroundingSection | null = null;
  const pushLine = (line: string) => {
    if (!current) {
      current = { title: '', body: '' };
      sections.push(current);
    }
    current.body += (current.body ? '\n' : '') + line;
  };
  for (const line of md.split('\n')) {
    if (line.startsWith('# ')) {
      title = line.slice(2).trim();
    } else if (line.startsWith('## ')) {
      current = { title: line.slice(3).trim(), body: '' };
      sections.push(current);
    } else {
      pushLine(line);
    }
  }
  for (const s of sections) s.body = s.body.trim();
  return { title, sections: sections.filter((s) => s.title || s.body) };
}

/** The pack read — its failure is the error, never an empty pack. */
export async function readGroundingPack(
  api: RefocusApi,
  folder: string,
  workspace: string,
): Promise<GroundingPack> {
  const read = await api.tryGetRefocus(folder, workspace);
  if (!read.ok) return { title: '', sections: [], error: failureReason(read.error) };
  const { title, sections } = parseRefocusMarkdown(read.data);
  return { title, sections, error: null };
}

/** The folder to ground against from a workspace payload: the first
 *  folder carrying an absolute path (`abs_path`, else an absolute
 *  `path`). Null when the workspace carries no folders — the screen
 *  says so instead of asking the daemon to guess. */
export function firstFolderPath(workspace: unknown): string | null {
  const folders = (workspace as { folders?: unknown } | null)?.folders;
  if (!Array.isArray(folders)) return null;
  for (const key of ['abs_path', 'path'] as const) {
    for (const f of folders) {
      const v = (f as Record<string, unknown> | null)?.[key];
      if (typeof v === 'string' && v.startsWith('/')) return v;
    }
  }
  return null;
}
