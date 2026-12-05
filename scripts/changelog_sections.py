#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
# © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
"""Extract PR `## Changelog` sections, check PR bodies and render release sections."""
MISSING, EMPTY, NONE, ENTRY = "missing", "empty", "none", "entry"


def extract(body):
    raise NotImplementedError


def check_message(section):
    raise NotImplementedError


def pr_numbers(subjects):
    raise NotImplementedError


class MergedPr:
    def __init__(self, number, body):
        raise NotImplementedError


def render_release(version, date, prs):
    raise NotImplementedError


def insert_release(changelog, section):
    raise NotImplementedError
