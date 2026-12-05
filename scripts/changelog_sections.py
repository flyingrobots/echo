#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
# © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
"""Extract PR `## Changelog` sections, check PR bodies and render release sections.

Usage:
  changelog_sections.py check
      Read the PR body from $PR_BODY, the changed paths (one per line) from
      $CHANGED_FILES, the head branch from $HEAD_REF and the PR creation time
      from $PR_CREATED_AT, and the head and base repositories from $HEAD_REPO and
      $BASE_REPO; exit 1 when the `## Changelog` section is missing or
      empty, or when the PR edits CHANGELOG.md.
  changelog_sections.py release FROM TO VERSION [--date YYYY-MM-DD] [--write]
      List the PRs merged on the first-parent line FROM..TO, extract their
      `## Changelog` sections with `gh`, and print the release section, or
      fold it into CHANGELOG.md with --write.
"""
from __future__ import annotations

import datetime
import json
import os
import re
import subprocess
import sys
from pathlib import Path
from typing import List, NamedTuple, Optional, Sequence, Tuple

MISSING, EMPTY, NONE, ENTRY, MALFORMED = "missing", "empty", "none", "entry", "malformed"

# PRs created before this instant keep their CHANGELOG.md edits (transition rule).
# Set to the merge time (UTC) of the PR that introduced this check, in its final
# commit before merging.
EDIT_CUTOFF = "2026-12-06T00:00:00Z"
RELEASE_BRANCH_PREFIX = "release/"

_HEADING = re.compile(r"^##\s+changelog\s*$", re.IGNORECASE)
_NEXT_HEADING = re.compile(r"^#{1,2}\s")
_ANY_HEADING = re.compile(r"^ {0,3}#{1,6}\s")
_COMMENT = re.compile(r"<!--.*?-->", re.DOTALL)
_NONE = re.compile(r"^none:\s*(.*)$", re.IGNORECASE | re.DOTALL)
_UNRELEASED = re.compile(r"^## \[?Unreleased\]?[ \t]*$", re.IGNORECASE | re.MULTILINE)
_NEXT_RELEASE = re.compile(r"^## ", re.MULTILINE)
_MERGE_SUBJECT = re.compile(r"^Merge pull request #(\d+) ")
_SQUASH_SUBJECT = re.compile(r"\(#(\d+)\)\s*$")
_LIST_ITEM = re.compile(r"^((?:[-*+]|\d+[.)])\s+)(.*)$")
_FENCE_OPEN = re.compile(r"^ {0,3}(`{3,}|~{3,})")


class Section(NamedTuple):
    kind: str
    text: str


class MergedPr(NamedTuple):
    number: int
    body: Optional[str]  # None when the PR could not be read


def _outside_fences(lines: Sequence[str]) -> List[bool]:
    """Mark each line True when it is outside fenced code (CommonMark fences; fence lines count as inside)."""
    return _scan_fences(lines)[0]


def _scan_fences(lines: Sequence[str]) -> Tuple[List[bool], bool]:
    """Return the outside-fence marks and whether a fence is still open after the last line."""
    marks: List[bool] = []
    fence = ""
    for line in lines:
        if not fence:
            opener = _FENCE_OPEN.match(line)
            fence = opener.group(1) if opener else ""
            marks.append(not opener)
            continue
        marks.append(False)
        close = re.match(r"^ {0,3}(" + re.escape(fence[0]) + r"{%d,})\s*$" % len(fence), line)
        if close:
            fence = ""
    return marks, bool(fence)


