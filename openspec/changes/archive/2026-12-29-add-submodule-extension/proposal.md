# Proposal

## Why

In a workspace whose projects live in git submodules, a fresh clone has empty project folders, so tasks fail until someone runs `git submodule update --init`, which pulls every submodule whether it's needed or not. moon can already tell which projects a task needs. An extension can use that to pull only those submodules, just before the task runs.

## What Changes

- A new moon extension, `submodule_extension`, configured as `submodule` in `.moon/extensions.yml`. When moon syncs a project, it checks out the submodules holding that project's source if they're missing. moon syncs a project's dependencies too, so theirs are pulled as well.
- It never touches a submodule that's already checked out, unless `updateOutdated` is on. Even then it leaves uncommitted changes, branches, and unpublished commits alone.
- Pulls are partial clones (`blob:none`) by default. The `filter` setting changes or disables that.
- An opt-in `scalar` setting tunes pulled submodules with the main settings [Scalar](https://git-scm.com/docs/scalar) uses, only in each submodule's own git config, outside CI.
- A script for CI that checks out only the submodules a change moved, so affected runs work on a fresh clone without pulling every submodule.
- A warning when a pull happens and `hasher.walkStrategy` isn't known to be `glob`, because moon can then return wrong cached results.
- Documentation of the required setup and the cases an extension can't cover.

Out of scope:

- **Tasks defined in a submodule's own `moon.yml`.** moon reads those before any hook can pull. Tasks must be defined in the parent repo: in shared task files, or in a project's `moon.yml` next to its submodule.
- **Affected runs on a fresh clone, in the plugin itself** (`moon ci`, `--affected`). moon decides what's affected before any hook runs, and doesn't see changes to submodules that aren't checked out. The script above has to run first.
- **moon 3**, whose plugin API is incompatible.

## Capabilities

### New Capabilities

- `submodule-pull`: when and how the submodules a project needs are checked out before its tasks run, and what is left alone.

### Modified Capabilities

None.

## Impact

- **Code**: a new crate, `extensions/submodule`, registered in `.moon/workspace.yml`. No existing plugin changes.
- **Users**: opt-in, by adding the extension. Needs git 2.36+ on `PATH` for partial clones, and `hasher.walkStrategy: glob`.
- **Docs**: a README for the extension, a row in the root README, and its terms in `GLOSSARY.md`.
- **Release**: `feat(submodule)`, released by the existing release-plz setup as `submodule_extension-v<version>`.
