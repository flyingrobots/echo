# SPDX-License-Identifier: Apache-2.0
# © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
"""Times the storage steps of one publication, without Echo.

    python3 -B measure_sync.py DIRECTORY [ROUNDS]

DIRECTORY has to exist. The files go into a new directory inside it, which is
left there. The ways take turns, so a slow phase of the disk reaches all of
them. The sizes are those of a save of a small file in an Echo log.
"""

import fcntl
import os
import statistics
import sys
import tempfile
import time

FRAMES, MARKER, BOUND = 5500, 269, 200


def sync(descriptor):
    # What Rust's File::sync_all asks for on macOS, and elsewhere.
    if hasattr(fcntl, "F_FULLFSYNC"):
        fcntl.fcntl(descriptor, fcntl.F_FULLFSYNC)
    else:
        os.fsync(descriptor)


def append(path, size, durable):
    descriptor = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_APPEND, 0o644)
    os.write(descriptor, os.urandom(size))
    if durable:
        sync(descriptor)
    os.close(descriptor)


def commit(root, durable=True):
    append(f"{root}/segment", FRAMES, False)
    append(f"{root}/segment", MARKER, durable)


def replace(root):
    descriptor = os.open(f"{root}/bound.tmp", os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o644)
    os.write(descriptor, os.urandom(BOUND))
    sync(descriptor)
    os.close(descriptor)
    os.rename(f"{root}/bound.tmp", f"{root}/bound")
    directory = os.open(root, os.O_RDONLY)
    sync(directory)
    os.close(directory)


def today(root):
    commit(root)


def replaced(root):
    commit(root)
    replace(root)


def second_file(root):
    commit(root)
    append(f"{root}/bounds", BOUND, True)


def group_of_eight(root):
    for number in range(8):
        commit(root, durable=number == 7)
    replace(root)


def save_today(root):
    commit(root)
    commit(root)


def save_published_twice(root):
    replaced(root)
    replaced(root)


def save_grouped(root):
    commit(root, durable=False)
    commit(root)
    replace(root)


def save_grouped_in_order(root):
    commit(root)
    commit(root)
    replace(root)

WAYS = {
    "append and sync (1 sync)": today,
    "and append to a second file (2 syncs)": second_file,
    "and replace a named frontier (3 syncs)": replaced,
    "eight commits, one sync, one replacement (3 syncs)": group_of_eight,
    "a save of two commits, as today (2 syncs)": save_today,
    "a save, one replacement (3 syncs)": save_grouped,
    "a save, a sync between, one replacement (4 syncs)": save_grouped_in_order,
    "a save, two replacements (6 syncs)": save_published_twice,
}


def main(parent, rounds="300"):
    root = tempfile.mkdtemp(prefix="wal-sync-", dir=parent)
    times = {name: [] for name in WAYS}
    for turn in range(int(rounds) + 5):
        for number, (name, way) in enumerate(WAYS.items()):
            place = f"{root}/{number}"
            os.makedirs(place, exist_ok=True)
            start = time.perf_counter_ns()
            way(place)
            if turn >= 5:  # the first rounds create the files
                times[name].append((time.perf_counter_ns() - start) / 1e6)
    print(f"{rounds} rounds, milliseconds: median, 90th percentile, largest")
    for name, values in times.items():
        values.sort()
        print(f"{statistics.median(values):8.2f} {values[int(len(values) * 0.9)]:8.2f} {values[-1]:8.2f}  {name}")


if __name__ == "__main__":
    if len(sys.argv) not in (2, 3):
        raise SystemExit(__doc__)
    main(*sys.argv[1:])
