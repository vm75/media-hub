#!/usr/bin/env bash
# Run only from the version-changing main push, at its immutable commit.
set -euo pipefail
: "${GITHUB_SHA:?Missing push commit}"
: "${BEFORE_SHA:?Missing previous commit}"
: "${GITHUB_REPOSITORY:?Missing repository}"
test "$(git rev-parse HEAD)" = "$GITHUB_SHA"
git merge-base --is-ancestor "$GITHUB_SHA" origin/main

version="$(cat VERSION)"
python3 scripts/version.py --tag "v$version"
previous="$(git show "$BEFORE_SHA:VERSION")"
if [[ "$version" == "$previous" ]]; then
  echo "Version unchanged; no release."
  exit 0
fi
python3 - "$previous" "$version" <<'PY'
import re
import sys

def parse(value):
    if not re.fullmatch(r"(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)", value):
        sys.exit(f"Invalid stable version: {value}")
    return tuple(map(int, value.split(".")))

if parse(sys.argv[2]) <= parse(sys.argv[1]):
    sys.exit("Release version must increase")
PY

tag="v$version"
# Tags are immutable. An existing tag is acceptable only at this exact commit.
git fetch origin --tags
if git show-ref --verify --quiet "refs/tags/$tag"; then
  if [[ "$(git rev-parse "refs/tags/$tag^{commit}")" != "$GITHUB_SHA" ]]; then
    echo "Refusing to move existing tag $tag" >&2
    exit 1
  fi
else
  git tag "$tag" "$GITHUB_SHA"
  git push origin "refs/tags/$tag"
fi

# GITHUB_TOKEN tag pushes do not trigger other workflows. Dispatch on the
# existing tag, not main, so publication uses the existing validation path.
# On retry after a dispatch failure, reuse the tag and check for an existing run.
runs="$(gh api --method GET "repos/$GITHUB_REPOSITORY/actions/workflows/publish-image.yml/runs" \
  -f head_sha="$GITHUB_SHA" --paginate --slurp)"
existing="$(jq --arg tag "$tag" '[.[].workflow_runs[] | select(.head_branch == $tag)] | length' <<< "$runs")"
if [[ "$existing" != 0 ]]; then
  echo "Release workflow already exists for $tag; use its run for recovery."
  exit 0
fi
gh workflow run publish-image.yml --repo "$GITHUB_REPOSITORY" --ref "$tag"
echo "Dispatched release for $tag ($GITHUB_SHA)."
