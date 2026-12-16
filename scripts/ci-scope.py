#!/usr/bin/env python3
"""Choose PR suites from the diff against the tested merge's base."""
import os
import subprocess
import sys
import unittest

SUITES = {"server", "android", "browser", "container", "version"}
ALL = SUITES | {"lint"}
WORKFLOWS = {
    "a2-server.yml": {"server"},
    "android-tv.yml": {"android"},
    "browser.yml": {"browser"},
    "container.yml": {"container"},
    "mirror-base-images.yml": {"container"},
    "version.yml": {"version"},
    "publish-image.yml": {"server", "android", "container", "version"},
    "auto-release.yml": {"version"},
    "rust.yml": set(),  # Manual-only; validate its definition without running it.
    "ci.yml": SUITES,  # Shared orchestration affects every suite.
}


def select(paths):
    selected = set()
    for path in paths:
        if path.startswith("docs/") or path.endswith(".md"):
            continue
        if path.startswith(".github/workflows/"):
            selected |= {"lint"} | WORKFLOWS.get(path.rsplit("/", 1)[-1], SUITES)
            continue
        if path.startswith(".github/") or path == "scripts/ci-scope.py":
            selected |= ALL
            continue
        matched = set()
        if path.startswith(("crates/", "Cargo.")):
            matched |= {"server", "browser"}
        if path.startswith("apps/web-ui/"):
            matched |= {"android", "browser"}
        if path.startswith(("apps/android-tv/", "mockup/")):
            matched.add("android")
        if path.startswith(("tests/", "src/media_hub_tui/")) or path in {
            "pyproject.toml", "uv.lock", ".python-version",
            "scripts/a56-p0-fixture.py", "scripts/test-a56-p0-fixture.py",
        }:
            matched.add("server")
        if path in {"tests/a2_server_integration.py", "tests/a4_browser_fixture.py"}:
            matched.add("browser")
        if path in {"Containerfile", "compose.yaml", ".dockerignore",
                    ".containerignore", ".env.example", "scripts/container-smoke.sh",
                    "scripts/container-ci-images.env", "scripts/mirror-base-images.sh"}:
            matched.add("container")
        if path == "apps/desktop/Cargo.toml":
            matched.add("server")
        if path in {"scripts/sign-release-apk.sh", "scripts/gradle-ci.sh"}:
            matched.add("android")
        if path == "scripts/auto-release.sh":
            selected |= {"lint", "version"}
            continue
        if path in {"VERSION", "scripts/version.py"}:
            matched |= {"version", "android"}
        # Unknown source changes still get product coverage. Container checks
        # are reserved for deployment inputs (or shared CI routing changes).
        selected |= (matched or (SUITES - {"container"})) | {"version"}
    return selected


class ScopeTests(unittest.TestCase):
    def test_docs(self):
        self.assertEqual(select(["README.md", "docs/example.txt", "apps/web-ui/README.md"]), set())

    def test_workflow_only(self):
        for filename, suites in WORKFLOWS.items():
            self.assertEqual(select([".github/workflows/" + filename]), suites | {"lint"})

    def test_source_and_mixed_changes(self):
        self.assertEqual(select(["apps/web-ui/src/app.tsx", "docs/CI.md"]),
                         {"android", "browser", "version"})
        self.assertEqual(select(["crates/server/src/lib.rs"]),
                         {"server", "browser", "version"})
        self.assertEqual(select([".github/workflows/browser.yml",
                                 ".github/workflows/android-tv.yml"]),
                         {"browser", "android", "lint"})
        self.assertEqual(select(["tests/a4_browser_fixture.py"]),
                         {"server", "browser", "version"})

    def test_container_scope(self):
        for path in ["Containerfile", "compose.yaml", ".dockerignore", ".containerignore",
                     ".env.example", "scripts/container-smoke.sh",
                     "scripts/container-ci-images.env", "scripts/mirror-base-images.sh"]:
            self.assertEqual(select([path]), {"container", "version"})
        self.assertEqual(select(["VERSION", "Cargo.lock", "apps/web-ui/package-lock.json",
                                 "apps/android-tv/app/build.gradle", "apps/desktop/Cargo.toml"]),
                         {"server", "android", "browser", "version"})

    def test_conservative_fallback(self):
        self.assertEqual(select(["unrecognized.txt"]), SUITES - {"container"})
        self.assertEqual(select(["scripts/ci-scope.py"]), ALL)
        self.assertEqual(select([".github/workflows/new.yml"]), ALL)
        self.assertEqual(select(["scripts/auto-release.sh"]), {"lint", "version"})


if __name__ == "__main__":
    if sys.argv[1:] == ["--self-test"]:
        unittest.main(argv=[sys.argv[0]])
    elif os.environ["EVENT_NAME"] == "workflow_dispatch":
        selected = ALL
    else:
        # GitHub's PR checkout is the synthetic merge commit. Compare its tree
        # to the event's base; disable rename detection to cover both old/new paths.
        base = os.environ["BASE_SHA"]
        if not base:
            sys.exit("Missing pull request base SHA")
        changed = subprocess.check_output(
            ["git", "diff", "--name-only", "--no-renames", "-z", base, "HEAD", "--"]
        )
        selected = select(os.fsdecode(p) for p in changed.split(b"\0") if p)
    if sys.argv[1:] != ["--self-test"]:
        for name in sorted(ALL):
            print(f"{name}={'true' if name in selected else 'false'}")
