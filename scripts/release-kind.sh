#!/usr/bin/env bash
# release-kind.sh <tag> — what release.yml publishes for a tag.
#
#   vX.Y.Z            prerelease=false  a full release: marked latest, the tap updated
#   vX.Y.Z-<suffix>   prerelease=true   flagged pre-release, never latest, the tap
#                                       rendered and checked but NOT pushed
#
# Anything else is refused, so a mistyped tag publishes nothing. The output is a
# `key=value` line for $GITHUB_OUTPUT.
set -uo pipefail

tag="${1:-}"
if [[ "$tag" =~ ^v[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
  echo "prerelease=false"
elif [[ "$tag" =~ ^v[0-9]+\.[0-9]+\.[0-9]+-[0-9A-Za-z.-]+$ ]] && [[ "$tag" != *- ]]; then
  echo "prerelease=true"
else
  echo "release-kind: '$tag' is not a release tag — expected vX.Y.Z or vX.Y.Z-<suffix> (e.g. v0.29.0-rc.1)." >&2
  exit 1
fi
