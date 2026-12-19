# Checkpoint (current)

**Slice:** #19 production verify (backlog wave 0) — DONE, issue
closed with evidence. Sync-workspace-identity phases 1+2 also done.
**State:** daemon signed via scripts/codesign-local.sh with
Developer ID Application: Sensei HQ LLC (identifier
dev.sensei.senseid); Seneca identity deleted from keychain.
Keychain item com.sensei.supabase/credentials.jerrythomas now
trusts that signature persistently (Always Allow). dojo_sync tick
2026-12-18 18:14 -06: last_ok=true; sync_state marks advanced
(128 synced / 206 skipped / 2 error / 1 partial).

**Done:** production sign-in→sync proof (#301) + metrics push
observed landed (#240); #184 producer already shipped (v0.29.8).
#19 closed on GitHub. Future daemon swaps: sign with
scripts/codesign-local.sh (defaults to Sensei HQ now that Seneca
is gone) — never ad-hoc `-s -`, which breaks keychain ACL.

**Remaining / open:**
- `/v1/you/suggestions` server handler in the dojo repo
  (`dojo/src/lib/server/repositories.ts` sibling; not cloned here).
  Detection SQL ships in core; daemon fetch logs-miss until then.
- Live private-clone check (SSH keys) still deferred.
- Backlog wave 0 next: #274 (core-side close-outs) per backlog.

**Next command:** backlog wave 0 — #274 triage in sensei-core docs.

**Known-broken (pre-existing, not this slice):** forge_mirror
pull errors; `GET /api/index/doctor` hangs; SDLC signals panic
at `signals.rs:513`; dojo_outbox 1 row held since 2026-08-29
(memory batch, unrelated to metrics sync).
