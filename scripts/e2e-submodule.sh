#!/usr/bin/env bash
# End-to-end check of the submodule extension with real moon and git, on
# temporary repositories. Runs on Linux, macOS, and Windows (Git Bash) in CI.
# Each step starts from a fresh clone of a parent repo with these projects:
#
#   app              in the parent repo, depends on foo
#   foo, bar, baz    in submodules, with their tasks in the parent repo
#
# Needs moon on PATH. Leaves the user's git config and schedulers alone.

set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
urls="file://$work"
# Paths that Windows programs understand too.
if command -v cygpath > /dev/null; then
  work=$(cygpath -m "$work")
  root=$(cygpath -m "$root")
  urls="file:///$work"
fi

step() { printf '\n==> %s\n' "$*"; }
fail() { printf '\nFAIL: %s\n' "$*" >&2; exit 1; }

step "Build the plugin"
(cd "$root" && moon run submodule-extension:build)
wasm="$root/target/wasm32-wasip1/release/submodule_extension.wasm"

cat > "$work/gitconfig" << 'EOF'
[user]
  name = Test
  email = test@example.com
[init]
  defaultBranch = main
[core]
  autocrlf = false
[protocol "file"]
  allow = always
[uploadpack]
  allowFilter = true
  allowAnySHA1InWant = true
EOF
export GIT_CONFIG_GLOBAL="$work/gitconfig" GIT_CONFIG_NOSYSTEM=1
# Scalar's maintenance would otherwise be scheduled for the real user.
export GIT_TEST_MAINT_SCHEDULER="crontab:true"
export NO_COLOR=1
unset CI

step "Create the repositories"
for name in foo bar baz; do
  git init --quiet "$work/$name"
  echo "$name v1" > "$work/$name/file.txt"
  git -C "$work/$name" add .
  git -C "$work/$name" commit --quiet -m v1
done

parent="$work/parent"
git init --quiet "$parent"
mkdir -p "$parent/.moon/tasks" "$parent/app"
cat > "$parent/.moon/workspace.yml" << 'EOF'
projects: ["app", "libs/*"]
vcs:
  defaultBranch: main
hasher:
  walkStrategy: glob
telemetry: false
EOF
cat > "$parent/.moon/extensions.yml" << EOF
submodule:
  plugin: "file://$wasm"
EOF
cat > "$parent/.moon/tasks/all.yml" << 'EOF'
tasks:
  build:
    command: "cat file.txt"
    toolchains: "system"
    inputs: ["**/*"]
EOF
cat > "$parent/app/moon.yml" << 'EOF'
dependsOn: ["foo"]
EOF
echo "app v1" > "$parent/app/file.txt"
printf '.moon/cache\n.moon/docker\n' > "$parent/.gitignore"
for name in foo bar baz; do
  git -C "$parent" submodule --quiet add "$urls/$name" "libs/$name"
done
git -C "$parent" add .
git -C "$parent" commit --quiet -m v1

# clone <name>: a fresh clone, as the current directory.
clone() {
  git clone --quiet "$parent" "$work/$1"
  cd "$work/$1"
}

# run <moon args>: run moon, with its output in $log.
log="$work/log"
run() {
  local status=0
  moon "$@" > "$log" 2>&1 || status=$?
  cat "$log"
  return "$status"
}

pulled() { [ -e "libs/$1/file.txt" ]; }
logged() { grep -qF -- "$1" "$log" || fail "expected \"$1\" in the output"; }
not_logged() { ! grep -qF -- "$1" "$log" || fail "unexpected \"$1\" in the output"; }
setting() { printf '  %s\n' "$1" >> .moon/extensions.yml; }

step "A task pulls only its project's submodule"
clone only
run run foo:build
logged "Pulling submodule libs/foo"
logged "foo v1"
not_logged "walkStrategy"
! pulled bar || fail "libs/bar was pulled"

step "A second run pulls nothing, and uses the cache"
run run foo:build
not_logged "Pulling"
logged "cached"

step "A dependency's submodule is pulled"
clone dependency
run run app:build
pulled foo || fail "libs/foo wasn't pulled"
! pulled bar || fail "libs/bar was pulled"

step "All submodules in one run, in CI"
clone all
CI=true run run :build
for name in foo bar baz; do pulled "$name" || fail "libs/$name wasn't pulled"; done
not_logged "committed to the repository"

step "Two moon processes at once"
clone concurrent
moon run :build > "$work/first" 2>&1 & first=$!
run run :build || fail "the second process failed"
wait "$first" || { cat "$work/first"; fail "the first process failed"; }

