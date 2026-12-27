#!/usr/bin/env python3
"""Create a Tauri updater manifest from three signed release bundles."""
import argparse
import json
from pathlib import Path
from urllib.parse import quote


def manifest(version, tag, root):
    platforms = {}
    for platform, pattern in (
        ("darwin-aarch64", "macos-arm64/**/*.app.tar.gz"),
        ("darwin-x86_64", "macos-x86_64/**/*.app.tar.gz"),
        ("windows-x86_64", "windows/**/*.exe"),
    ):
        matches = list(root.glob(pattern))
        if len(matches) != 1:
            raise ValueError(f"Expected one {platform} bundle, found {len(matches)}")
        bundle = matches[0]
        signature = Path(str(bundle) + ".sig").read_text(encoding="utf-8").strip()
        if not signature:
            raise ValueError(f"Empty signature for {bundle}")
        platforms[platform] = {
            "signature": signature,
            "url": "https://github.com/obezglavlen/PoE2Holder/releases/download/"
            + quote(tag, safe="") + "/" + quote(bundle.name, safe=""),
        }
    return {"version": version, "platforms": platforms}


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("version")
    parser.add_argument("tag")
    parser.add_argument("root", type=Path)
    args = parser.parse_args()
    if args.tag.removeprefix("v") != args.version:
        parser.error("release tag must match the configured app version")
    print(json.dumps(manifest(args.version, args.tag, args.root), indent=2))
