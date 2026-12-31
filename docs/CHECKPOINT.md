# Checkpoint (current)

**Slice:** release v0.30.0 signing secrets repaired; org branch
protection applied to public repos; local .env renamed to GitHub
secret names. (#19/2.3 state carried below.)

**Done:**
- Org `APPLE_CERTIFICATE_PASSWORD` := local P12_PASSWORD (the
  17.9KB blob pair; proven by local keychain import). Root .env
  keys renamed: APPLE_CERTIFICATE_BASE64→APPLE_CERTIFICATE,
  P12_PASSWORD→APPLE_CERTIFICATE_PASSWORD, legacy pair→*_LEGACY.
- Org `APPLE_API_KEY_P8` := unescaped real PEM (env stored literal
  \n escapes → notarytool invalidPEMDocument). Pairing proven by
  read-only `notarytool history` rc=0; BASE64 key is an older
  generation (401). Scripts hardened to printf %b (sensei
  2ce8776ef on develop).
- Run 51097315077 (tag v0.30.0) re-run after secret fixes; watch
  for completion.
- Branch protection: 19 public repos main (+booksmith develop),
  force-push/deletion off, admin bypass kept, required checks =
  latest main CI contexts. 14 private repos blocked by plan
  (403 Pro/Team) — user accepted, revisit if made public.

**Remaining / open:**
- `/v1/you/suggestions` handler in dojo repo (not cloned here).
- Live private-clone check (SSH) deferred.
- Backlog wave 0 next: #274 (core-side close-outs).
- Gateway requires 29 checks from one matrix run — prune if
  path-filtered PRs block routinely. .env holds two API-key
  generations; _ID/_BASE64 set is stale.

**Next command:** `gh run view 51097315077 --repo sensei-hq/sensei`
until the release attempt completes; then backlog #274.

**Known-broken (pre-existing):** forge_mirror pull errors;
`GET /api/index/doctor` hangs; SDLC panic `signals.rs:513`;
dojo_outbox 1 row held since 2026-08-29.
