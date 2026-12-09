#!/usr/bin/env bash
# Put the core (sensei-hq/sensei-core) at `.core` (gitignored): a checkout at
# the tag this repository pins, or — CORE_DIR=<path> — a link to a core checkout you
# already have, so a change there is seen at once. The frontends' specs read the
# core's schema from there (packages/testing/core.ts), the Makefile its schema and
# scripts.
#
# The URL and tag are the ones Cargo.toml's core dependencies name, so the Rust build
# and the specs always read the same core. In the core itself (a checkout holding
# database/design.yaml) there is nothing to fetch; the marker is the same one
# packages/testing/core-dir.js checks — a stray database/ is not the core.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"

if [[ -f database/design.yaml ]]; then
  echo "fetch-core: this checkout is the core; nothing to fetch."
  exit 0
fi

if [[ -n ${CORE_DIR:-} ]]; then
  if [[ ! -f $CORE_DIR/database/design.yaml ]]; then
    echo "fetch-core: CORE_DIR=$CORE_DIR holds no database/design.yaml; it is not a core checkout" >&2
    exit 1
  fi
  if [[ -e .core && ! -L .core ]]; then
    echo "fetch-core: .core is a clone; move it aside to link $CORE_DIR" >&2
    exit 1
  fi
  ln -sfn "$(cd "$CORE_DIR" && pwd)" .core
  echo "fetch-core: .core → $CORE_DIR (linked)"
  exit 0
fi

pins=$(grep -o 'git = "[^"]*", tag = "core-v[^"]*"' Cargo.toml | sort -u)
if [[ $(printf '%s\n' "$pins" | grep -c .) -ne 1 ]]; then
  echo "fetch-core: Cargo.toml must pin the core at exactly one URL and tag; found: ${pins:-none}" >&2
  exit 1
fi
url=$(printf '%s\n' "$pins" | sed 's/^git = "\([^"]*\)".*/\1/')
tags=$(printf '%s\n' "$pins" | sed 's/.*tag = "\([^"]*\)"/\1/')

if [[ -L .core ]]; then
  rm .core
fi
if [[ -d .core/.git ]]; then
  git -C .core fetch --depth 1 origin "refs/tags/$tags:refs/tags/$tags"
  git -C .core checkout --quiet --detach "$tags"
else
  git clone --quiet --depth 1 --branch "$tags" "$url" .core
fi
echo "fetch-core: .core is sensei-core at $tags"
