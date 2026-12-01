// Pure view logic for the workspace window sidebar. Kept out of the component so
// the section model, the active-route test, and the health readout formatting
// are unit-testable without mounting (the component itself only reads `page`
// and renders these).
import { ftrPctLabel, ftrBandView, type FtrBandView } from '$lib/ftr.js';
import { KANJI_ICONS } from '$lib/glyph-vocabulary';
import { resolveActiveHref } from '$lib/rail';
import { filterNavByModule } from '$lib/toggles.js';
import { DIAGRAM_VIEWS } from './diagrams/diagrams-nav.js';

export interface SidebarSection {
    id: string;
    kanji: string;
    label: string;
    /** Release-toggle module owning the section (#549); absent = core, always shown. */
    module?: string;
}

/** The workspace window's sections, in nav order. */
export const SECTIONS: SidebarSection[] = [
    // Relay took Intake's place (D90): 継 (to pass on) where 門 (the gate) was — the
    // work still enters here, but it enters as a hand-off to a crew.
    { id: 'relay', kanji: '継', label: 'Relay', module: 'relay-runs-autonomy' },
    { id: 'overview', kanji: '見', label: 'Overview', module: 'observatory-home' },
    { id: 'metrics', kanji: '計', label: 'Metrics', module: 'metrics-impact' },
    { id: 'sessions', kanji: '録', label: 'Sessions', module: 'sessions-analysis' },
    { id: 'memories', kanji: '憶', label: 'Memories', module: 'learnings-knowledge' },
    { id: 'traceability', kanji: '跡', label: 'Traceability', module: 'code-intelligence' },
    { id: 'libraries', kanji: '蔵', label: 'Libraries', module: 'libraries-docs' },
    { id: 'instruments', kanji: '器', label: 'Instruments', module: 'instruments-marketplace' },
    { id: 'patterns', kanji: '型', label: 'Patterns', module: 'code-intelligence' },
    { id: 'impact', kanji: '響', label: 'Impact', module: 'metrics-impact' },
    { id: 'tickets', kanji: '札', label: 'Tickets', module: 'delivery-trackers' },
    { id: 'delivery', kanji: '納', label: 'Delivery Metrics', module: 'delivery-trackers' },
    { id: 'integrations', kanji: '繋', label: 'Integrations', module: 'delivery-trackers' },
    { id: 'about', kanji: '情', label: 'About' },
];

/** A workspace-rail link: section entries plus the Diagrams entries (which
 *  carry a hint beneath as `subtext`). */
export interface WorkspaceNavLink {
    kanji: string;
    icon: string;
    text: string;
    href: string;
    value: string;
    subtext?: string;
    module?: string;
}

/** A workspace-rail group (`This workspace`, `Diagrams`). */
export interface WorkspaceNavGroup {
    text: string;
    children: WorkspaceNavLink[];
    module?: string;
}

/** The workspace window's rail (user, 2026-10-28: the same Rail and List as the
 *  main and settings windows): the section links, each with its kanji and — for
 *  icon mode (#133) — the vocabulary's icon for that kanji; then the Diagrams
 *  subsection, one entry per diagram with its hint beneath (M16 mockup). */
export function buildWorkspaceNav(
    workspaceId: string,
    states: Record<string, boolean> = {},
): WorkspaceNavGroup[] {
    return filterNavByModule(
        [
            {
                text: 'This workspace',
                children: SECTIONS.map((s) => {
                    const href = `/workspace/${workspaceId}/${s.id}`;
                    return {
                        kanji: s.kanji,
                        icon: KANJI_ICONS[s.kanji],
                        text: s.label,
                        href,
                        value: href,
                        ...(s.module === undefined ? {} : { module: s.module }),
                    };
                }),
            },
            {
                text: 'Diagrams',
                module: 'diagrams-codemap',
                children: DIAGRAM_VIEWS.map((d) => {
                    const href = diagramHref(workspaceId, d.id);
                    return { kanji: d.kanji, icon: d.icon, text: d.label, subtext: d.hint, href, value: href };
                }),
            },
        ],
        states,
    ) as WorkspaceNavGroup[];
}

const diagramHref = (workspaceId: string, id: string) => `/workspace/${workspaceId}/diagrams/${id}`;

/** The href of the entry the current route is in (the rails' one rule). */
export function workspaceActiveHref(pathname: string, workspaceId: string): string {
    return resolveActiveHref(pathname, [
        ...SECTIONS.map((s) => `/workspace/${workspaceId}/${s.id}`),
        ...DIAGRAM_VIEWS.map((d) => diagramHref(workspaceId, d.id)),
    ]);
}

/** True when the current path is within the given workspace section. */
export function isSectionActive(pathname: string, workspaceId: string, sectionId: string): boolean {
    return pathname.startsWith(`/workspace/${workspaceId}/${sectionId}`);
}

/** The running build's app version (Vite `define` from package.json), surfaced
 *  in the sidebar footer so it's obvious which version is in front of you — and
 *  whether it matches the daemon after a deploy. */
export const APP_VERSION: string = __SENSEI_APP_VERSION__;

/** The sidebar's FTR headline: the shared band (lib/ftr) for the dot, and the
 *  value in ink — warning only when the rate is low. */
export function ftrHeadline(ftr14d: number | null): FtrBandView & { valueClass: string } {
    const v = ftrBandView(ftr14d);
    return { ...v, valueClass: v.band === 'low' ? v.text : 'text-ink' };
}

/** FTR delta chip vs the prior 14d window: "+N pt" / "−N pt" / "steady", or "—"
 *  when either window is absent (never a fabricated 0). */
export function ftrDelta(ftr14d: number | null, ftr14dPrev: number | null): string {
    if (ftr14d == null || ftr14dPrev == null) return '—';
    const pts = Math.round((ftr14d - ftr14dPrev) * 100);
    if (pts === 0) return 'steady';
    return pts > 0 ? `+${pts} pt` : `−${Math.abs(pts)} pt`;
}

/** Spark tone from the FTR trend direction: improving good, declining bad, else
 *  neutral (also when there's no prior window to compare). */
export function ftrSparkTone(
    ftr14d: number | null,
    ftr14dPrev: number | null,
): 'good' | 'bad' | 'neutral' {
    if (ftr14d == null || ftr14dPrev == null) return 'neutral';
    if (ftr14d > ftr14dPrev) return 'good';
    if (ftr14d < ftr14dPrev) return 'bad';
    return 'neutral';
}

export interface HealthRow {
    label: string;
    value: string;
}

/**
 * The small "Health" readout at the foot of the sidebar. FTR renders the no-data
 * em dash when absent (never a fabricated 0%), and sessions likewise falls back
 * to the em dash rather than inventing a 0.
 */
export function healthRows(ftr14d: number | null, sessions7d: number | null): HealthRow[] {
    return [
        { label: 'FTR · 14d', value: ftrPctLabel(ftr14d) },
        { label: 'Sessions · 7d', value: sessions7d == null ? '—' : String(sessions7d) },
    ];
}
