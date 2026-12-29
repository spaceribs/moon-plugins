# Design

## Context

See proposal.md for the motivation. These findings shaped the approach. They come from a throwaway extension run against real moon 2.6.2, with 2.6.9 where noted:

| Finding | Consequence |
| --- | --- |
| `sync_project` runs before the project's tasks, for the project and its `dependsOn` projects only. | It's the hook to pull in. |
| With tasks in the submodule's `moon.yml`, the first run fails with "Unknown task", whichever hook pulls. Pulling in `register_extension` also left a stale cached graph that failed the second run. | Tasks must be in the parent repo. |
| moon lists checked-out submodules once at startup. With the default `walkStrategy: vcs` and glob inputs, a submodule pulled during the run is hashed without its files. Two different commits then got the same hash, and the older output was restored for the newer commit (2.6.2 and 2.6.9). `walkStrategy: glob` hashed both correctly. | `glob` is required setup. |
| `--affected` on a fresh clone reported "No tasks affected" for a bumped submodule. With submodules checked out, it ran. | Affected CI has to check out first. |
| `exec_command` returns a failing exit code instead of an error, and the task ran anyway. | The extension must check the code and fail. |
| `git submodule update` moved a clean `wip` branch checkout to a detached commit. | Never run it on an existing checkout without checking first. |
| Six submodules in one run, and two moon processes at once, had no lock errors. moon calls a plugin one at a time, so pulls in one run don't overlap. | No locking of our own, but each call must be cheap. |
| git sets `GIT_DIR` and similar variables in hooks, where moon may run tasks. They redirect every git command to the parent repo. | Remove them from the commands the extension runs. |
| A submodule with its own `package.json` was pulled in the first run, but `npm install` only ran in the second. Running `moon sync` first avoided it. | Documented as a limitation. |

## Goals / Non-Goals

**Goals:** no work lost in existing checkouts, almost no cost when everything is checked out, and decisions in pure functions that are tested natively.

**Non-Goals:** a `moon ext submodule` command (`git submodule update --init` already covers CI), nested submodules inside a pulled one, and fixing moon's hashing.

## Decisions

**An extension, not a toolchain.** moon calls an extension's `sync_project` for every project. A toolchain's is only called for projects that enable it. A toolchain would add `hash_task_contents`, which could put the submodule's commit in the hash and avoid the `walkStrategy` requirement, but every task would have to list that toolchain, and one that didn't would silently get wrong cache hits.

**Pull in `sync_project`, not `extend_project_graph` or `sync_workspace`.** Those run without knowing which projects are needed, so they would pull everything. `extend_project_graph` is also skipped when moon's graph is cached.

**Use git for state.** Paths come from `git config -f .gitmodules --get-regexp '\.path$'`, the recorded commit from `git ls-files -s`, and the workspace's place in the repository from `git rev-parse --show-prefix`. A submodule is missing when its folder has no `.git`. The missing check needs no fetch. Pulling runs `git submodule update --init [--filter=<filter>] -- <path>` with `GIT_TERMINAL_PROMPT=0`, so a missing credential fails instead of hanging.

**Outdated submodules warn by default.** Updating by default is closer to "always up to date", but it can detach a developer's branch. `updateOutdated` is opt-in, and its three checks (clean, detached, published) cover the ways work could be lost.

**Remember state for the length of a run.** The repository's location and submodules are read once and kept in plugin variables, so projects outside submodules cost no git processes. Each submodule is handled, and warned about, once per run.

**Override `update = none`.** `--checkout` also overrides `merge`, `rebase`, and custom update commands. The project's tasks need the recorded commit, and skipping the pull would let them run on an empty folder.

**Report no changed files.** In CI, moon marks a sync that returns changed files as invalid. A pull doesn't change the parent repo, so `changed_files` stays empty.

**Best-effort check of `walkStrategy`.** Plugins can't read moon's resolved workspace config. The extension reads the YAML workspace config file (`.moon/` or `.config/moon/`), and only when it pulls. Anything else (another format, `extends`) counts as unconfirmed and warns, with `hashWarning: false` to silence it. Failing instead was considered, but would block valid setups it can't read.

**Guard commands before running them.** Running a missing command aborts the plugin call uncatchably, so `git` and `scalar` are looked up with `command_exists` first.

**Layout.** `extensions/submodule`, crate `submodule_extension`, following the Tilt extension: decisions (path matching, state, parsing git output) in modules that compile natively, and WASM entry points behind the `wasm` feature.

## Risks / Trade-offs

- [Wrong cached results if the hashing warning is ignored, possibly shared through a remote cache] → The README puts `walkStrategy: glob` in the quick start, and the warning appears on every pull without it.
- [moon's "Install dependencies" action doesn't wait for "Sync project", so a submodule with its own manifest isn't installed on the run that pulls it] → Documented, with `moon sync` as the way around it.
- [Projects whose folder doesn't exist fail before any hook, such as a project below a submodule's root, or sparse checkouts from `scalar clone`] → Documented. A normal clone creates the submodule's own folder, so projects at its root work, including through globs like `libs/*`.
- [Setting `pipeline.syncProjects: false` or `MOON_SKIP_SYNC_PROJECT` turns the extension off] → Documented.
- [Partial clones fetch old file contents on demand, which fails offline] → `filter: null`.
- [Scalar changes the user's global git config and schedules maintenance] → Opt-in, and never in CI.
- [moon 3 fails to call the plugin, with a missing `toolchain_workspace_config` field] → Out of scope until this repo moves to moon 3.
