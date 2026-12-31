#!/usr/bin/env python3
"""Assemble latest.json (Tauri updater static format) from release artifacts.

Usage: make-latest-json.py <artifacts-dir> <version> <tag> <out-file>

Platform keys are the updater plugin's `{os}-{arch}` target strings:
  *.app.tar.gz            -> darwin-aarch64 AND darwin-x86_64 (one universal
                             binary serves both slices; the plugin asks by
                             the running slice's arch)
  *_amd64.AppImage[.tar.gz] -> linux-x86_64
  *_aarch64.AppImage[.tar.gz] -> linux-aarch64
  *-setup.exe             -> windows-x86_64

Every updater artifact must carry a sibling `.sig`; a missing signature or
an empty platform set fails the release loudly — a manifest pointing at
unsigned bytes (or at nothing) must never publish (#84). URLs name the tag's
assets on sensei-releases; the app's endpoint is
`releases/latest/download/latest.json`, which GitHub resolves past
prereleases, so a pre-release's manifest never reaches stable clients.
"""

import json
import sys
from datetime import datetime, timezone
from pathlib import Path


def platforms_for(name: str) -> list[str]:
    if name.endswith(".app.tar.gz"):
        return ["darwin-aarch64", "darwin-x86_64"]
    # Current tauri signs the raw AppImage (no .tar.gz on Linux; the plugin
    # swaps it in place); accept the legacy tarball spelling too.
    if name.endswith(("_amd64.AppImage", "_amd64.AppImage.tar.gz")):
        return ["linux-x86_64"]
    if name.endswith(("_aarch64.AppImage", "_aarch64.AppImage.tar.gz")):
        return ["linux-aarch64"]
    if name.endswith("-setup.exe"):
        return ["windows-x86_64"]
    return []


def is_updater_artifact(name: str) -> bool:
    return bool(platforms_for(name))


def signature_for(artifact: Path) -> str:
    sig = artifact.with_name(artifact.name + ".sig")
    if not sig.is_file():
        raise SystemExit(f"error: {artifact.name} has no .sig sibling — refusing to publish an unsigned updater artifact")
    text = "".join(sig.read_text().split())
    if not text:
        raise SystemExit(f"error: {sig.name} is empty")
    return text


def main(argv: list[str]) -> int:
    if len(argv) != 5:
        print(__doc__.strip().splitlines()[0], file=sys.stderr)
        print("usage: make-latest-json.py <artifacts-dir> <version> <tag> <out-file>", file=sys.stderr)
        return 2
    artifacts_dir, version, tag, out = Path(argv[1]), argv[2], argv[3], Path(argv[4])
    if not artifacts_dir.is_dir():
        print(f"error: artifacts dir {artifacts_dir} does not exist", file=sys.stderr)
        return 1

    base = f"https://github.com/sensei-hq/sensei-releases/releases/download/{tag}"
    platforms: dict[str, dict[str, str]] = {}
    for path in sorted(artifacts_dir.iterdir()):
        if not path.is_file() or path.name == "latest.json":
            continue
        keys = platforms_for(path.name)
        if not keys:
            continue
        signature = signature_for(path)
        for key in keys:
            if key in platforms:
                print(f"error: two artifacts claim platform {key}", file=sys.stderr)
                return 1
            platforms[key] = {"signature": signature, "url": f"{base}/{path.name}"}

    if not platforms:
        print(f"error: no updater artifacts found in {artifacts_dir} — refusing to publish an empty manifest", file=sys.stderr)
        return 1

    manifest = {
        "version": version,
        "pub_date": datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
        "platforms": platforms,
    }
    out.write_text(json.dumps(manifest, indent=2) + "\n")
    print(f"latest.json: {', '.join(sorted(platforms))}")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