def extract(body: str) -> Section:
    """Return the PR body's `## Changelog` section, classified."""
    lines = _COMMENT.sub("", body.replace("\r\n", "\n")).split("\n")
    outside = _outside_fences(lines)
    start = next((i for i, line in enumerate(lines) if outside[i] and _HEADING.match(line)), None)
    if start is None:
        return Section(MISSING, "")
    end = next(
        (i for i in range(start + 1, len(lines)) if outside[i] and _NEXT_HEADING.match(lines[i])), len(lines)
    )
    body_lines = lines[start + 1 : end]
    text = re.sub(r"\n{3,}", "\n\n", "\n".join(line.rstrip() for line in body_lines).strip("\n"))
    if not text.strip():
        return Section(EMPTY, "")
    if _scan_fences(body_lines)[1]:
        return Section(MALFORMED, "an unclosed code fence")
    if "<!--" in text:
        return Section(MALFORMED, "an unterminated `<!--` comment")
    if any(outside[start + 1 + i] and _ANY_HEADING.match(line) for i, line in enumerate(body_lines)):
        return Section(MALFORMED, "a heading inside the section")
    none = _NONE.match(text.strip())
    if none:
        reason = none.group(1).strip()
        if "\n\n" in reason or any(_LIST_ITEM.match(line) for line in reason.split("\n")):
            return Section(MALFORMED, "entries after `none:`")
        return Section(NONE, reason) if reason else Section(EMPTY, "")
    return Section(ENTRY, text)


def check_message(section: Section) -> Optional[str]:
    """Return why a PR body fails the changelog check, or None when it passes."""
    if section.kind == MISSING:
        return "The PR description is missing a `## Changelog` section (a line reading exactly `## Changelog`)."
    if section.kind == EMPTY:
        return "The `## Changelog` section is empty: describe the change, or write `none: <reason>`."
    if section.kind == MALFORMED:
        return f"The `## Changelog` section has {section.text}; `none: <reason>` must be the whole section."
    return None


def edit_message(
    changed: Sequence[str], head_ref: str, created_at: str, cutoff: str = EDIT_CUTOFF, same_repo: bool = False
) -> Optional[str]:
    """Return why a PR may not edit CHANGELOG.md, or None when the edit is allowed or absent.

    A release branch is exempt only when it lives in the base repository (not a fork),
    where only collaborators with push access can create it.
    """
    release = same_repo and head_ref.startswith(RELEASE_BRANCH_PREFIX)
    if "CHANGELOG.md" not in changed or release or ("" < created_at < cutoff):
        return None
    return (
        "This PR edits CHANGELOG.md. Describe the change in the PR description's `## Changelog` "
        "section instead; the release process writes CHANGELOG.md from those sections."
    )


def pr_numbers(subjects: Sequence[str]) -> List[int]:
    """Return the PR numbers named by merge-commit or squash-commit subjects, in order."""
    numbers = []
    for subject in subjects:
        match = _MERGE_SUBJECT.match(subject) or _SQUASH_SUBJECT.search(subject)
        if match:
            numbers.append(int(match.group(1)))
    return numbers


def _blocks(text: str) -> List[List[str]]:
    """Split on blank lines outside fenced code; a fenced block is never split."""
    lines = text.split("\n")
    blocks: List[List[str]] = [[]]
    for line, out in zip(lines, _outside_fences(lines)):
        if out and not line.strip():
            blocks.append([])
        else:
            blocks[-1].append(line)
    return [block for block in blocks if block]


def _indent(lines: Sequence[str]) -> List[str]:
    return ["  " + line if line else "" for line in lines]


def _render_entry(number: int, text: str) -> List[str]:
    """Render one PR's entry; the `(#N)` reference opens each top-level item, never inside code."""
    ref = f"(#{number})"
    out: List[str] = []
    for block in _blocks(text):
        item = _LIST_ITEM.match(block[0])
        if item:
            for line in block:
                top = _LIST_ITEM.match(line)
                out.append(f"{top.group(1)}{ref} {top.group(2)}" if top else line)
        elif out:
            out.append("")
            out.extend(_indent(block))
        elif _FENCE_OPEN.match(block[0]):
            out.extend([f"- {ref}", ""] + _indent(block))
        else:
            out.append(f"- {ref} {block[0]}")
            out.extend(_indent(block[1:]))
    return out


def render_release(version: str, date: str, prs: Sequence[MergedPr]) -> Tuple[str, List[int]]:
    """Render the release section; return it with the PRs lacking a valid section."""
    entries: List[str] = []
    missing: List[int] = []
    for pr in prs:
        section = extract(pr.body) if pr.body is not None else Section(MISSING, "")
        if section.kind == ENTRY:
            entries.extend(_render_entry(pr.number, section.text))
        elif section.kind != NONE:
            missing.append(pr.number)
    heading = f"## [{version}] - {date}\n"
    return (heading + "\n" + "\n".join(entries) + "\n" if entries else heading), missing


