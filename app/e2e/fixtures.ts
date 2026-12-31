import { createTauriTest, type TauriFixtures } from '@srsholmes/tauri-playwright';

/** The page a test's `tauriPage` fixture hands out — what a helper takes. */
export type TauriPageLike = TauriFixtures['tauriPage'];

export const { test, expect } = createTauriTest({
  // Empty, not 'tauri://localhost': with a devUrl set the fixture reloads the
  // webview (window.location.href) and waits 30s for ready+__PW_ACTIVE__ —
  // a full reload restarts the boot health gate, which now takes longer than
  // that to settle, so fixture setup times out before any test runs. In
  // socket mode the app is already mounted; every spec navigates explicitly.
  devUrl: '',
  mcpSocket: '/tmp/tauri-playwright.sock',
});
