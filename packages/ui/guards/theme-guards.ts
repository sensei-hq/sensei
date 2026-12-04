// The theme guards every frontend runs over its own sources: the app over app/src and
// packages/ui, the dōjō over dojo/src. One copy, so the frontends cannot drift apart on
// what counts as a violation. The website keeps its own copy in its own repository.
//
// Test-only: node's fs, never imported by the runtime index.
import { readdirSync, readFileSync } from "node:fs";
import { join, relative } from "node:path";

// The user (2026-10-28): rokkit, sensei and the dōjō share one theme — rokkit's zen-sumi
// family, imported, not a copy. Each frontend may ADD tokens but overrides none of these.
export const ROKKIT_TOKENS = [
  "paper", "paper-soft", "paper-mute", "paper-edge", "ink", "ink-soft", "ink-mute", "ink-faint",
  "primary", "on-primary", "secondary", "tertiary", "accent", "success", "warning", "danger", "error", "info",
  "accent-soft", "success-soft", "warning-soft", "danger-soft", "error-soft", "info-soft",
];

export type ThemeConfig = { palettes?: unknown; skin?: unknown; overrides?: Record<string, unknown> };

/** The rokkit tokens a config overrides — none is allowed. */
export function overriddenRokkitTokens(cfg: ThemeConfig): string[] {
  return Object.keys(cfg.overrides ?? {}).filter((k) => ROKKIT_TOKENS.includes(k));
}

// A role's -soft tint stays light in both modes, so its bright text reads 2.9:1 on it by day and
// worse by night (axe, 2026-10-28). Text on a tint is `text-on-{role}-soft` (rokkit ≥ 1.12).
const ROLES = ["accent", "success", "warning", "danger", "error", "info"];

/** Every component and module source under `dir`, specs and snapshots left out. */
export function sources(dir: string): string[] {
  return readdirSync(dir, { withFileTypes: true }).flatMap((e) => {
    const path = join(dir, e.name);
    if (e.isDirectory()) return e.name === "__snapshots__" ? [] : sources(path);
    return /\.(svelte|ts|js)$/.test(e.name) && !/\.spec\./.test(e.name) ? [path] : [];
  });
}

/** Each place a role's bright text is drawn on its own tint, as `file:line …`. */
export function brightTextOnTint(files: string[], root: string): string[] {
  return files.flatMap((f) => {
    // Comments describe classes; only code draws them.
    const text = readFileSync(f, "utf8")
      .replace(/\/\*[\s\S]*?\*\/|<!--[\s\S]*?-->/g, (c) => c.replace(/[^\n]/g, " "))
      .replace(/(^|\s)\/\/.*$/gm, "$1");
    const lines = text.split("\n").flatMap((line, i) =>
      // A tone table may list a role's paper text beside its tint — when it also gives the tint's own.
      ROLES.filter(
        (r) =>
          line.includes(`bg-${r}-soft`) &&
          new RegExp(`(?<![\\w-])text-${r}(?![\\w-])`).test(line) &&
          !line.includes(`text-on-${r}-soft`),
      ).map((r) => `${relative(root, f)}:${i + 1} text-${r} on bg-${r}-soft`),
    );
    const directives = ROLES.filter(
      (r) => text.includes(`class:bg-${r}-soft=`) && text.includes(`class:text-${r}=`),
    ).map((r) => `${relative(root, f)} class:text-${r} beside class:bg-${r}-soft`);
    return [...lines, ...directives];
  });
}

// `ink` is near-white by night and a -soft tint stays light, so ink text on a tint reads ~1:1 in dark
// mode (Settings · Dōjō's "Dōjō to sensei" tile, 2026-11-04). An element on a tint, and everything
// nested inside it, writes `text-on-{role}-soft`, never `text-ink*`.
/** Each tint with ink drawn on it or inside it, as `file:line …`. */
export function inkOnTint(files: string[], root: string): string[] {
  const indent = (l: string) => l.length - l.trimStart().length;
  return files.filter((f) => f.endsWith(".svelte")).flatMap((f) => {
    const lines = readFileSync(f, "utf8").split("\n");
    return lines.flatMap((line, i) =>
      // A tint chosen by a condition (`tint ? 'bg-accent-soft' : 'bg-paper'`) pairs its text by the same
      // condition, which a line scan cannot see: the component's own spec pins each surface's pair.
      ROLES.filter(
        (r) =>
          new RegExp(`(?<![\\w-])bg-${r}-soft(?![\\w-])`).test(line) &&
          !new RegExp(`[?:]\\s*['"]bg-${r}-soft`).test(line),
      ).flatMap((r) => {
        const block = [line];
        for (let j = i + 1; j < lines.length && (lines[j].trim() === "" || indent(lines[j]) > indent(line)); j++)
          block.push(lines[j]);
        return block.some((b) => /(?<![\w-])text-ink(-soft|-mute|-faint)?(?![\w-])/.test(b))
          ? [`${relative(root, f)}:${i + 1} text-ink* on or inside bg-${r}-soft`]
          : [];
      }),
    );
  });
}