def insert_release(changelog: str, section: str) -> str:
    """Put the release section under an emptied Unreleased heading, folding legacy Unreleased text in."""
    if not changelog.endswith("\n"):
        changelog += "\n"
    release_heading, _, entries = section.partition("\n")
    entries = entries.strip("\n")
    version = release_heading.split("]")[0] + "]"
    existing = re.search("^" + re.escape(version) + ".*$", changelog, re.MULTILINE)
    if existing is not None:
        # A release-prep scaffold already wrote this heading: put the entries first under it.
        if existing.group(0).rstrip() != release_heading.rstrip():
            raise ValueError(f"CHANGELOG.md has `{existing.group(0)}`, not `{release_heading}`: pass its --date")
        cut = existing.end() + 1
        following = _NEXT_RELEASE.search(changelog, cut)
        if entries and entries in changelog[cut : following.start() if following else len(changelog)]:
            raise ValueError(f"`{release_heading}` already holds these entries; write them once")
        return changelog[:cut] + ("\n" + entries + "\n" if entries else "") + changelog[cut:]
    heading = _UNRELEASED.search(changelog)
    if heading is None:
        raise ValueError("CHANGELOG.md has no `## Unreleased` heading")
    body_start = heading.end() + 1
    following = _NEXT_RELEASE.search(changelog, body_start)
    body_end = following.start() if following else len(changelog)
    legacy = changelog[body_start:body_end].strip("\n")
    parts = [release_heading] + ([entries] if entries else []) + ([legacy] if legacy else [])
    release = "\n\n".join(parts) + "\n"
    tail = changelog[body_end:]
    return changelog[:body_start] + "\n" + release + ("\n" + tail if tail else "")


def _git_subjects(base: str, head: str) -> List[str]:
    out = subprocess.run(
        ["git", "log", "--first-parent", "--format=%s", "--reverse", f"{base}..{head}"],
        check=True, capture_output=True, text=True,
    ).stdout
    return out.splitlines()


def _pr_body(number: int) -> Optional[str]:
    result = subprocess.run(["gh", "pr", "view", str(number), "--json", "body"], capture_output=True, text=True)
    if result.returncode != 0:
        return None  # e.g. a squash-style subject that names an issue, not a PR
    return json.loads(result.stdout)["body"] or ""


def _release(args: List[str]) -> int:
    if len(args) < 3:
        print(__doc__, file=sys.stderr)
        return 2
    base, head, version = args[:3]
    if "--date" in args and args.index("--date") + 1 >= len(args):
        print("--date needs a YYYY-MM-DD value", file=sys.stderr)
        return 2
    date = args[args.index("--date") + 1] if "--date" in args else datetime.date.today().isoformat()
    prs = [MergedPr(n, _pr_body(n)) for n in pr_numbers(_git_subjects(base, head))]
    section, missing = render_release(version, date, prs)
    for number in missing:
        print(f"warning: #{number} has no valid `## Changelog` section; not rendered", file=sys.stderr)
    if "--write" in args:
        path = Path("CHANGELOG.md")
        path.write_text(insert_release(path.read_text(), section))
    else:
        sys.stdout.write(section)
    return 0


def main(argv: List[str]) -> int:
    if argv[:1] == ["check"]:
        env = os.environ.get
        changed = [line.strip() for line in env("CHANGED_FILES", "").splitlines() if line.strip()]
        messages = [
            m
            for m in (
                check_message(extract(env("PR_BODY", ""))),
                edit_message(
                    changed,
                    env("HEAD_REF", ""),
                    env("PR_CREATED_AT", ""),
                    same_repo=env("HEAD_REPO", "") != "" and env("HEAD_REPO") == env("BASE_REPO"),
                ),
            )
            if m
        ]
        for message in messages:
            print(f"::error::{message}")
        if not messages:
            print("PR description has a valid `## Changelog` section and CHANGELOG.md is untouched.")
        return 1 if messages else 0
    if argv[:1] == ["release"]:
        return _release(argv[1:])
    print(__doc__, file=sys.stderr)
    return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
