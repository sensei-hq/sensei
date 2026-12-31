// packages/ui — Svelte components shared by the desktop app and the dōjō (#293).
// Reached through each app's `@sensei/ui` alias, as @sensei/glyphs is.
export { default as Screen } from './Screen.svelte';
export { default as ShellScreen } from './ShellScreen.svelte';
export { default as Notice } from './Notice.svelte';
export { default as Eyebrow } from './Eyebrow.svelte';
export { default as EmptyState } from './EmptyState.svelte';
export { default as Banner } from './Banner.svelte';
export { default as Loading } from './Loading.svelte';
export { default as Mark } from './Mark.svelte';
export { default as StateView } from './StateView.svelte';
export { default as StatCard } from './StatCard.svelte';
export { statSpan } from './stat-span.js';
export {
  NOTICE_TONES,
  noticeTone,
  toneForReasonKind,
  noticeMark,
  noticeFromReason,
  noticeFromApiError,
  noticeForRouteError,
  failureNotice,
  loadFailedNotice,
  stateErrorNotice,
  BANNER_TONES,
  DEFAULT_REMEDY,
} from './notice.js';
export { setStateDefaults, useStateDefaults } from './state-defaults.js';
export { setGlyphMode, useGlyphMode } from './glyph-mode.js';
export { setViewStates, useViewStates } from './view-states.js';
// The setup/health ledger set (#109): gate rows every shell renders alike.
export { default as GateRow } from './GateRow.svelte';
export { default as StatusIndicator } from './StatusIndicator.svelte';
export { default as StatusDisc } from './StatusDisc.svelte';
export { default as Spinner } from './Spinner.svelte';
export { componentStatusView } from './health-status.js';
/** @typedef {import('./health-types.js').Component} Component */
/** @typedef {import('./health-types.js').ComponentId} ComponentId */
/** @typedef {import('./health-types.js').ComponentStatus} ComponentStatus */
/** @typedef {import('./health-types.js').PackageManagerId} PackageManagerId */
/** @typedef {import('./health-status.js').ComponentStatusView} ComponentStatusView */
