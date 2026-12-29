#!/bin/sh
# Check out only the submodules that changed between two commits, so that
# `moon ci` or `moon run --affected` can see their changes on a fresh clone.
# The submodule extension then pulls whatever else the affected tasks need.
#
#   init-changed-submodules.sh <base> [<head>]
#
# Checks out every submodule, and says why, when <base> can't be compared or a
# shared path changed. Set SHARED_PATHS (space-separated) to the paths that can
# affect any project. Needs git 2.36+, and the parent repo's full history.

set -eu

base=${1:-}
head=${2:-HEAD}
shared=${SHARED_PATHS:-.moon .gitmodules}

cd "$(git rev-parse --show-toplevel)"

# Full history, because moon compares both commits of each submodule. File
# contents are downloaded when needed.
update() { git --literal-pathspecs submodule update --init --checkout --filter=blob:none "$@"; }

init_all() {
  echo "Checking out every submodule: $1"
  update
  exit 0
}

[ -n "$base" ] || init_all "no base commit was given"
git rev-parse --quiet --verify "$base^{commit}" > /dev/null ||
  init_all "the base commit $base isn't available"
fork=$(git merge-base "$base" "$head") ||
  init_all "$base and $head have no common history (is this a shallow clone?)"

# Word splitting is intended: each shared path is an argument.
# shellcheck disable=SC2086
git diff --quiet "$fork" "$head" -- $shared || init_all "a shared path changed ($shared)"

# Entries whose new mode is 160000 are submodules that were added or moved:
# `:<old mode> <new mode> <old commit> <new commit> <status>\t<path>`
changes=$(git -c core.quotePath=false diff --raw --no-abbrev --no-renames "$fork" "$head")
tab=$(printf '\t')

printf '%s\n' "$changes" | grep '^:[0-7]* 160000 ' | while IFS="$tab" read -r info path; do
  echo "Checking out changed submodule $path"
  update -- "$path"

  # The old commit may not be on a branch anymore.
  # shellcheck disable=SC2086
  set -- $info
  if [ "$1" = ":160000" ] && ! git -C "$path" cat-file -e "$3^{commit}" 2> /dev/null; then
    git -C "$path" fetch --quiet origin "$3"
  fi
done
