// app/src/lib/health-types.ts

// ── Closed enums ─────────────────────────────────────────────────────────

export type Platform        = 'macos' | 'linux' | 'windows';
export type HealthStatus    = 'checking' | 'resolving' | 'ok' | 'needs-action';

// ComponentStatus / ComponentId / PackageManagerId / Component live in
// @sensei/ui (#109) with the ledger components; re-exported here so the
// app's existing $lib/health-types imports keep working.
import type { Component, ComponentId, PackageManagerId } from '@sensei/ui';
export type { Component, ComponentId, ComponentStatus, PackageManagerId } from '@sensei/ui';

/** The daemon's own DB-connection mode, reported by the daemon that served the
 *  payload. Distinct from the Postgres component status: 'degraded' means the
 *  daemon has no working pool yet (e.g. it lost the cold-boot race) and is
 *  self-healing, even if Postgres itself probes 'ready'. Absent when the payload
 *  wasn't produced by a daemon. */
// `provisioning` is a first install whose database is still being built — a
// wait, not a fault. Mirrors `sensei_bootstrap::DaemonDbMode`; keep in step.
export type DaemonDbMode = 'full' | 'provisioning' | 'degraded';

export const COMPONENT_ORDER: readonly ComponentId[] =
  ['postgres', 'ollama', 'sensei', 'database', 'daemon'] as const;

// ── Remedy — opaque strings produced by the Rust crate ───────────────────

export interface Remedy {
  message: string;
  script: string;
  url: string | null;
}

// ── Discriminated union: status === 'needs-action' ⇔ remedy !== null ─────

type PayloadBase = {
  version: string;
  uptimeSeconds: number;
  platform: Platform;
  packageManager: Component;
  components: Component[];
  /** Present only on daemon-served payloads; omitted by the bootstrap sidecar. */
  daemonDbMode?: DaemonDbMode;
};

export type HealthPayload =
  | (PayloadBase & { status: Exclude<HealthStatus, 'needs-action'>; remedy: null })
  | (PayloadBase & { status: 'needs-action'; remedy: Remedy });

// ── Streaming events ─────────────────────────────────────────────────────

export type HealthEvent =
  | { kind: 'phase';     phase: Extract<HealthStatus, 'checking' | 'resolving'> }
  | { kind: 'component'; id: ComponentId | PackageManagerId; patch: Partial<Component> }
  | { kind: 'remedy';    remedy: Remedy }
  | { kind: 'report';    payload: HealthPayload };
