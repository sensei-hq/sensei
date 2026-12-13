# Proposal: leftovers-closeout (sensei #47)

## Why

#123 left two remainders: (1) no WebKit browser project in the e2e
config; (2) deleting the local B4 reviewer copies (user's call —
approved 2026-12-13).

## What

Audit both halves against current code and disposition each with
evidence. Expected outcomes, recorded in design.md:

- WebKit: not-applicable — the harness is Tauri-socket mode; a
  Playwright WebKit browser project would run a web build the
  harness deliberately does not produce, while WKWebView is already
  exercised through the tauri and cold modes.
- B4 copies: premise dissolved — no local copies of the ported
  catalog reviewers exist in any agents directory; the repo-local
  agents are distinct, referenced and live, and are retained.
