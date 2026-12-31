# sync-workspace-identity

A GitHub team is a workspace identity: connecting a team creates
or matches a workspace holding the team's repos, clones what is
missing under a user-chosen watch root, binds the workspace to the
user's dojo membership, and syncs it — graph push for the
repository's locally tracked branches (seeded default branch and
`develop`), forge mirror pull, metrics. Local
workspaces whose remote owners match a membership's orgs are
offered the same binding. Folder structure proposes groupings but
user-confirmed membership (app UI, merges, or a dojo suggestion
backed by a GitHub team) is authoritative. Issue bodies stay
fully pulled as today.
