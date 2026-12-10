#!/usr/bin/env bash
# Fail when a staged Cargo.lock lost the core's git sources.
#
# Working on the core and the shell together uses a local `[patch]` against
# sensei-core (README, "Working on the core"). Every local build under a patch
# rewrites both lockfiles: the core crates' `source = "git+...#<sha>"` lines
# drop out, and `app/src-tauri/Cargo.lock` gains `[[patch.unused]]` stubs.
# That state slipped into history once (01f05470, restored by #5 and #3).
# Scans STAGED content only, like check-no-leaks.sh. Usage:
#   check-cargo-locks.sh          scan the staged changes (pre-commit)
#   check-cargo-locks.sh --test   self-check, so the guard itself is verified
set -uo pipefail

RED=$'\033[0;31m'; NC=$'\033[0m'
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

# The lockfiles a patch touches.
LOCKFILES=(Cargo.lock app/src-tauri/Cargo.lock)

# The core's crate names (sensei-core --- the workspace members of the shell
# have no source line by design and are never flagged).
CORE_CRATES='^(sensei-engine|sensei-foundation|sensei-indexer|sensei-logger|sensei-model|sensei-store|sensei-transcript|sensei-transcript-formats|dojo-protocol)$'

scan_staged() {
    local hits=0
    for f in "${LOCKFILES[@]}"; do
        git diff --cached --quiet -- "$f" && continue
        local blob
        blob=$(git show ":$f" 2>/dev/null || true)
        [ -n "$blob" ] || continue
        if printf '%s' "$blob" | grep -q 'patch\.unused'; then
            printf '%s: staged %s contains [[patch.unused]] (a local [patch] lockfile)\n' "$f" "$f" >&2
            hits=$((hits + 1))
            continue
        fi
        # A [[package]] block naming a core crate with no source line.
        if printf '%s' "$blob" | awk -v core="$CORE_CRATES" '
            /^\[\[package\]\]/ { if (name ~ core && !has_src) print name; has_src=0; name="" }
            /^name = "/ { sub(/^name = "/, ""); sub(/"$/, ""); name=$0 }
            /^source = "git\+/ { has_src=1 }
            END { if (name ~ core && !has_src) print name }
        ' | grep -q .; then
            printf '%s: staged %s has a sensei-* package without source = (patched build)\n' "$f" "$f" >&2
            hits=$((hits + 1))
        fi
    done
    [ "$hits" -eq 0 ]
}

run_test() {
    local scratch pass=0 fail=0
    scratch=$(mktemp -d)
    ( cd "$scratch" && git init -q && git config user.email t@t && git config user.name t )
    report() { if [ "$1" -eq 0 ]; then pass=$((pass + 1)); else fail=$((fail + 1)); fi; }
    printf '[[package]]\nname = "sensei-foundation"\nversion = "1.0"\nsource = "git+https://github.com/sensei-hq/sensei-core.git?tag=core-v1#abc"\n' > "$scratch/Cargo.lock"
    ( cd "$scratch" && git add Cargo.lock )
    ( cd "$scratch" && "$SCRIPT_DIR/check-cargo-locks.sh" ); rc=$?
    if [ $rc -eq 0 ]; then echo "  ok    clean lockfile stages"; else echo "  FAIL  clean lockfile blocked"; fi
    report $rc
    printf '[[package]]\nname = "sensei-foundation"\nversion = "1.0"\n' > "$scratch/Cargo.lock"
    ( cd "$scratch" && git add Cargo.lock )
    ( cd "$scratch" && "$SCRIPT_DIR/check-cargo-locks.sh" ); rc=$?
    if [ $rc -ne 0 ]; then echo "  ok    source-less core entry blocked"; else echo "  FAIL  source-less core entry staged"; fi
    [ $rc -ne 0 ] && report 0 || report 1
    printf '[[patch.unused]]\nname = "sensei-foundation"\nversion = "1.0"\n' > "$scratch/Cargo.lock"
    ( cd "$scratch" && git add Cargo.lock )
    ( cd "$scratch" && "$SCRIPT_DIR/check-cargo-locks.sh" ); rc=$?
    if [ $rc -ne 0 ]; then echo "  ok    patch.unused blocked"; else echo "  FAIL  patch.unused staged"; fi
    [ $rc -ne 0 ] && report 0 || report 1
    rm -rf "$scratch"
    echo "$((pass + fail)) passed, $fail failed"
    [ "$fail" -eq 0 ] || exit 1
}

case "${1:-}" in
    --test) run_test ;;
    *) if ! scan_staged; then
        echo "${RED}check-cargo-locks: staged lockfile lost core sources — regenerate outside the patched directory (or restore the lockfiles) before committing.${NC}"
        exit 1
    fi ;;
esac
