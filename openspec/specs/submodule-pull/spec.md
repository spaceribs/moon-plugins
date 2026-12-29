# submodule-pull Specification

## Purpose
Checks out the git submodules a project needs just before its moon tasks run, so a fresh clone works without pulling every submodule, and without disturbing work in submodules that are already checked out.

## Requirements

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

#### Scenario: Project config in the parent repo
- **WHEN** `libs/foo/moon.yml` is in the parent repo and `libs/foo/src` is a submodule that isn't checked out
- **THEN** `moon run foo:build`, a task defined in that `moon.yml`, runs with `libs/foo/src` checked out

#### Scenario: Outside the parent's sparse checkout
- **WHEN** the parent repo is a sparse checkout, `foo`'s folder is included, and the submodule holding its source is outside the sparse patterns
- **THEN** the submodule is checked out as usual

### Requirement: Unfinished checkouts are finished without overwriting files
A submodule whose checkout was interrupted (no commit in `HEAD`, or an empty index) SHALL count as missing when its folder holds only `.git`. If the folder has other files, the sync SHALL fail and leave them alone. A submodule that was checked out but whose files are all gone SHALL get them back from its index, without changing its commit or branch.

#### Scenario: Interrupted before any files were written
- **WHEN** `libs/foo` holds only `.git`, and has no commit in `HEAD` or no index
- **THEN** running `foo:build` checks out the recorded commit first

#### Scenario: Interrupted with some files written
- **WHEN** `libs/foo` has no index but does have files
- **THEN** the sync fails with an error that names `libs/foo` and says how to start over, and the files aren't changed

#### Scenario: Files deleted on a branch
- **WHEN** a branch is checked out in `libs/foo` and every file was deleted from the folder
- **THEN** the files are restored, and the branch and its commit stay checked out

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

#### Scenario: git succeeds without checking out the source
- **WHEN** `git submodule update` succeeds, but `libs/foo` isn't at the recorded commit or has no files besides `.git`
- **THEN** the sync fails with an error naming `libs/foo`, and `foo:build` doesn't run

#### Scenario: Credentials only in a task's environment
- **WHEN** a private submodule's credentials are only in a task's `env` or `envFile`
- **THEN** the pull fails without prompting, and the error says that credentials must come from git config or moon's own environment

#### Scenario: git isn't installed
- **WHEN** `git` isn't on `PATH` and the workspace has a `.gitmodules` file
- **THEN** the error says that the extension needs git

### Requirement: Workspaces without submodules are unaffected
When there's no git repository or no `.gitmodules` file, such as in a container image build that copies only sources, the extension SHALL do nothing.

#### Scenario: Building in an image without .git
- **WHEN** a task runs in a copy of the workspace that has no `.git`
- **THEN** the task runs, with no error or warning from the extension

### Requirement: Pulls are partial clones by default
The extension SHALL pull submodules with git's `blob:none` filter by default. The `filter` setting SHALL accept `blob:none`, `blob:limit=<size>`, or `null` for full clones. Other filters SHALL be rejected, because they drop trees or commits that moon needs to find affected projects.

#### Scenario: Default filter
- **WHEN** `libs/foo` is pulled with no `filter` setting
- **THEN** the submodule is a partial clone with filter `blob:none`

#### Scenario: Full clone
- **WHEN** `filter` is `null`
- **THEN** the pulled submodule has its full history and file contents

#### Scenario: Filter that drops trees
- **WHEN** `filter` is `tree:0`
- **THEN** the sync fails with an error that lists the supported filters, and nothing is pulled

### Requirement: Scalar's settings are opt-in and local
With `scalar: true`, the extension SHALL tune each submodule it pulls with Scalar's untracked cache, index version 4, and, where git supports it, file monitor settings, in the submodule's own git config. It SHALL NOT need Scalar, change global git config, or schedule maintenance. By default, and whenever `CI` is set, it SHALL NOT tune anything. A failure SHALL only cause a warning.

#### Scenario: Enabled
- **WHEN** `scalar` is on, outside CI, and `libs/foo` is pulled
- **THEN** the settings are in `libs/foo`'s own config, and the user's global git config and maintenance schedule are unchanged

#### Scenario: Default or CI
- **WHEN** `scalar` isn't set, or `CI` is set, and `libs/foo` is pulled
- **THEN** none of the settings are in `libs/foo`'s config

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

### Requirement: A script prepares fresh clones for affected runs
The extension SHALL come with a script for CI that checks out only the submodules added or moved between two commits, with full history. It SHALL check out every submodule, and say why, when the commits can't be compared or a shared path changed. A failed fetch SHALL fail the script.

#### Scenario: One submodule moved
- **WHEN** a fresh clone's last commit moved `libs/foo`, and the script runs for that commit
- **THEN** only `libs/foo` is checked out, and `moon ci` then runs `foo`'s affected tasks

#### Scenario: Unknown base
- **WHEN** the base commit isn't in the clone
- **THEN** every submodule is checked out, and the reason is printed

#### Scenario: Shared path changed
- **WHEN** a file in `.moon/` changed between the commits
- **THEN** every submodule is checked out, and the reason is printed

#### Scenario: Fetch fails
- **WHEN** a moved submodule's remote can't be reached
- **THEN** the script fails, and doesn't check out the others instead
