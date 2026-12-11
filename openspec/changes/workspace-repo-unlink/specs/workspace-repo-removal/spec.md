# workspace-repo-removal

Removing one repository from one workspace through the daemon API:
`DELETE /api/workspaces/{id}/repos/{repo_id}`, where `{repo_id}` is the
repository folder's NAME (the same addressing the add endpoint uses; a
folder UUID is not accepted and yields 404, and same-named roots resolve
to one arbitrary row — root names must be unique).

## Successful removal

**WHEN** the workspace exists, the named folder carries a repository, and
that repository is a member of the workspace, **THEN** the
`(workspace, repository)` row in `sensei.repositories_in_workspaces` is
deleted and the response is `200 {"ok": true}`. No other membership of the
repository, and no other workspace, is affected.

## Targeting

**WHEN** the delete names workspace W2 but the repository is only a member
of W1, **THEN** the response is `404` and the W1 membership remains. The
`{id}` path segment is authoritative — removal never falls back to "the
repository's workspace, whichever it is".

## Not found

**WHEN** the workspace id does not resolve (name or UUID form), the repo
name is unknown, the folder carries no repository, or the membership does
not exist (including a repeat delete after a successful one), **THEN**
the response is `404` and nothing changes.

## No side writes

**WHEN** a removal runs, **THEN** `sensei.folders.props` is unchanged —
membership lives only in the junction; the handler performs no
compensating props update and adds no `workspace_id` key.
