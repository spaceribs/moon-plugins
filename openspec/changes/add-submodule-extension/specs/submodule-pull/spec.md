# Spec Delta

## Purpose

Checks out the git submodules a project needs just before its moon tasks run, so a fresh clone works without pulling every submodule, and without disturbing work in submodules that are already checked out.

## ADDED Requirements

### Requirement: Missing submodules are pulled when a project is synced
When moon syncs a project, the extension SHALL check out, at the commit the parent repo records, each submodule that holds the project's source and isn't checked out. It SHALL do so before the project's tasks run, and SHALL NOT pull submodules of projects that aren't synced.

#### Scenario: Running a task on a fresh clone
- **WHEN** project `foo` has source `libs/foo`, a submodule that isn't checked out, and the user runs `moon run foo:build`
- **THEN** `libs/foo` is checked out at the recorded commit, and `foo:build` runs with its files present

#### Scenario: Other submodules stay untouched
- **WHEN** the workspace also has project `bar` in submodule `libs/bar`, which `foo` doesn't depend on
- **THEN** `moon run foo:build` leaves `libs/bar` not checked out

#### Scenario: Depending on a project in a submodule
- **WHEN** `app`, in the parent repo, has `dependsOn: [foo]` and the user runs `moon run app:build`
- **THEN** `libs/foo` is checked out before `app:build` runs

### Requirement: A project's submodules are those containing or inside its source
A submodule SHALL count as holding a project's source when its path contains, equals, or is inside the project's source. The root project (source `.`) SHALL NOT cause any submodule to be pulled.

#### Scenario: Submodule inside a project
- **WHEN** project `app` has source `app` and `app/vendor/sdk` is a submodule that isn't checked out
- **THEN** running a task in `app` checks out `app/vendor/sdk`

#### Scenario: Similar path prefix
- **WHEN** project `foo` has source `libs/foo` and `libs/foo-extra` is a submodule
- **THEN** running a task in `foo` doesn't pull `libs/foo-extra`

#### Scenario: Root project
- **WHEN** the workspace has a root project and the user runs one of its tasks
- **THEN** no submodule is pulled

#### Scenario: moon workspace below the repository root
- **WHEN** the moon workspace is in `web/`, below the root of the git repository, and `foo`'s source is the submodule `web/libs/foo`
- **THEN** running `foo:build` checks out `web/libs/foo`

### Requirement: Checked-out submodules are left alone by default
By default, the extension SHALL NOT change a submodule that's already checked out. When its commit differs from the one the parent repo records, the extension SHALL print a warning that names the submodule and the command that updates it.

#### Scenario: Working on a branch
- **WHEN** a developer has a branch with their own commits checked out in `libs/foo` and runs `moon run foo:build`
- **THEN** the branch stays checked out, the task runs against it, and a warning says `libs/foo` isn't at the recorded commit

#### Scenario: Up to date
- **WHEN** `libs/foo` is checked out at the recorded commit
- **THEN** nothing is fetched, no warning is printed, and the task runs

### Requirement: Outdated submodules can be updated without losing work
With `updateOutdated: true`, the extension SHALL move a checked-out submodule to the recorded commit only when it has no uncommitted or untracked files, no branch is checked out, and its current commit is on a remote-tracking branch. Otherwise it SHALL leave the submodule as it is and warn with the reason.

#### Scenario: Parent repo moved to a newer commit
- **WHEN** `updateOutdated` is on, `libs/foo` is a clean detached checkout of a published commit, and the parent repo now records a newer one
- **THEN** running `foo:build` checks out the newer commit first

#### Scenario: Uncommitted changes
- **WHEN** `updateOutdated` is on and `libs/foo` has a modified or untracked file
- **THEN** the submodule isn't changed, the task runs, and a warning says why it wasn't updated

#### Scenario: Unpublished commit
- **WHEN** `updateOutdated` is on and `libs/foo` is detached at a commit that's on no remote-tracking branch
- **THEN** the submodule isn't changed, and a warning says why

### Requirement: A failed pull stops the project's tasks
When a submodule can't be checked out, the extension SHALL fail the project's sync with an error that names the submodule and includes git's output, and the project's tasks SHALL NOT run.

#### Scenario: Unreachable remote
- **WHEN** `libs/foo` isn't checked out and its remote can't be reached
- **THEN** `moon run foo:build` fails with an error naming `libs/foo` and git's message, and `foo:build` doesn't run

#### Scenario: git isn't installed
- **WHEN** `git` isn't on `PATH` and the workspace has a `.gitmodules` file
- **THEN** the error says that the extension needs git

### Requirement: Workspaces without submodules are unaffected
When there's no git repository or no `.gitmodules` file, such as in a container image build that copies only sources, the extension SHALL do nothing.

#### Scenario: Building in an image without .git
- **WHEN** a task runs in a copy of the workspace that has no `.git`
- **THEN** the task runs, with no error or warning from the extension

### Requirement: Pulls are partial clones by default
The extension SHALL pull submodules with git's `blob:none` filter by default. The `filter` setting SHALL replace the filter, and `filter: null` SHALL make full clones.

#### Scenario: Default filter
- **WHEN** `libs/foo` is pulled with no `filter` setting
- **THEN** the submodule is a partial clone with filter `blob:none`

#### Scenario: Full clone
- **WHEN** `filter` is `null`
- **THEN** the pulled submodule has its full history and file contents

### Requirement: Scalar registration is opt-in
With `scalar: true`, the extension SHALL register each submodule it pulls with Scalar. By default, and whenever `CI` is set, it SHALL NOT run Scalar. A missing or failing Scalar SHALL only cause a warning.

#### Scenario: Enabled
- **WHEN** `scalar` is on, outside CI, and `libs/foo` is pulled
- **THEN** `scalar list` includes `libs/foo`

#### Scenario: Default
- **WHEN** `scalar` isn't set and `libs/foo` is pulled
- **THEN** the user's global git config doesn't change

#### Scenario: Scalar isn't installed
- **WHEN** `scalar` is on but the command isn't on `PATH`
- **THEN** a warning says so, and the task still runs

### Requirement: Unsafe hashing is reported
When the extension pulls or updates a submodule and can't confirm from the workspace config file that `hasher.walkStrategy` is `glob`, it SHALL warn that moon may return wrong cached results and name the setting that fixes it. `hashWarning: false` SHALL turn the warning off.

#### Scenario: Default walk strategy
- **WHEN** `.moon/workspace.yml` doesn't set `hasher.walkStrategy` and `libs/foo` is pulled
- **THEN** a warning names `hasher.walkStrategy: glob`

#### Scenario: Recommended setup
- **WHEN** `hasher.walkStrategy` is `glob` in `.moon/workspace.yml`
- **THEN** no hashing warning is printed

#### Scenario: Set somewhere the extension can't read
- **WHEN** the setting comes from an extended config, and `hashWarning` is `false`
- **THEN** no hashing warning is printed
