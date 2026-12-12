#!/usr/bin/env python3
"""Remove old build folders and logs from target/ before a release build.

QA runs, release checks and agents each build into their own folder under
target/ (CARGO_TARGET_DIR=target/<name>), and every one holds a full copy
of the dependencies, so they pile up to hundreds of GB. This keeps the
current debug and release builds and everything that isn't build output
(screenshots, installers, release archives, tools, patches) and removes:

  - build folders: any folder in target/ other than debug and release that
    Cargo built into (Cargo's own CACHEDIR.TAG, .rustc_info.json or
    .fingerprint in it or one level down), including cross-compile folders;
  - folders that hold nothing but logs;
  - loose logs and scratch build files at the top of target/
    (.log, .txt, .pdb, .o).

Usage:
  python scripts/clean-build-output.py            remove them
  python scripts/clean-build-output.py --dry-run  only list what would go
  python scripts/clean-build-output.py --self-test
"""

import argparse
import os
import shutil
import sys
import tempfile
from pathlib import Path

KEEP = {"debug", "release"}
BUILD_MARKERS = ("CACHEDIR.TAG", ".rustc_info.json", ".fingerprint")
LOG_EXTENSIONS = {".log", ".txt"}
LOOSE_EXTENSIONS = LOG_EXTENSIONS | {".pdb", ".o"}


def is_link(path: Path) -> bool:
    # Never follow a symlink or junction out of target/.
    return path.is_symlink() or (hasattr(path, "is_junction") and path.is_junction())


def is_build_dir(path: Path) -> bool:
    # Only Cargo's own files count, so a folder merely named release/ or build/ is safe.
    levels = [path] + [child for child in path.iterdir() if child.is_dir() and not is_link(child)]
    return any((level / marker).exists() for level in levels for marker in BUILD_MARKERS)


def is_log_dir(path: Path) -> bool:
    files = [f for f in path.rglob("*") if f.is_file()]
    return bool(files) and all(f.suffix.lower() in LOG_EXTENSIONS for f in files)


def candidates(target: Path) -> list[Path]:
    found = []
    for entry in sorted(target.iterdir()):
        if is_link(entry) or entry.name in KEEP:
            continue
        if entry.is_dir() and (is_build_dir(entry) or is_log_dir(entry)):
            found.append(entry)
        elif entry.is_file() and entry.suffix.lower() in LOOSE_EXTENSIONS:
            found.append(entry)
    return found


def size_of(path: Path) -> int:
    if path.is_file():
        return path.stat().st_size
    total = 0
    for root, _dirs, files in os.walk(path):
        for name in files:
            try:
                total += os.lstat(os.path.join(root, name)).st_size
            except OSError:
                pass
    return total


def remove(path: Path, failures: list[str]) -> None:
    # A running program can hold files open on Windows; skip those and carry on.
    def note(_func, failed, _exc):
        failures.append(str(failed))

    if path.is_dir():
        if sys.version_info >= (3, 12):
            shutil.rmtree(path, onexc=note)
        else:
            shutil.rmtree(path, onerror=lambda f, p, e: note(f, p, e))
    else:
        try:
            path.unlink()
        except OSError:
            failures.append(str(path))


def clean(target: Path, dry_run: bool) -> tuple[list[Path], int, list[str]]:
    if not target.is_dir():
        return [], 0, []
    found = candidates(target)
    freed = 0
    failures: list[str] = []
    for path in found:
        size = size_of(path)
        if not dry_run:
            remove(path, failures)
            if path.exists():
                size -= size_of(path)
        freed += size
    return found, freed, failures


def human(size: int) -> str:
    for unit in ("B", "KB", "MB", "GB"):
        if size < 1024 or unit == "GB":
            return f"{size:.1f} {unit}" if unit != "B" else f"{size} B"
        size /= 1024
    return f"{size:.1f} GB"


def self_test() -> None:
    with tempfile.TemporaryDirectory() as tmp:
        target = Path(tmp) / "target"
        for folder in ["debug/deps", "release/deps", "codex/debug/.fingerprint",
                       "x86_64-unknown-linux-gnu/release/.fingerprint", "qa-build", "linux-test-logs", "theme-qa",
                       "release-archive", "signing-tools/7zip", "release-verification/release/build"]:
            (target / folder).mkdir(parents=True)
        (target / "farm-qa").mkdir()
        (target / "farm-qa" / "CACHEDIR.TAG").write_text("x")
        (target / "qa-build" / ".rustc_info.json").write_text("{}")
        (target / "release-verification/release/build/notes.md").write_text("kept")
        (target / "debug/deps/keep.rlib").write_bytes(b"x" * 10)
        (target / "release/deps/keep.rlib").write_bytes(b"x" * 10)
        (target / "codex/debug/old.rlib").write_bytes(b"x" * 100)
        (target / "linux-test-logs/a.log").write_text("log")
        (target / "theme-qa/shot.png").write_bytes(b"png")
        (target / "theme-qa/notes.txt").write_text("not only logs")
        (target / "release-archive/v1.json").write_text("{}")
        (target / "signing-tools/7zip/7z.exe").write_bytes(b"exe")
        for name in ["run.log", "tests.txt", "probe.pdb", "probe.o", "change.patch", "review.diff",
                     "probe.rs", "CACHEDIR.TAG", "Snekkie-Setup.exe"]:
            (target / name).write_text("x")

        listed, _, _ = clean(target, dry_run=True)
        assert (target / "codex").exists(), "a dry run removes nothing"
        found, freed, failures = clean(target, dry_run=False)
        assert listed == found and not failures and freed >= 100, (listed, found, failures, freed)

        gone = {"codex", "x86_64-unknown-linux-gnu", "qa-build", "farm-qa", "linux-test-logs",
                "run.log", "tests.txt", "probe.pdb", "probe.o"}
        kept = {"debug", "release", "theme-qa", "release-archive", "signing-tools", "release-verification",
                "change.patch",
                "review.diff", "probe.rs", "CACHEDIR.TAG", "Snekkie-Setup.exe"}
        left = {p.name for p in target.iterdir()}
        assert not (gone & left), f"should be removed: {gone & left}"
        assert kept <= left, f"should be kept: {kept - left}"
        assert (target / "debug/deps/keep.rlib").exists() and (target / "release/deps/keep.rlib").exists()
        assert clean(Path(tmp) / "missing", dry_run=False) == ([], 0, []), "no target/ is fine"
    print("self-test passed")


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--dry-run", action="store_true", help="only list what would be removed")
    parser.add_argument("--self-test", action="store_true", help="run the built-in test and exit")
    parser.add_argument("--target", type=Path, default=Path(__file__).resolve().parent.parent / "target",
                        help="the target folder to clean (default: this repository's target/)")
    args = parser.parse_args()
    if args.self_test:
        self_test()
        return 0

    found, freed, failures = clean(args.target, args.dry_run)
    verb = "Would remove" if args.dry_run else "Removed"
    for path in found:
        print(f"  {verb.lower()} {path.relative_to(args.target)}")
    print(f"{verb} {len(found)} old build folders and logs from {args.target} ({human(freed)}).")
    if failures:
        # Usually a running Snekkie or test still has the file open.
        print(f"{len(failures)} files were in use and stayed; close what uses them and run this again.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
