#!/usr/bin/env bash
# Check out the private core (sensei-hq/sensei-core) at the tag this repository pins,
# into a gitignored `.core/`. The frontends' specs read the core's schema from there
# (packages/testing/core.ts); CI runs this with the read-only deploy key loaded.
#
# The tag is the one Cargo.toml's core dependencies name, so the Rust build and the
# specs always read the same core. In the core itself (a checkout holding
# database/) there is nothing to fetch.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"

if [[ -d database ]]; then
  echo "fetch-core: this checkout is the core; nothing to fetch."
  exit 0
fi

url=git@github.com:sensei-hq/sensei-core.git
tags=$(grep -o 'sensei-core\.git", tag = "[^"]*"' Cargo.toml | sed 's/.*tag = "\(.*\)"/\1/' | sort -u)
if [[ $(printf '%s\n' "$tags" | grep -c .) -ne 1 ]]; then
  echo "fetch-core: Cargo.toml must pin the core at exactly one tag; found: ${tags:-none}" >&2
  exit 1
fi

if [[ -d .core/.git ]]; then
  git -C .core fetch --depth 1 origin "refs/tags/$tags:refs/tags/$tags"
  git -C .core checkout --quiet --detach "$tags"
else
  git clone --quiet --depth 1 --branch "$tags" "$url" .core
fi
echo "fetch-core: .core is sensei-core at $tags"
