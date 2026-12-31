import { defineConfig } from 'vitest/config';
import { svelte } from '@sveltejs/vite-plugin-svelte';
import { fileURLToPath } from 'node:url';
import { coreDirFor } from '../packages/testing/core-dir.js';

// The day-bucketing specs (sessions-digest) are written in US Central time: pinned here
// so every run — the pre-commit hook's `bun run test:unit` included — reads the same
// day, whatever the machine's zone or the hour. Set before the workers start; they
// inherit it.
process.env.TZ = 'America/Chicago';

// The core's files (the schema the app's enums mirror): see packages/testing/core-dir.js.
process.env.SENSEI_CORE_DIR ??= coreDirFor(fileURLToPath(new URL('..', import.meta.url)));

export default defineConfig({
  plugins: [svelte()],
  // Mirror the vite-defines from `vite.config.ts` so tests see the same
  // compile-time constants the production bundle does. Without this,
  // `storage-keys.ts` would explode with `__SENSEI_NAMESPACE__ is not
  // defined` because vitest doesn't pick up the app vite.config.ts.
  define: {
    __SENSEI_NAMESPACE__:   JSON.stringify('sensei'),
    __SENSEI_APP_VERSION__: JSON.stringify('0.0.0-test'),
  },
  // packages/* is shared with the dōjō and sits outside this app; a jsdom
  // spec there is served like a browser module, so the server must read it.
  server: { fs: { allow: ['.', '../packages'] } },
  test: {
    // e2e/lib: the inspect harness's own pure helpers (#284).
    include: ['src/**/*.spec.ts', 'src/**/*.spec.svelte.ts', 'e2e/lib/**/*.spec.ts', '../packages/codemap/**/*.spec.ts', '../packages/codemap/**/*.spec.svelte.ts', '../packages/state/**/*.spec.ts', '../packages/state/**/*.spec.svelte.ts', '../packages/ui/**/*.spec.ts', '../packages/ui/**/*.spec.svelte.ts'],
    // jsdom lacks browser APIs @rokkit/chart needs: window.matchMedia at barrel
    // load (AnimatedPlot → svelte/motion), and ResizeObserver for the library's
    // self-sizing chart wrappers. Stub both so chart component tests can run.
    setupFiles: ['./tests/stubs/match-media.ts', './tests/stubs/resize-observer.ts'],
    // Route component tests run in jsdom; lib tests run in node
    environmentMatchGlobs: [
      ['src/routes/**/*.spec.svelte.ts', 'jsdom'],
      ['src/routes/**/*.spec.ts', 'jsdom'],
    ],
    // lcov for the qlty coverage upload (paths are relative to app/, so CI
    // adds the `app` prefix). `bun run test:unit --coverage` writes ./coverage.
    coverage: {
      provider: 'v8',
      reporter: ['text', 'lcov'],
      reportsDirectory: './coverage',
      include: ['src/**'],
      exclude: ['src/**/*.spec.*', 'src/**/*.harness.svelte', 'src/**/test-stubs/**'],
    },
  },
  resolve: {
    // 'browser' condition ensures Svelte resolves to its client build
    conditions: ['browser'],
    // As vite.config.ts: the shared packages take rokkit from this host.
    dedupe: ['@rokkit/ui', '@rokkit/graph', '@rokkit/states', '@rokkit/app'],
    alias: {
      '$lib': '/src/lib',
      // Mirrors svelte.config.js: the vocabulary shared with the dōjō (#133).
      '@sensei/glyphs': fileURLToPath(new URL('../packages/glyphs/index.js', import.meta.url)),
      '@sensei/sdlc-figures': fileURLToPath(new URL('../packages/sdlc-figures/index.js', import.meta.url)),
      '@sensei/ui': fileURLToPath(new URL('../packages/ui/index.js', import.meta.url)),
      '@sensei/codemap': fileURLToPath(new URL('../packages/codemap/index.ts', import.meta.url)),
      '@sensei/state': fileURLToPath(new URL('../packages/state/index.ts', import.meta.url)),

      // SvelteKit generates `$app/*` modules at build time. Under Vitest
      // there's no SvelteKit runtime, so any component or hook that
      // imports `$app/navigation` fails Vite's resolution. Point it at a
      // local stub that lives outside src/ — see tests/stubs/app-navigation.ts.
      '$app/navigation': fileURLToPath(new URL('./tests/stubs/app-navigation.ts', import.meta.url)),
      '$app/state': fileURLToPath(new URL('./tests/stubs/app-state.ts', import.meta.url)),
    },
  },
});
