# root-removal-progress

Two settings-screen truths: removal shows live progress, and the
Libraries summary says what sensei holds instead of what it will do.

## Removal progress events

**WHEN** a prune starts (per-repository prune or root removal
decision), **THEN** senseid broadcasts a `watch_root` `Update`
event keyed by the root id with `{"phase":"pruning","path":…}`.
**WHEN** the prune commits, **THEN** a terminal event for the same
key carries `{"phase":"pruned","pruned":{…counts}}` with
`done=true`. **WHEN** the prune fails, **THEN** the terminal event
carries the error and the HTTP 500 still returns. The prune stays
one transaction — events bracket it, they do not subdivide it.

**WHEN** the app's `RootRemoval` controller has a subscription,
**THEN** a `pruning` event sets `removing` (the screen shows live
"Removing…" state) and the terminal event clears it; the awaited
HTTP response remains the source of the final message/failure.
**WHEN** no subscription is injected, **THEN** behaviour is today's
exactly (local `busy` only).

## Libraries summary

**WHEN** the Libraries screen lists detected libraries, **THEN**
the heading reads "Detected" and the summary chip reports held
totals from the payload — pages, skills, agents (zero segments
omitted; all-zero reads "nothing held yet"). The phrases "will
wrap" and "will be wrapped" do not appear.
