# builds-volume

Build output lives on an isolated volume behind per-workspace
symlinks, so build churn never reaches watchers of the working tree.
senseid discovers the arrangement from disk, reports linked state
and reclaimable space, links new workspaces on registration, detects
and repairs accidental unlinks, and reclaims stale caches under a
keep-days policy — never deleting tracked content or anything a
toolchain requires to be a real directory.
