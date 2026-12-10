# wizard-windows

How the setup wizard and secondary windows keep their layout on every platform.

## Banner space

**WHEN** the daemon health banner is showing at 1366×768, **THEN** on the setup wizard the footer's Next button (`[data-component="stage-nav"] [data-action="next"]`) and the rail (`[data-testid="rail"]`) end at or above 768, and on the health page (held at `/health?auto=false`) the page's scroll container bottom is ≤ 768 (`html, body` is `overflow: hidden`, so document `scrollHeight` is vacuous); the banner takes its height from the content area rather than pushing content below the fold.

## Workspace window

**WHEN** a workspace window opens on Linux (or any platform), **THEN** it renders the workspace screen at `/workspace/{id}` — the `(workspace)` route with its sidebar — not the Observatory Workspaces list (`data-screen="workspaces"`), and not a duplicate of the main window.

## Shortcut hint

**WHEN** the Workspaces hero hint renders, **THEN** it reads `⌘K to jump` on macOS and `Ctrl+K to jump` on Linux and Windows (per `healthState.platform`).
