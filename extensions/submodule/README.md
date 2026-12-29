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

   Use [`inheritedBy`](https://moonrepo.dev/docs/config/tasks#inheritedby) to give projects different tasks, or keep each project's `moon.yml` in the parent repo with [the layout below](#recommended-layout).

4. In a fresh clone, run a task. Its submodule is pulled first:

   ```
   $ moon run foo:build
   Pulling submodule libs/foo
   ▮▮▮▮ foo:build
   ```

## Recommended layout

Put the submodule inside the project's folder, instead of making it the project's folder:

```
libs/foo/moon.yml    in the parent repo
libs/foo/src/        the submodule
```

Each project can then define its own tasks in its `moon.yml`, and moon always finds the project, even in a fresh clone. Tasks run in `libs/foo`, so their commands and inputs start with `src/`.

It also works in a sparse checkout of the parent repo. Include every project's folder, and `.moon`:

```sh
git sparse-checkout set --cone .moon libs/foo libs/bar
```

That adds each project's own files, but not its submodule, which is pulled when a task needs it.

## How it works

moon syncs a project, and the projects it depends on, before running its tasks. The extension pulls in that step. A submodule belongs to a project when it's the project's folder, contains it, or is inside it. The root project (`.`) contains every submodule, so it never pulls any.

- **Missing submodules** are checked out at the commit the parent repo records, even if they're configured with `update = none`. Submodules nested inside them aren't.
- **Interrupted checkouts** are finished. If one left files behind, the run fails instead of overwriting them: delete the submodule's folder and run it again.
- **If a pull fails**, or leaves the submodule without files, the run fails with an error and the project's tasks don't run.
- **Credentials** must come from your git config or the environment moon runs in. A task's `env` and `envFile` don't apply, because the pull runs before any task. git never waits for a password over HTTPS, so set up a credential helper or SSH.
- **Without a git repository** or a `.gitmodules` file, such as in an image build, the extension does nothing.

### Submodules at another commit

When a submodule is checked out at another commit than the recorded one, for example because you're working in it or pulled the parent repo, the task runs on what's there and a warning says so.

With `updateOutdated: true`, the extension checks out the recorded commit instead, but only when that can't lose or displace work:

- the submodule has no uncommitted changes or untracked files
- no branch is checked out in it
- its current commit is on a remote branch

Otherwise it's left alone, and the warning says why.

### Scalar's settings

[Scalar](https://git-scm.com/docs/scalar) speeds up git in large repositories. With `scalar: true`, the extension applies the settings that make most of the difference to each submodule it pulls:

- `core.untrackedCache`, and `core.fsmonitor` where your git supports it, so `git status` doesn't check every file
- version 4 of git's index, which is smaller

It only changes the submodule's own git config. Scalar doesn't need to be installed, your global git config stays as it is, and no maintenance is scheduled. For background maintenance too, run `scalar register` in the submodule yourself.

It's off by default, and never applies when `CI` is set. With the file monitor, git runs one background process **per submodule** on macOS and Windows, which adds up with many submodules.

## Affected tasks in CI

`moon ci` and `moon run --affected` decide what changed before the extension runs, and skip submodules that aren't checked out without an error. Checking out every submodule fixes that, but the parent repo already knows which ones changed. [`init-changed-submodules.sh`](./scripts/init-changed-submodules.sh) checks out only those, and the extension pulls whatever else the affected tasks need.

Copy it into your repository, and run it before moon. For a pull request on GitHub Actions:

```yaml
- uses: actions/checkout@v7
  with:
    fetch-depth: 0 # the parent repo's full history
- run: sh scripts/init-changed-submodules.sh "${{ github.event.pull_request.base.sha }}"
- run: moon ci
```

It checks out every submodule, and says why, when it can't compare with the base commit or a shared path changed. Shared paths are `.moon` and `.gitmodules` by default. Set `SHARED_PATHS` to add others that affect every project, such as a root lockfile (`SHARED_PATHS=".moon .gitmodules pnpm-lock.yaml"`). If a fetch fails, the script fails.

## Limitations

- **Affected runs need changed submodules checked out first.** See [Affected tasks in CI](#affected-tasks-in-ci).
- **Dependencies are installed one run late.** moon doesn't wait for the pull before it decides what to install. For a submodule with its own `package.json` (or similar) and lockfile, the run that pulls it doesn't install its dependencies, and the next run does. Run `moon sync` first to avoid that: it pulls every project's submodules.
- **Project folders must exist.** git creates an empty folder for each submodule in a normal clone. A project deeper inside a submodule (`libs/foo/packages/a`) doesn't have one, and neither do submodules left out by a sparse checkout, which `scalar clone` sets up. moon then fails with "No project exists at source path". The [recommended layout](#recommended-layout) avoids this.
- **Project syncing must be on.** The extension does nothing with `pipeline.syncProjects: false` or `MOON_SKIP_SYNC_PROJECT`.

## Configuration

Settings go next to `plugin` in `.moon/extensions.yml`.

| Setting | Default | Description |
| --- | --- | --- |
| `updateOutdated` | `false` | Check out the recorded commit in submodules at another one, when [that can't lose work](#submodules-at-another-commit). |
| `filter` | `"blob:none"` | [Partial clone filter](https://git-scm.com/docs/git-clone#Documentation/git-clone.txt---filterfilter-spec) for pulls: `blob:none`, `blob:limit=<size>`, or `null` for full clones, for working offline. Others are rejected: moon needs the full history to find what's affected. It's a request: servers that don't support filters send everything. |
| `scalar` | `false` | Apply [Scalar's main settings](#scalars-settings) to pulled submodules, except in CI. |
| `hashWarning` | `true` | Warn after a pull when `hasher.walkStrategy` isn't `glob`. The extension only sees the setting in the workspace's own YAML config, so turn this off if it's set elsewhere, such as through `extends`. |