step "A failed pull stops the project's tasks"
clone failed
git config --file .gitmodules submodule.libs/foo.url "file:///missing"
if run run foo:build; then fail "moon succeeded"; fi
logged "Failed to pull submodule libs/foo"
logged "fatal:"
not_logged "foo:build ("

step "In a git hook, where git points GIT_DIR at the parent repo"
clone hook
printf '#!/bin/sh\nexec moon run foo:build\n' > .git/hooks/pre-commit
chmod +x .git/hooks/pre-commit
echo "app v2" > app/file.txt
git commit --quiet -am v2 > "$log" 2>&1 || { cat "$log"; fail "the hook failed"; }
pulled foo || fail "libs/foo wasn't pulled"
[ "$(git log --oneline | wc -l)" -eq 2 ] || fail "the commit wasn't made"

step "Without a repository"
clone no-git
rm -rf .git
run run app:build
not_logged "submodule"

step "An unsafe walk strategy is reported, once"
clone vcs
sed 's/walkStrategy: glob/walkStrategy: vcs/' .moon/workspace.yml > "$work/yml"
cp "$work/yml" .moon/workspace.yml
run run :build
[ "$(grep -c 'hasher.walkStrategy: glob' "$log")" -eq 1 ] || fail "expected one warning"
clone vcs-silenced
cp "$work/yml" .moon/workspace.yml
setting "hashWarning: false"
run run foo:build
not_logged "walkStrategy"

step "The walk strategy is found in .config/moon, but not in other formats"
clone config-dir
mkdir .config
mv .moon .config/moon
run run foo:build
logged "Pulling submodule libs/foo"
not_logged "walkStrategy"
clone config-json
rm .moon/workspace.yml
cat > .moon/workspace.json << 'EOF'
{
  "projects": ["app", "libs/*"],
  "vcs": { "defaultBranch": "main" },
  "hasher": { "walkStrategy": "glob" },
  "telemetry": false
}
EOF
run run foo:build
logged "hasher.walkStrategy: glob"

step "A checkout at another commit is reported and left alone"
clone outdated
git submodule --quiet update --init libs/foo
git -C libs/foo checkout --quiet -b wip
echo "foo wip" > libs/foo/file.txt
git -C libs/foo commit --quiet -am wip
run run foo:build
logged "Submodule libs/foo is at"
logged "git submodule update libs/foo"
logged "Updating would leave branch wip"
logged "foo wip"
setting "updateOutdated: true"
run run foo:build
logged "It wasn't updated. Updating would leave branch wip"
[ "$(git -C libs/foo branch --show-current)" = wip ] || fail "the branch was moved"

step "Different commits never share a cached result"
clone old
run run foo:build
echo "foo v2" > "$work/foo/file.txt"
git -C "$work/foo" commit --quiet -am v2
git -C "$parent/libs/foo" pull --quiet origin main
git -C "$parent" commit --quiet -am "bump foo"
clone new
# Results only, like a remote cache. `states` has the project graph, with the
# other clone's absolute paths.
cp -R ../old/.moon/cache .moon/cache
rm -rf .moon/cache/states
run run foo:build
logged "foo v2"
not_logged "cached"

step "updateOutdated follows the recorded commit"
cd "$work/old"
git pull --quiet --no-recurse-submodules
setting "updateOutdated: true"
run run foo:build
logged "Updating submodule libs/foo"
logged "foo v2"

step "A moon workspace below the repository root"
git init --quiet "$work/outer"
mkdir "$work/outer/web"
(cd "$parent" && cp -R .moon app .gitignore "$work/outer/web/" && rm -rf "$work/outer/web/.moon/cache")
git -C "$work/outer" submodule --quiet add "$urls/foo" web/libs/foo
git -C "$work/outer" add .
git -C "$work/outer" commit --quiet -m v1
git clone --quiet "$work/outer" "$work/nested"
cd "$work/nested/web"
run run foo:build
logged "Pulling submodule libs/foo"
logged "foo v2"

step "Scalar is off by default and in CI"
clone scalar
cp "$GIT_CONFIG_GLOBAL" "$work/gitconfig.before"
run run foo:build
setting "scalar: true"
CI=true run run bar:build
cmp "$GIT_CONFIG_GLOBAL" "$work/gitconfig.before" || fail "the global git config changed"

if command -v scalar > /dev/null; then
  step "Scalar registers pulled submodules when it's on"
  run run baz:build
  scalar list | grep -q "libs/baz" || fail "libs/baz isn't registered"
fi

printf '\nPASS\n'
