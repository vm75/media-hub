#!/usr/bin/env python3
"""Keep stable project SemVer and Android upgrade codes synchronized."""
import argparse
import json
from pathlib import Path
import re
import sys

ROOT = Path(__file__).resolve().parent.parent
VERSION = ROOT / "VERSION"
SEMVER = re.compile(r"(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)")
RUST = [*sorted(ROOT.glob("crates/media-hub-*/Cargo.toml"))]
GRADLE = ROOT / "apps/android-tv/app/build.gradle"

def parse(value):
    if not SEMVER.fullmatch(value):
        raise ValueError("Use a stable MAJOR.MINOR.PATCH version without leading zeroes")
    return tuple(map(int, value.split(".")))

def version_entries():
    entries = []
    for path in RUST + [ROOT / "pyproject.toml"]:
        entries.append((path, r'(?m)^version = "([^"]+)"$', 1))
    entries.append((ROOT / "Cargo.lock", r'(?m)^name = "media-hub-[^"]+"\nversion = "([^"]+)"$', len(RUST)))
    entries.append((ROOT / "uv.lock", r'(?m)^name = "media-hub-tui"\nversion = "([^"]+)"$', 1))
    for directory in ("apps/web-ui", "mockup"):
        entries.append((ROOT / directory / "package.json", r'(?m)^  "version": "([^"]+)",$', 1))
        # Only the top-level package and the root package entry, never dependency versions.
        entries.append((ROOT / directory / "package-lock.json",
                        r'(?m)^(?:  |      )"version": "([^"]+)",$', 2))
    entries.append((GRADLE, r"(?m)^\s*versionName '([^']+)'$", 1))
    return entries

def read_state():
    current = VERSION.read_text().strip()
    parse(current)
    files = {}
    for path, pattern, count in version_entries():
        content = path.read_text()
        if path.name == "package-lock.json":
            data = json.loads(content)
            values = [data["version"], data["packages"][""]["version"]]
            if values != [current, current]:
                raise ValueError(f"{path.relative_to(ROOT)} is out of sync")
            # Match the two root version fields by their position, not dependencies.
            matches = list(re.finditer(pattern, content))[:2]
        else:
            matches = list(re.finditer(pattern, content))
        if len(matches) != count or any(m.group(1) != current for m in matches):
            raise ValueError(f"{path.relative_to(ROOT)} is out of sync")
        files[path] = (content, matches)
    match = re.search(r"(?m)^\s*versionCode (\d+)$", GRADLE.read_text())
    if match is None or not 0 < int(match.group(1)) <= 2100000000:
        raise ValueError("Invalid Android versionCode")
    return current, files, int(match.group(1))

def main():
    parser = argparse.ArgumentParser()
    group = parser.add_mutually_exclusive_group(required=True)
    group.add_argument("--check", action="store_true")
    group.add_argument("--set", metavar="VERSION")
    group.add_argument("--tag", metavar="vMAJOR.MINOR.PATCH")
    args = parser.parse_args()
    current, files, code = read_state()
    if args.tag is not None and args.tag != f"v{current}":
        raise ValueError(f"Tag must match v{current}")
    if args.set is not None:
        if parse(args.set) <= parse(current):
            raise ValueError("New version must be greater than current version")
        if code == 2100000000:
            raise ValueError("Android versionCode limit reached")
        updates = {}
        for path, (content, matches) in files.items():
            for match in reversed(matches):
                start, end = match.span(1)
                content = content[:start] + args.set + content[end:]
            if path == GRADLE:
                content = re.sub(r"(?m)^(\s*versionCode )\d+$", lambda m: m.group(1) + str(code+1), content)
            updates[path] = content
        for path, content in updates.items():
            path.write_text(content)
        VERSION.write_text(args.set + "\n")
        print(f"{current} -> {args.set}; Android versionCode {code+1}")
    else:
        print(f"Version {current}; Android versionCode {code}")

if __name__ == "__main__":
    try:
        main()
    except (ValueError, OSError, KeyError) as error:
        sys.exit(str(error))
