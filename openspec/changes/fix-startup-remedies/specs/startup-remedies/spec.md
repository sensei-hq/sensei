# Spec Delta

## Purpose

Install-time and local-development failures must name the step that failed and the remedy for that step, so users fix passwords, deploy errors, daemon state, and lockfiles instead of chasing the wrong component.

## ADDED Requirements

### Requirement: Database health tests the daemon's host login

After the credentials and existence checks pass, the database check SHALL verify the daemon's host login (TCP, configured port, environment credentials) and SHALL fail naming Postgres's error; a password-auth failure SHALL be reported with the password-reset remedy, never as ready.

#### Scenario: Password mismatch reports the reset remedy

- **WHEN** the host login fails with `password authentication failed for user "sensei"`
- **THEN** the database component reports failed with a remedy that explains the password is fixed at volume creation and gives an `ALTER ROLE` command through the trusted path

#### Scenario: Other login failures report raw

- **WHEN** the host login fails for any non-auth reason
- **THEN** the component reports failed with Postgres's error and no reset remedy

### Requirement: Setup remedies follow the failing step

`db_failed_remedy` SHALL show the failing step's error first, SHALL never suggest a host `createdb` on Windows, and SHALL point deploy-step failures (the only step that connects from the host) at the host login rather than at database creation.

#### Scenario: Windows remedy has no host createdb

- **WHEN** database setup fails on Windows with any non-missing-binary error
- **THEN** the remedy's script does not invoke `createdb` and its message names the failing step's error

#### Scenario: Deploy failure points at host login

- **WHEN** the failing error is the schema deploy's
- **THEN** the remedy names the host login check and does not ask the user to create the database

### Requirement: Doctor prints the degraded message

On a non-success status, the watchdog section SHALL read the response body; when it carries the degraded payload (`reason: "db_unavailable"`), it SHALL print the daemon `message`; otherwise it SHALL print the status and the body.

#### Scenario: Degraded payload prints the message

- **WHEN** the daemon answers 503 with `{"reason":"db_unavailable","message":"..."}`
- **THEN** the watchdog section prints the `message` text, not the bare status

#### Scenario: Other bodies print status plus body

- **WHEN** the daemon answers a non-success status whose body is not the degraded payload
- **THEN** the section prints the status and the body

### Requirement: Staged lockfiles cannot lose the core sources

A staged `Cargo.lock` that carries a `sensei-*` package without a `source = "git+…"` line, or any `[[patch.unused]]` entry, SHALL fail the pre-commit check naming the file.

#### Scenario: Source-less core entry blocks the commit

- **WHEN** a staged `Cargo.lock` has a `sensei-core` package with no `source =` line
- **THEN** the check exits non-zero and names the file

#### Scenario: Patch-unused stub blocks the commit

- **WHEN** a staged `Cargo.lock` contains `[[patch.unused]]`
- **THEN** the check exits non-zero and names the file
