#!/usr/bin/env python3
"""Audit staged files or committed Git objects without printing matched values."""
import argparse
from pathlib import Path, PurePosixPath
import re
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]
PRIVATE_ENDINGS = {".vault", ".age", ".keychain", ".keychain-db", ".pem", ".key", ".p12",
                   ".mobileprovision", ".ipa", ".log", ".jpg", ".jpeg", ".png", ".heic", ".mov"}
RULES = {
    "private-key": rb"-----BEGIN (?:[A-Z0-9]+ )*PRIVATE KEY-----",
    "access-token": rb"(?:gh[pousr]_[A-Za-z0-9]{30,}|github_pat_[A-Za-z0-9_]{40,}|sk-(?:proj-|svcacct-)?[A-Za-z0-9_-]{30,}|AKIA[A-Z0-9]{16})",
    "bot-token": rb"\b\d{7,12}:[A-Za-z0-9_-]{35,}\b",
    "credential-in-url": rb"://[^\s/@:'\"]+:[^\s/@'\"]+@",
    "personal-home-path": rb"(?:\x2fUsers/[^\s/'\"$]+/|[A-Za-z]:\\Users\\[^\s\\]+\\)",
    "mobile-number": rb"\b01[016789]-\d{3,4}-\d{4}\b",
    "device-identifier": rb"\b[0-9a-fA-F]{8}-[0-9a-fA-F]{16}\b",
    "email-address": rb"\b[A-Za-z0-9._%+\-]+@(?!users\.noreply\.github\.com\b)[A-Za-z0-9.-]+\.[A-Za-z]{2,}\b",
}


def git(*args):
    return subprocess.check_output(["git", *args], cwd=ROOT)


def findings(path, data):
    file = PurePosixPath(path)
    if (file.suffix.lower() in PRIVATE_ENDINGS or file.name.lower().startswith(".env")
            or any(part.lower() in {"secrets", ".phone-lock", ".ssh"} for part in file.parts)):
        yield "private-file"
    if b"\x00" in data:
        yield "unreviewed-binary"
    if path == "tests/test_harness.py":
        # This exact repeated-digit ID is a documented synthetic fixture.
        data = data.replace(b"11111111-" + b"1111111111111111", b"")
    for name, pattern in RULES.items():
        if re.search(pattern, data):
            yield name


def entries(raw):
    for item in raw.split(b"\0"):
        if item:
            meta, path = item.split(b"\t", 1)
            columns = meta.split()
            if len(columns) == 3:
                oid = columns[2] if columns[1] == b"blob" else columns[1]
                yield path.decode("utf-8", "replace"), oid.decode()


def audit(refs, staged):
    if staged:
        blobs = set(entries(git("ls-files", "--stage", "-z")))
        commits = []
    else:
        commits = git("rev-list", *(refs or ["--all"])).decode().splitlines()
        blobs = set()
        for commit in commits:
            blobs.update(entries(git("ls-tree", "-r", "-z", commit)))
    found = set()
    for path, oid in sorted(blobs):
        for rule in findings(path, git("cat-file", "blob", oid)):
            found.add((path, rule))
    for commit in commits:
        metadata = git("show", "-s", "--format=%ae%x00%ce%x00%B", commit)
        author, committer, message = metadata.split(b"\0", 2)
        if any(not re.fullmatch(rb"[A-Za-z0-9_+.-]+@users\.noreply\.github\.com", address)
               for address in (author, committer)):
            found.add((commit[:12], "commit-email"))
        for rule in findings(commit[:12], message):
            found.add((commit[:12], rule))
    return found, len(blobs), len(commits)


def main():
    parser = argparse.ArgumentParser()
    modes = parser.add_mutually_exclusive_group(required=True)
    for mode in ("staged", "history", "push"):
        modes.add_argument("--" + mode, action="store_true")
    args = parser.parse_args()
    refs = []
    if args.push:
        for line in sys.stdin:
            _, oid, _, _ = line.split()
            if not re.fullmatch(r"[a-f0-9]{40,64}", oid):
                return 1
            if set(oid) != {"0"}:
                refs.append(oid)
        if not refs:
            return 0
    found, blobs, commits = audit(refs, args.staged)
    for path, rule in sorted(found):
        print(f"{path}: {rule}", file=sys.stderr)
    print(f"Public audit: {blobs} file versions, {commits} commits, {len(found)} findings.")
    return int(bool(found))


if __name__ == "__main__":
    sys.exit(main())
