#!/usr/bin/env python3
"""Replay the frozen course through document-scoped Project Commands."""
import argparse
import json
import os
from pathlib import Path
import stat
import subprocess
import uuid

from packed_course_recipe import (COLD_CONTINUATION, Identity, SAVE_PHASES, compare_saved_body, course_shape,
                                  encode, load_recipe, require, session, write)


def disk_use(project):
    files = 0
    directories = 0
    logical = 0
    allocated = 0
    seen = set()
    for path in [project, *project.rglob("*")]:
        entry = path.lstat()
        key = (entry.st_dev, entry.st_ino)
        if key in seen:
            continue
        seen.add(key)
        if stat.S_ISREG(entry.st_mode):
            files += 1
            logical += entry.st_size
        else:
            require(stat.S_ISDIR(entry.st_mode), f"unexpected file type in project: {path}")
            directories += 1
        allocated += entry.st_blocks * 512
    return {"files": files, "directories": directories, "logical_file_bytes": logical,
            "allocated_bytes_including_directories": allocated}


def replay(args):
    header, rows = load_recipe(args.recipe, args.sha256)
    args.output.mkdir()
    project = args.output / "Reader.cell"
    create = [args.cli, "--project", project, "--name", header["project_name"],
              "--json", "project", "create"]
    with (args.output / "create.json").open("xb") as stdout, (args.output / "create.stderr.log").open("xb") as stderr:
        subprocess.run(create, env=dict(os.environ, CELL_USER_DATA_PATH=str(args.output / "user-state")),
                       check=True, stdout=stdout, stderr=stderr)
    ids = Identity()
    asset = None
    doc_offset = None
    applied = 0
    verified_noops = 0
    snapshots = {}
    disk_at_saves = {}
    with (args.output / "commands.jsonl").open("x", buffering=1) as log:
        for start, stop in zip([0, *header["cold_cuts"]], [*header["cold_cuts"], len(rows)]):
            with session(args.session, project, args.output, f"writer-{start}-{stop}",
                         crash_after_recovery=stop == COLD_CONTINUATION) as rpc:
                def call(op, **kwargs):
                    reply = rpc(op, **kwargs)
                    require("error" not in reply, (op, kwargs.get("command_id"), reply))
                    if op in ("command", "save"):
                        # The client owns the observed receipt before releasing its durable copy.
                        log.write(encode({"observed":reply})+"\n")
                        log.flush()
                        os.fsync(log.fileno())
                        receipt = reply["receipt"]
                        if confirmation := reply["confirmation"]:
                            synced = rpc("flush")
                            require(synced.get("synced") == receipt["revision"], synced)
                            ack = rpc("acknowledge", confirmation=confirmation)
                            require(ack.get("status") == "acknowledged", ack)
                        return receipt
                    return reply

                state = call("state")
                expected = state["author"]
                if start == 0:
                    require(expected == state["saved"] == 0, state)
                    ids.pair_text(rows[0]["edits"][0]["command"]["parent"]["id"], state["project"])
                else:
                    require(expected == state["synced"] == snapshots[start]["sequence"], state)
                    for op in ["document", "saved_document"]:
                        actual = call(op, asset=asset)
                        require(actual["hash"] == snapshots[start][op], (start, op, actual["hash"]))
                        if op == "document":
                            require(actual["history"]["undo_len"] == actual["history"]["redo_len"] == 0,
                                    actual["history"])
                for row in rows[start:stop]:
                    for edit in row["edits"]:
                        old = edit["result"]
                        cmd = ids.translate(edit["command"])
                        if cmd["command"] == "apply_semantic_action":
                            req = cmd["request"]
                            if req.get("expected_revision") is not None:
                                req["expected_revision"] += doc_offset
                        bound = dict(command=cmd, revision=expected, command_id=old["command_id"])
                        log.write(encode({"row":row["sequence"], "request":bound})+"\n")
                        result = call("command", **bound)
                        log.write(encode({"row":row["sequence"], "result":result})+"\n")
                        require(result["command_id"] == old["command_id"] and not result["diagnostics"], result)
                        changed = bool(old["changes"])
                        require(result["status"] == ("accepted_in_session" if changed else "validated"), result)
                        require(result["revision"] == expected + int(changed), result)
                        expected = result["revision"]
                        changes = json.loads(json.dumps(old["changes"]))
                        for change in changes:
                            if change["change"] == "semantic":
                                for key in ("before_author_revision","after_author_revision"):
                                    change[key] += doc_offset
                        require(len(changes) == len(result["diff"]["changes"]), (changes,result["diff"]))
                        ids.receipt({"changes":changes}, {"changes":result["diff"]["changes"]})
                        applied += 1
                        verified_noops += not changed
                        require(call("flush")["synced"] == expected, expected)
                        if asset is None:
                            asset = result["diff"]["changes"][0]["entry"]["key"]["id"]
                            body = call("document", asset=asset)
                            old_initial = rows[2]["edits"][0]["command"]["request"]
                            ids.pair_text(old_initial["target"]["identity"]["path"].split("/")[-1], body["body"]["root"])
                            doc_offset = body["baseline"]["document_revision"] - old_initial["expected_revision"]
                    if row["save"] is not None:
                        save = call("save", revision=expected)
                        expected = save["revision"]
                        state = call("state")
                        require(state["author"] == state["synced"] == state["saved"] == expected and not state["dirty"], state)
                        phase = SAVE_PHASES[row["sequence"]]
                        disk_at_saves[phase] = disk_use(project)
                        log.write(encode({"save":phase,"result":save,"disk":disk_at_saves[phase]})+"\n")
                latest = call("document", asset=asset)
                saved = call("saved_document", asset=asset)
                if stop == COLD_CONTINUATION:
                    state = call("state")
                    require(state["author"] == state["synced"] == expected and state["saved"] < expected,
                            "crash cut must have committed unsaved work")
                    require(latest["hash"] != saved["hash"], "crash cut must distinguish author from Saved")
                snapshots[stop] = {"sequence":expected,"document":latest["hash"],"saved_document":saved["hash"]}
                write(args.output / f"checkpoint-{stop}.json",snapshots[stop])
                if stop == len(rows):
                    compare_saved_body(header["saved_author"], saved["body"], ids)
                    require(latest["hash"] == saved["hash"], "final Saved differs from author")
                    require(latest["history"]["undo_len"] == 100, latest["history"])
                    for action in header["terminal_history"]:
                        result = call("command", command={"command":action}, asset=asset, revision=expected,
                                      command_id="projectcmd:"+str(uuid.uuid4()))
                        require(result["status"] == "accepted_in_session", result)
                        expected = result["revision"]
                        require(call("flush")["synced"] == expected, result)
                    restored = call("document", asset=asset)
                    require(restored["body"] == saved["body"], "redo failed to restore the complete saved work")
                    call("save",revision=expected)
                    call("close_view", asset=asset)
        with session(args.session, project, args.output, "organize") as organizer:
            before = disk_use(project)
            maintenance = organizer("compact")
            require("error" not in maintenance and not maintenance.get("deferred_for_readers"), maintenance)
        with session(args.session, project, args.output,"final-cold","read") as read:
            final = read("document",asset=asset)
            saved = read("saved_document",asset=asset)
            require(final["history"]["undo_len"] == final["history"]["redo_len"] == 0,final["history"])
            require(final["body"] == saved["body"], "final cold read differs from Saved")
            compare_saved_body(header["saved_author"], final["body"], ids)
        titles = [node["id"] for node in final["body"]["nodes"]
                  if node["content"].get("text") == "二次函数实验" and node["content"].get("tag") == "Button"]
        require(len(titles) == 1, "first-edit target is ambiguous")
        write(args.output / "target.json", {"kind":"ui.widget", "identity":{"identity":"document_path",
              "document":asset.removeprefix("asset:"), "path":"ui/widget/"+titles[0]}})
        after = disk_use(project)
        write(args.output / "allocation.json", {"at_saves": disk_at_saves, "before_last_maintenance": before,
              "after_final_close": after, "maintenance": maintenance})
        write(args.output / "result.json",{"commands":applied,"noops":verified_noops,"asset":asset,
                "project":state["project"],"document_revision_offset":doc_offset,"final_baseline":final["baseline"],"body_hash":final["hash"],
                "course":course_shape(final["body"]),"saved_equals_author":True, "disk":after,
                "recovered_after_sigkill":True, "cleared_history_on_close":True})
        require(after["allocated_bytes_including_directories"] <= 8 * 1024 * 1024,
                f"compacted project exceeds 8 MiB: {after}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for arg in ("recipe", "cli", "session", "output"):
        parser.add_argument(arg, type=lambda value: Path(value).resolve())
    parser.add_argument("sha256")
    replay(parser.parse_args())
