#!/usr/bin/env python3
"""Inventory a quiescent .cell directory without following links or opening a session."""

import argparse
from collections import Counter, defaultdict
import json
from pathlib import Path
import stat


def category(relative):
    parts = relative.parts
    if not parts:
        return "project_root"
    if parts[0] == "Content":
        return "content"
    if parts[0] != ".cell" or len(parts) == 1:
        return "root_metadata"
    if parts[1] in {"objects", "segments", "pack-index", "publish-plans", "creation-plans", "journal", "refs", "packs", "indexes"}:
        return parts[1]
    return "internal_metadata"


def disk_usage(root):
    if root.suffix != ".cell" or not (root / "project.json").is_file():
        raise ValueError(f"expected an extracted .cell project directory: {root}")
    head = root / ".cell" / "HEAD.json"
    initial_head = head.read_bytes()
    groups = defaultdict(Counter)
    inodes = set()
    shared_allocation = 0
    pending = [root]
    while pending:
        path = pending.pop()
        info = path.lstat()
        counts = groups[category(path.relative_to(root))]
        allocated = info.st_blocks * 512
        inode = (info.st_dev, info.st_ino)
        if inode in inodes:
            shared_allocation += allocated
        inodes.add(inode)
        if stat.S_ISDIR(info.st_mode):
            counts["directories"] += 1
            counts["directory_allocated_bytes"] += allocated
            pending.extend(path.iterdir())
        elif stat.S_ISREG(info.st_mode):
            counts["files"] += 1
            counts["file_logical_bytes"] += info.st_size
            counts["file_allocated_bytes"] += allocated
        else:
            counts["other_entries"] += 1
            counts["other_allocated_bytes"] += allocated
    if head.read_bytes() != initial_head:
        raise ValueError("project HEAD changed during inventory")
    totals = sum(groups.values(), Counter())
    allocated = sum(value for key, value in totals.items() if key.endswith("_allocated_bytes"))
    return {
        "groups": groups,
        "totals": totals,
        "allocated_bytes_unique_inodes": allocated - shared_allocation,
        "hard_link_duplicate_bytes": shared_allocation,
    }


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("project", type=Path)
    args = parser.parse_args()
    print(json.dumps(disk_usage(args.project.resolve()), indent=2, sort_keys=True))
