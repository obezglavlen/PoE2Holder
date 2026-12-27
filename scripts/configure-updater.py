#!/usr/bin/env python3
"""Populate the release-only Tauri config with the updater verification key."""
import json
import os
from pathlib import Path


def main():
    key = os.environ.get("POE2HOLDER_UPDATER_PUBLIC_KEY", "").strip()
    if not key:
        raise SystemExit("POE2HOLDER_UPDATER_PUBLIC_KEY is required")

    path = Path("src-tauri/tauri.updater.conf.json")
    config = json.loads(path.read_text(encoding="utf-8"))
    config.setdefault("plugins", {}).setdefault("updater", {})["pubkey"] = key
    path.write_text(json.dumps(config, indent=2) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()
