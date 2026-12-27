#!/usr/bin/env python3
"""Generate cargo-packager-updater compatible `latest.json` from NSIS installer and .sig files.

Usage:
  python scripts/generate_update_manifest.py --version 0.5.0 --repo gemic644/Snap.Ana --tag v0.5.0 --dir dist/packager
"""
import argparse
import glob
import json
import os
import sys
from datetime import datetime, timezone


def markdown_to_plain_notes(body):
    """Release 正文是 Markdown，客户端更新弹窗按纯文本展示 notes，去掉标题标记即可。"""
    lines = []
    for line in body.splitlines():
        line = line.strip()
        if line.startswith("#"):
            line = line.lstrip("#").strip()
        lines.append(line)
    return "\n".join(lines).strip()


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--version", required=True)
    parser.add_argument("--repo", default="gemic644/Snap.Ana")
    parser.add_argument("--tag", default=None)
    parser.add_argument("--dir", default="dist/packager")
    parser.add_argument("--out", default="latest.json")
    parser.add_argument("--notes", default="", help="Fallback release notes when RELEASE_BODY_FILE is unset")
    args = parser.parse_args()

    version = args.version.lstrip("v")
    tag = args.tag or f"v{version}"

    setup_files = [
        p for p in glob.glob(os.path.join(args.dir, "*-setup.exe"))
        if not p.endswith(".sig")
    ]
    if not setup_files:
        print(f"ERROR: no *-setup.exe found in {args.dir}", file=sys.stderr)
        sys.exit(1)
    setup = sorted(setup_files)[0]
    sig_path = setup + ".sig"
    if not os.path.isfile(sig_path):
        print(f"ERROR: signature file not found: {sig_path}", file=sys.stderr)
        sys.exit(1)

    with open(sig_path, "r", encoding="utf-8") as f:
        signature = f.read().strip()

    asset_name = os.path.basename(setup)
    url = f"https://github.com/{args.repo}/releases/download/{tag}/{asset_name}"
    pub_date = datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")

    notes = args.notes
    body_path = os.environ.get("RELEASE_BODY_FILE", "")
    if body_path and os.path.isfile(body_path):
        with open(body_path, "r", encoding="utf-8") as bf:
            notes = markdown_to_plain_notes(bf.read())[:4000]

    manifest = {
        "version": version,
        "notes": notes,
        "pub_date": pub_date,
        "platforms": {
            "windows-x86_64": {
                "signature": signature,
                "url": url,
                "format": "nsis",
            }
        },
    }

    with open(args.out, "w", encoding="utf-8") as f:
        json.dump(manifest, f, ensure_ascii=False, indent=2)

    print(f"Generated {args.out} -> {url}")


if __name__ == "__main__":
    main()
