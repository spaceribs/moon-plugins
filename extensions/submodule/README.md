# Submodule extension

A moon extension for workspaces whose projects live in [git submodules](https://git-scm.com/book/en/v2/Git-Tools-Submodules). It checks out the submodules a task needs just before the task runs, so a fresh clone works without pulling every submodule.

- **Only what's needed.** `moon run foo:build` pulls the submodules that hold `foo`'s source, and those of the projects `foo` depends on.
- **Your work is left alone.** A submodule that's already checked out isn't changed. You get a warning when it isn't at the commit the parent repo records.
- **Small downloads.** Pulls are partial clones: old file contents are downloaded only when git needs them.

## Requirements

- **moon** 2.6 or newer, but not moon 3, whose plugin API is incompatible. Developed and tested with 2.6.2.
- **git** 2.36 or newer on your `PATH` (older versions work with `filter: null`).
- **Tasks defined in the parent repo.** moon reads a submodule's own `moon.yml` before the extension can pull it, so tasks defined there fail with "Unknown task" on a fresh clone.

## Quick start

1. Add the extension:

   ```yaml
   # .moon/extensions.yml
   submodule:
     plugin: "github://spaceribs/moon-plugins/submodule_extension"
   ```

2. Add your submodules as projects, and make moon find input files itself instead of asking git:

   ```yaml
   # .moon/workspace.yml
   projects:
     - "libs/*"

   hasher:
     walkStrategy: "glob"
   ```

   > **`walkStrategy: "glob"` matters.** By default, moon asks git for a task's files, using a list of submodules it makes when it starts. A submodule pulled after that is hashed without its files, so moon can restore the cached output of a different commit. With a remote cache, that can reach other people too.

3. Define the projects' tasks in the parent repo, for example for every project:

   ```yaml
   # .moon/tasks/all.yml
   tasks:
     build:
       command: "make build"
       toolchains: "system"
   ```

   Use [`inheritedBy`](https://moonrepo.dev/docs/config/tasks#inheritedby) to give projects different tasks.

4. In a fresh clone, run a task. Its submodule is pulled first:

   ```
   $ moon run foo:build
   Pulling submodule libs/foo
   ▮▮▮▮ foo:build
   ```

## How it works

moon syncs a project, and the projects it depends on, before running its tasks. The extension pulls in that step. A submodule belongs to a project when it's the project's folder, contains it, or is inside it. The root project (`.`) contains every submodule, so it never pulls any.

- **Missing submodules** are checked out at the commit the parent repo records, even if they're configured with `update = none`. Submodules nested inside them aren't.
- **If a pull fails**, the run fails with git's error, and the project's tasks don't run. git never waits for credentials over HTTPS, so set up a credential helper or SSH.
- **Without a git repository** or a `.gitmodules` file, such as in an image build, the extension does nothing.

### Submodules at another commit

When a submodule is checked out at another commit than the recorded one, for example because you're working in it or pulled the parent repo, the task runs on what's there and a warning says so.

With `updateOutdated: true`, the extension checks out the recorded commit instead, but only when that can't lose or displace work:

- the submodule has no uncommitted changes or untracked files
- no branch is checked out in it
- its current commit is on a remote branch

Otherwise it's left alone, and the warning says why.

### Scalar

[Scalar](https://git-scm.com/docs/scalar) speeds up git in large repositories, with tuned settings and background maintenance. With `scalar: true`, the extension runs `scalar register` on each submodule it pulls. It's worth trying for large submodules you work in every day.

It's off by default because it reaches beyond the workspace: it adds the submodule to your global git config, and schedules maintenance jobs on your machine. It never runs when `CI` is set. If Scalar is missing or fails, you get a warning and the task still runs.

## Limitations

- **CI that runs affected tasks** (`moon ci`, `moon run --affected`) must check submodules out first, for example with `submodules: true` in `actions/checkout`. moon decides what's affected before the extension runs, and doesn't notice changes to submodules that aren't checked out: it skips their tasks without an error.
- **Dependencies are installed one run late.** moon doesn't wait for the pull before it decides what to install. For a submodule with its own `package.json` (or similar) and lockfile, the run that pulls it doesn't install its dependencies, and the next run does. Run `moon sync` first to avoid that: it pulls every project's submodules.
- **Project folders must exist.** git creates an empty folder for each submodule in a normal clone. A project deeper inside a submodule (`libs/foo/packages/a`) doesn't have one, and neither do submodules left out by a sparse checkout, which `scalar clone` sets up. moon then fails with "No project exists at source path".
- **Project syncing must be on.** The extension does nothing with `pipeline.syncProjects: false` or `MOON_SKIP_SYNC_PROJECT`.

## Configuration

Settings go next to `plugin` in `.moon/extensions.yml`.

| Setting | Default | Description |
| --- | --- | --- |
| `updateOutdated` | `false` | Check out the recorded commit in submodules at another one, when [that can't lose work](#submodules-at-another-commit). |
| `filter` | `"blob:none"` | [Partial clone filter](https://git-scm.com/docs/git-clone#Documentation/git-clone.txt---filterfilter-spec) for pulls. `null` makes full clones, for working offline. |
| `scalar` | `false` | [Register](#scalar) pulled submodules with Scalar, except in CI. |
| `hashWarning` | `true` | Warn after a pull when `hasher.walkStrategy` isn't `glob`. The extension only sees the setting in the workspace's own YAML config, so turn this off if it's set elsewhere, such as through `extends`. |
