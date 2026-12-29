# Tasks

## 1. Crate

- [x] 1.1 Create `extensions/submodule` (`submodule_extension`, version 0.1.0) from the Tilt extension's layout, with a `CHANGELOG.md`, a `moon.yml` that declares the `.wasm` output, and an entry in `.moon/workspace.yml`. Verify `moon run submodule-extension:build` writes `submodule_extension.wasm`
- [x] 1.2 Add `register_extension` and the config schema (`updateOutdated`, `filter`, `scalar`, `hashWarning`) with their defaults. Verify with tests that unset, set, and `filter: null` parse correctly, and that an unknown setting is rejected

## 2. Pulling missing submodules

- [x] 2.1 Add pure functions that parse `.gitmodules` paths and `git ls-files -s` output, and match submodules to a project's source. Verify with unit tests: containing, equal, inside, similar prefix, root project, workspace below the repository root, and paths with spaces
- [x] 2.2 Implement `sync_project`: guard `git`, do nothing without a repository or `.gitmodules`, and pull missing submodules with the filter. Fail on a non-zero exit code with git's output, and return no changed files. Verify with WASM integration tests on real git repositories for each scenario of the first two requirements, failed pulls, no repository, and both filters
- [x] 2.3 Write the extension's README: quick start with `hasher.walkStrategy: glob` and tasks in the parent repo, how pulling works, settings, and limits (CI and affected runs, folders that must exist, sync turned off, moon 3). Verify the quick start works as written on a fresh clone with real moon 2.6

## 3. Existing checkouts, hashing, and Scalar

- [x] 3.1 Detect outdated submodules and warn, and implement `updateOutdated` with its three checks. Verify with integration tests for a branch, a modified file, an untracked file, an unpublished commit, and a clean published commit. Document it in the README
- [x] 3.2 Add the hashing warning and `hashWarning`. Verify with tests for `glob`, unset, `vcs`, `.config/moon`, and an unreadable format, and that the warning is visible in real moon's output. Document it in the README
- [x] 3.3 Add `scalar`, skipped in CI and guarded when missing. Verify with a temporary `HOME` that it registers the submodule when on, and that the global git config doesn't change when off or in CI. Document it in the README

## 4. Integration

- [x] 4.1 Add `scripts/e2e-submodule.sh`, run in CI, with real moon on fresh clones: only needed submodules are pulled, a dependency's is pulled, a failed pull stops the task, several pull in parallel, and with `walkStrategy: glob` two commits never share a cached result. Also run a submodule with its own `package.json` and correct the README if its install is missed. Verify the script passes
- [ ] 4.2 Add the extension to the root README's table, and its terms ("pull", "outdated submodule") to `GLOSSARY.md`, whose introduction only covers Tilt today. Verify `moon run :build :test :lint root:format root:openspec` passes, with the tests passing on Linux, macOS, and Windows in CI

## Workflow follow-up

- Archive the change (`/opsx:archive`).
- Commit as `feat(submodule): pull a project's git submodules before its tasks run`.
