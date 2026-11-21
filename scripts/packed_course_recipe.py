#!/usr/bin/env python3
"""Freeze and replay the delivered Parabola course through Project Commands."""

import argparse
from contextlib import contextmanager
import gzip
import hashlib
import json
import os
from pathlib import Path
import re
import select
import signal
import subprocess
import tempfile
import time


RECIPE_VERSION = 1
FINAL_SEQUENCE = 3580
INTENT_SHA256 = "6bf86617a43f37e93f280f4e4e4d994e928de2b79e1fbac0d7dd48bdc7cdfe46"
SAVED_BODY_SHA256 = "346568339266e137db4bbe358fb03a085fd5dcad651e05a619d532bc4c68222c"
COLD_CONTINUATION = 2873
CUT_AUTHOR_SHA256 = "30f65be879d98f68816f55b6ad43ee6eb9b120aeb63223d165fe35092f234ce2"
CUT_SAVED_SHA256 = "9504b3a257a27d3f0aa78dbb5483cae5da512f1a9794743a38c16bd14515f853"
REOPEN = {453, 2873}
SAVE_PHASES = {200: "ui_tree", 443: "plot_curves", 453: "plot_recovery_anchor", 3580: "final"}
UUID = re.compile(r"[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}")
RECORD_HASH = re.compile(r"(?<=ui/authoring-records/)[0-9a-f]{64}$")
HISTORY_FIELDS = ("undo_len", "redo_len", "can_undo", "can_redo")
EXTERNS = {"cell_id", "cell_project", "cell_storage", "db", "pollster", "serde_json", "ui_editor", "blueprint_editor"}


def require(condition, message):
    if not condition:
        raise ValueError(message)


def read(path):
    return json.loads(path.read_bytes())


def encode(value):
    return json.dumps(value, sort_keys=True, ensure_ascii=False, separators=(",", ":"))


def write(path, value):
    path.write_text(json.dumps(value, ensure_ascii=False, indent=2, sort_keys=True) + "\n")


def sha256(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def freeze(args):
    require(sha256(args.intent) == INTENT_SHA256, "unexpected course source intent")
    edit, saved, flushed, rejections = {}, {}, {}, []
    for name in ("author", "plot-anchor", "cold-author", "final-author-reconciled"):
        directory = args.source / name
        for file in sorted(directory.glob("command-*.json")):
            row = read(file)
            result = row["result"]
            source, target = result["from"], result["to"]
            require(row["expected"] == source, file)
            if result["status"] == "rejected":
                require(source == target and not result["changes"], file)
                rejections.append({"sequence": source["seq"], "diagnostics": result["diagnostics"]})
                continue
            require(result["status"] == "accepted_in_session" and target["session"] == source["session"], file)
            if source == target:
                require(not result["changes"], file)
            else:
                require(target["seq"] == source["seq"] + 1 and target["seq"] not in edit, file)
            edit.setdefault(target["seq"], []).append({"command": row["command"], "label": row["label"], "result": result})
        for file in sorted(directory.glob("save-*.json")):
            row = read(file)
            sequence = row["expected_cursor"]["seq"]
            require(row["history_policy"] == "preserve" and sequence not in saved, file)
            require(row["after_cursor"] == row["expected_cursor"] and row["after_history"] == row["before_history"], file)
            saved[sequence] = {"before": row["expected_revision"], "after": row["after_revision"],
                               "history": row["after_history"], "status": row["result"]["command"]["status"],
                               "changes": [item["change"] for item in row["result"]["command"]["diff"]["changes"]]}
        for file in sorted(directory.glob("flush-*.json")):
            row = read(file)
            before, after = row["before_cursor"], row["after_cursor"]
            require(before == after and row["result"]["recovery_synced_seq"] == after["seq"], file)
            flushed.setdefault(after["seq"], set()).add(row["before_revision"])
    require(set(edit) == set(range(1, FINAL_SEQUENCE + 1)), "incomplete command trace")
    require(set(saved) == set(SAVE_PHASES), "unexpected Preserve Save boundaries")
    require({row["sequence"] for row in rejections} == REOPEN, "unexpected recovery boundaries")
    expected_path = args.source / "final-author-reconciled" / "expected-author.json"
    require(sha256(expected_path) == SAVED_BODY_SHA256, "unexpected delivered Saved content")
    expected = read(expected_path)
    before = {"version": RECIPE_VERSION, "project_name": read(args.intent)["project_name"],
              "intent_sha256": INTENT_SHA256, "course_body_sha256": SAVED_BODY_SHA256,
              "cold_cuts": sorted(REOPEN), "terminal_history": ["undo", "redo"],
              "historical_rejections": rejections, "saved_author": expected}
    args.output.parent.mkdir(exist_ok=True, parents=True)
    with args.output.open("xb") as target, gzip.GzipFile(fileobj=target, mode="wb", mtime=0, filename="") as archive:
        archive.write((encode(before) + "\n").encode())
        for sequence in range(1, FINAL_SEQUENCE + 1):
            row = {"sequence": sequence, "edits": edit[sequence], "flush": sorted(flushed.get(sequence, ())),
                   "save": saved.get(sequence)}
            archive.write((encode(row) + "\n").encode())
    print(f"{sha256(args.output)}  {args.output}")


def normalize_membership(rows):
    """Compare the committed neighbor relation of an ordered multi-record Diff."""
    decoded = []
    for row in rows:
        # All definition records are formal UI authoring witnesses encoded as text.
        if row.get("property") != "ui.authoring_record":
            decoded.append((row, None, None))
            continue
        before = json.loads(row["before"]["value"])
        after = json.loads(row["after"]["value"])
        decoded.append((row, before, after))

    def insert(in_order, side):
        touched = {}
        for _, *images in in_order:
            if images[0] is None:
                continue
            present, other = images[side], images[1 - side]
            edge = present["path"][-1]
            value = present["record"].get("value")
            if (edge["kind"] != "blueprint" or other["record"]["presence"] != "missing"
                    or not isinstance(value, dict) or not {"previous", "next"} <= value.keys()):
                continue
            key = edge["value"]
            left, right = value["previous"], value["next"]
            previous, following = touched.get(encode(left)), touched.get(encode(right))
            if previous is not None:
                require(previous["next"] == right, "ordered birth Diff does not address its previous record")
                previous["next"] = key
            if following is not None:
                require(following["previous"] == left, "ordered birth Diff does not address its next record")
                following["previous"] = key
            touched[encode(key)] = value

    insert(decoded, 1)
    insert(reversed(decoded), 0)
    return [row if before is None else {**row, "before": {**row["before"], "value": encode(before)},
             "after": {**row["after"], "value": encode(after)}} for row, before, after in decoded]


class Identity:
    def __init__(self):
        self.forward = {}
        self.reverse = {}
        self.added = []

    def bind(self, old, new):
        if old in self.forward:
            require(self.forward[old] == new, f"inconsistent identity: {old} -> {new}")
            return
        require(new not in self.reverse, f"multiple roles for actual identity: {new}")
        self.forward[old] = new
        self.reverse[new] = old
        self.added.append(old)

    def reset(self, mark):
        while len(self.added) > mark:
            old = self.added.pop()
            self.reverse.pop(self.forward.pop(old))

    def translate(self, value):
        if isinstance(value, dict):
            return {self.translate(key): self.translate(item) for key, item in value.items()}
        if isinstance(value, list):
            return [self.translate(item) for item in value]
        if isinstance(value, str):
            return UUID.sub(lambda m: self.forward.get(m[0], m[0]), value)
        return value

    def pair_text(self, before, after):
        # The domain receipt encodes each complete before/after authoring row as JSON text.
        if before.startswith("{") and after.startswith("{"):
            try:
                parsed = (json.loads(before), json.loads(after))
            except json.JSONDecodeError:
                pass
            else:
                self.pair(*parsed)
                return
        # This derived address changes when a logical record path contains a new persistent ID.
        before = RECORD_HASH.sub("<record path digest>", before)
        after = RECORD_HASH.sub("<record path digest>", after)
        require(UUID.sub("<id>", before) == UUID.sub("<id>", after), (before, after))
        for old, new in zip(UUID.findall(before), UUID.findall(after), strict=True):
            self.bind(old, new)

    def pair(self, before, after):
        require(type(before) is type(after), (type(before), type(after)))
        if isinstance(before, dict):
            known = {self.translate(key): key for key in before}
            require(known.keys() == after.keys(), (list(known), list(after)))
            for key, item in before.items():
                self.pair(item, after[self.translate(key)])
        elif isinstance(before, list):
            require(len(before) == len(after), (len(before), len(after)))
            for old, new in zip(before, after, strict=True):
                self.pair(old, new)
        elif isinstance(before, str):
            self.pair_text(before, after)
        elif isinstance(before, float):
            require(before.hex() == after.hex(), (before, after))
        else:
            require(before == after, (before, after))

    def pair_records(self, old, new):
        require(len(old) == len(new), (len(old), len(new)))
        # Record order in a Diff may follow generated IDs. Keep the unique full pairing.
        mark = len(self.added)
        solutions = []

        def match(index, remaining):
            if len(solutions) > 1:
                return
            if not remaining:
                solutions.append([(key, self.forward[key]) for key in self.added[mark:]])
                return
            for candidate in remaining:
                attempt = len(self.added)
                try:
                    self.pair(old[index], new[candidate])
                except ValueError:
                    pass
                else:
                    match(index + 1, [item for item in remaining if item != candidate])
                finally:
                    self.reset(attempt)

        match(0, list(range(len(new))))
        require(len(solutions) == 1, f"Expected one complete semantic Diff pairing, got {len(solutions)}")
        for before, after in solutions[0]:
            self.bind(before, after)

    def receipt(self, before, after):
        self.pair({key: val for key, val in before.items() if key != "changes"},
                  {key: val for key, val in after.items() if key != "changes"})
        for expected, observed in zip(before["changes"], after["changes"], strict=True):
            if expected["change"] != "semantic":
                self.pair(expected, observed)
                continue
            expected_diff, observed_diff = expected["diff"], observed["diff"]
            self.pair({key: val for key, val in expected.items() if key != "diff"},
                      {key: val for key, val in observed.items() if key != "diff"})
            self.pair({key: val for key, val in expected_diff.items() if key != "changes"},
                      {key: val for key, val in observed_diff.items() if key != "changes"})
            self.pair_records(normalize_membership(expected_diff["changes"]),
                              normalize_membership(observed_diff["changes"]))


@contextmanager
def session(binary, project, evidence, name, mode="write", user_state=None, *, crash_after_recovery=False):
    with (evidence / f"{name}.stderr.log").open("xb") as errors:
        with subprocess.Popen([binary, project, user_state or evidence / "user-state", mode], stdin=subprocess.PIPE,
                              stdout=subprocess.PIPE, stderr=errors, text=True) as proc:
            def call(op, **args):
                proc.stdin.write(encode({"op": op, **args}) + "\n")
                proc.stdin.flush()
                ready, _, _ = select.select([proc.stdout], [], [], 300)
                require(ready, f"Session {name} did not settle {op} (see {errors.name})")
                line = proc.stdout.readline()
                require(line, f"Session {name} stopped while handling {op} (see {errors.name})")
                return json.loads(line)
            interrupted = False
            try:
                yield call
                if crash_after_recovery:
                    proc.kill()
                    require(proc.wait(timeout=30) == -signal.SIGKILL, "QA writer did not exit via SIGKILL")
                    interrupted = True
                    write(evidence / f"{name}.crash.json", {"pid": proc.pid, "signal": "SIGKILL"})
            finally:
                proc.stdin.close()
                if not interrupted:
                    try:
                        status = proc.wait(timeout=600)
                    except subprocess.TimeoutExpired:
                        proc.kill()
                        proc.wait()
                        raise
                    require(status == 0, f"Session {name} failed (see {errors.name})")
                    write(evidence / f"{name}.close.json", json.loads(proc.stdout.readline()))


def assert_source(snapshot, sequence, revision, undo, redo, dirty):
    state = snapshot["state"]
    require(state["cursor"]["seq"] == sequence and state["revision"] == revision, state["cursor"])
    require(state["history"] == dict(zip(HISTORY_FIELDS, (undo, redo, bool(undo), bool(redo)))), state["history"])
    require(state["dirty"] is dirty and snapshot["main"] == state["asset"], "unexpected author/Saved source")


def course_shape(body):
    graphs = body["attachment"]["source"]["definition"]["graphs"]
    return {"widgets": len(body["nodes"]), "curves": len(body["plot_curves"]), "graphs": len(graphs),
            "nodes": sum(len(graph["data"]["nodes"]) for graph in graphs),
            "connections": sum(len(graph["data"]["connections"]) for graph in graphs)}


def compare_saved_body(expected, observed, ids):
    # LayoutDocument::nodes is a keyed table. Its wire array is sorted by the
    # physical UiNodeId, independently of the ordered children in each row.
    for body in (expected, observed):
        keys = [row["id"] for row in body["nodes"]]
        require(keys == sorted(set(keys)), "invalid canonical layout node table")
    translated = ids.translate(expected)
    translated["nodes"].sort(key=lambda row: row["id"])
    require(encode(translated) == encode(observed), "frozen full Saved body differs by semantic content")


def load_recipe(path, digest):
    require(sha256(path) == digest, "frozen recipe digest mismatch")
    with gzip.open(path, "rt") as recipe:
        header = json.loads(next(recipe))
        require(header["version"] == RECIPE_VERSION, "unsupported recipe version")
        return header, [json.loads(line) for line in recipe]


def reference(args):
    require(sha256(args.recipe) == args.sha256, "frozen recipe digest mismatch")
    with gzip.open(args.recipe, "rt") as recipe:
        header = json.loads(next(recipe))
        initial = json.loads(next(recipe))
    args.output.mkdir()
    with session(args.session, args.project, args.output, "frozen-reference", "read") as call:
        snapshot = call("document", include_saved=True)
    source_project = initial["edits"][0]["command"]["parent"]["id"]
    require(snapshot["state"]["project"] == source_project, "reference has a different project identity")
    assert_source(snapshot, FINAL_SEQUENCE + 2, 5, 1000, 0, False)
    require(snapshot["saved_hash"] == "blob:" + header["course_body_sha256"], "reference Saved SHA-256 differs")
    require(encode(snapshot["state"]["author"]) == encode(snapshot["saved"]) == encode(header["saved_author"]),
            "reference author content differs")
    write(args.output / "frozen-reference.json", snapshot)


def build(args):
    artifacts = {}
    for line in args.artifacts.open():
        row = json.loads(line)
        if row.get("reason") != "compiler-artifact":
            continue
        name = row["target"]["name"]
        libraries = [filename for filename in row["filenames"] if filename.endswith(".rlib")]
        if name in EXTERNS and libraries:
            artifacts[name], = libraries
    require(artifacts.keys() == EXTERNS, f"missing Cargo artifacts: {EXTERNS - artifacts.keys()}")
    source = Path(__file__).with_name(
        "document_course_session.rs" if args.document_project else "packed_course_session.rs")
    command = ["rustc", "--edition=2024", "-L", f"dependency={Path(artifacts['cell_project']).parent}"]
    for name, filename in sorted(artifacts.items()):
        command.extend(["--extern", f"{name}={filename}"])
    command.extend([str(source), "-o", str(args.output)])
    write(args.output.with_suffix(".build.json"), command)
    subprocess.run(command, check=True)


def replay(args):
    header, rows = load_recipe(args.recipe, args.sha256)
    args.output.mkdir(parents=False)
    project = args.output / "Reader.cell"
    start = time.monotonic()
    env = dict(os.environ, CELL_USER_DATA_PATH=str(args.output / "user-state"))
    command = [args.cli, "--project", project, "--name", header["project_name"], "--json", "project", "create"]
    with (args.output / "create.json").open("xb") as log, (args.output / "create.stderr.log").open("xb") as errors:
        subprocess.run(command, stdout=log, stderr=errors, env=env, check=True)
    ids = Identity()
    proof = args.output / "replay.jsonl"

    def record(event, value):
        with proof.open("a", encoding="utf-8") as file:
            file.write(encode({"event": event, "elapsed_s": round(time.monotonic() - start, 6), "receipt": value}) + "\n")

    boundaries = [0, *header["cold_cuts"], FINAL_SEQUENCE]
    for first, last in zip(boundaries, boundaries[1:]):
        with session(args.session, project, args.output, f"author-{first}-{last}") as call:
            state = call("state")
            record("open", state)
            require(state["cursor"]["seq"] == first, state)
            if first == 0:
                old_project = rows[0]["edits"][0]["command"]["parent"]["id"]
                ids.pair_text(old_project, state["project"])
            author(call, record, ids, rows[first:last], rows[2])
            record("flush", call("flush"))
        if last == 453:
            with session(args.session, project, args.output, "preserve-recovery-anchor") as call:
                preserve(call, record, rows[last - 1])
    authoring_wall = time.monotonic() - start
    terminal_checks(args, project, header, ids, record, start, authoring_wall)


def preserve(call, record, row):
    plan = row["save"]
    if plan["before"] in row["flush"]:
        record("flush", call("flush"))
    result = call("save", sequence=row["sequence"], revision=plan["before"], phase=SAVE_PHASES[row["sequence"]])
    record("save", result)
    compare_save_receipt(row, result)
    if plan["after"] in row["flush"]:
        record("flush", call("flush"))


def author(call, record, ids, rows, root_edit):
    for row in rows:
        for edit in row["edits"]:
            expected = edit["result"]
            bind = {"sequence": expected["from"]["seq"], "revision": expected["published_revision"],
                    "label": edit["label"], "command": ids.translate(edit["command"])}
            # Keep the exact dispatched command even if its confirmation is unavailable.
            record("command", bind)
            result = call("command", **bind)
            record("command-result", result)
            try:
                ids.receipt(expected, result)
            except ValueError as error:
                raise ValueError(f"Receipt mismatch after author cursor {bind['sequence']}: {error}") from error
            if expected["to"]["seq"] == 1:
                old_root = root_edit["edits"][0]["command"]["request"]["target"]["identity"]["path"]
                ids.pair_text(old_root.split("/")[-1], call("document")["author"]["root"])
        if row["sequence"] == 453:
            record("flush", call("flush"))
        elif row["save"] is not None:
            preserve(call, record, row)
        elif row["flush"]:
            record("flush", call("flush"))


def compare_save_receipt(row, result):
    plan = row["save"]
    observed = result["command"]
    require(result["saved_through"]["seq"] == row["sequence"], result["saved_through"])
    require(observed["status"] == plan["status"] and observed["revision"] == plan["after"], observed)
    require(observed["history"] == plan["history"], observed)
    require([item["change"] for item in observed["diff"]["changes"]] == plan["changes"], observed)


def verify_authoring_trace(proof, rows):
    with proof.open() as stream:
        history = list(map(json.loads, stream))
    events = iter(history)
    ids = Identity()

    def take(kind):
        next_event = next(events, None)
        require(next_event is not None and next_event["event"] == kind, f"trace does not contain the expected {kind}")
        return next_event["receipt"]

    state = take("open")
    require(state["cursor"]["seq"] == 0 and state["revision"] == 1, "trace must start in the empty project")
    ids.pair_text(rows[0]["edits"][0]["command"]["parent"]["id"], state["project"])

    def checked_flush():
        sync = {key: state[key] for key in ("cursor", "revision", "history")}
        require(take("flush") == {**sync, "recovery_synced": state["cursor"]["seq"]},
                "recovery receipt does not cover the confirmed author source")

    def checked_save(row):
        plan = row["save"]
        require(state["revision"] == plan["before"], "Save has a different published source")
        if plan["before"] in row["flush"]:
            checked_flush()
        result = take("save")
        require(result["saved_through"] == state["cursor"], "Save selected a different source cursor")
        compare_save_receipt(row, result)
        state["revision"] = plan["after"]
        if plan["after"] in row["flush"]:
            checked_flush()

    for row in rows:
        sequence = row["sequence"]
        for edit in row["edits"]:
            command, receipt = take("command"), take("command-result")
            ids.receipt(edit["result"], receipt)
            require(receipt["from"] == state["cursor"] and command["sequence"] == state["cursor"]["seq"]
                    and command["revision"] == state["revision"] == receipt["published_revision"],
                    "dispatched command has a different source")
            require(command["label"] == edit["label"] and encode(command["command"]) == encode(ids.translate(edit["command"])),
                    f"dispatched command differs at {command['sequence']}")
            state.update(cursor=receipt["to"], history=receipt["history"])
        if sequence == 453:
            checked_flush()
            checked_flush()
            checked_save(row)
            if sequence < rows[-1]["sequence"]:
                require(take("open") == state, "reopen does not match the Saved source at 453")
        elif row["save"] is not None:
            checked_save(row)
        elif row["flush"]:
            checked_flush()
        if sequence == COLD_CONTINUATION:
            checked_flush()
            if sequence < rows[-1]["sequence"]:
                require(take("open") == state, "reopen does not match the synced source at 2873")
    if rows[-1]["sequence"] == FINAL_SEQUENCE:
        checked_flush()
    require(next(events, None) is None and history[-1]["event"] == "flush", "unexpected operations after the verified prefix")
    return ids, state, history[-1]["elapsed_s"]


def inspect_cut(args, rows, previous_cli, previous_session):
    output = args.output
    original_trace = output / "replay.jsonl"
    ids, state, elapsed = verify_authoring_trace(original_trace, rows[:COLD_CONTINUATION])
    create = read(output / "create.json")["value"]
    require(create["status"] == "created" and create["project"] == state["project"], "creation receipt does not own the prefix")
    names = ("author-0-453", "preserve-recovery-anchor", "author-453-2873")
    closes = {name: read(output / f"{name}.close.json") for name in names}
    for value in closes.values():
        require(value.keys() == {"close_s", "maintenance_drain_s"} and all(v >= 0 for v in value.values()),
                "missing valid closure receipt for an established author session")
    failed = output / "author-2873-3580.stderr.log"
    require(failed.stat().st_size > 0 and not (output / "author-2873-3580.close.json").exists(),
            "cut is only for an author phase that failed before opening")
    project = output / "Reader.cell"
    evidence = {"recipe_sha256": args.sha256, "state": state, "elapsed_s": elapsed, "closes": closes,
                "trace_sha256": sha256(original_trace), "failure_sha256": sha256(failed),
                "create_sha256": sha256(output / "create.json"),
                "head_sha256": sha256(project / ".cell" / "HEAD.json"),
                "previous_cli_sha256": sha256(previous_cli), "previous_session_sha256": sha256(previous_session),
                "matched_identities": len(ids.forward)}
    return ids, evidence


def audit_cut(args):
    _, rows = load_recipe(args.recipe, args.sha256)
    _, evidence = inspect_cut(args, rows, args.cli, args.session)
    print(json.dumps(evidence, indent=2, ensure_ascii=False, sort_keys=True))


def resume(args):
    header, rows = load_recipe(args.recipe, args.sha256)
    project = args.output / "Reader.cell"
    handover = args.output / "continuation-authoring-started.json"
    require(not handover.exists(), "continuation already dispatched authoring work")
    ids, prefix = inspect_cut(args, rows, args.previous_cli, args.previous_session)
    require(sha256(args.prefix_author) == CUT_AUTHOR_SHA256 and sha256(args.prefix_saved) == CUT_SAVED_SHA256,
            "cold cut documents do not match their frozen historical receipts")
    provenance = {**prefix, "new_cli_sha256": sha256(args.cli), "new_session_sha256": sha256(args.session),
                  "prefix_author_sha256": CUT_AUTHOR_SHA256, "prefix_saved_sha256": CUT_SAVED_SHA256}
    require(provenance["new_session_sha256"] != prefix["previous_session_sha256"], "use the verified corrected session build")
    attempts = args.output / "continuations"
    attempts.mkdir(exist_ok=True)
    attempt = Path(tempfile.mkdtemp(prefix=provenance["new_session_sha256"][:12] + "-", dir=attempts))
    write(attempt / "provenance.json", provenance)

    start = time.monotonic()
    expected_state = prefix["state"]
    user_state = args.output / "user-state"
    with session(args.session, project, attempt, "read-cold-cut", "read", user_state) as call:
        require(call("state") == expected_state, "new reader did not recover the exact synced source")
        snapshot = call("document", include_saved=True)
    write(attempt / "read-cold-cut.json", snapshot)
    assert_source(snapshot, COLD_CONTINUATION, 4, 1000, 0, True)
    require(snapshot["state"]["document_revision"] == 2871, "recovered a different Author document revision")
    compare_saved_body(read(args.prefix_author), snapshot["state"]["author"], ids)
    compare_saved_body(read(args.prefix_saved), snapshot["saved"], ids)
    require(sha256(project / ".cell" / "HEAD.json") == prefix["head_sha256"], "selected HEAD changed during read-only audit")

    continuation = attempt / "replay-continuation.jsonl"
    with continuation.open("x", encoding="utf-8") as proof:
        def record(event, receipt):
            elapsed = round(prefix["elapsed_s"] + time.monotonic() - start, 6)
            proof.write(encode({"event": event, "elapsed_s": elapsed, "receipt": receipt}) + "\n")
            proof.flush()

        with session(args.session, project, attempt, "continued-author-2873-3580", user_state=user_state) as call:
            state = call("state")
            require(state == expected_state, "new writer did not recover the source verified by the reader")
            with handover.open("x", encoding="utf-8") as guard:
                guard.write(encode({"evidence": str(attempt), "state": state}) + "\n")
            record("open", state)
            author(call, record, ids, rows[COLD_CONTINUATION:], rows[2])
            record("flush", call("flush"))
    combined = args.output / "replay-complete.jsonl"
    with combined.open("xb") as complete:
        for segment in (args.output / "replay.jsonl", continuation):
            with segment.open("rb") as proof:
                while block := proof.read(256 * 1024):
                    complete.write(block)
    ids, _, elapsed = verify_authoring_trace(combined, rows)
    terminal_start = time.monotonic()
    with (args.output / "terminal-check.jsonl").open("x", encoding="utf-8") as proof:
        def record(event, receipt):
            proof.write(encode({"event": event, "elapsed_s": round(time.monotonic() - terminal_start, 6),
                                "receipt": receipt}) + "\n")
            proof.flush()

        terminal_checks(args, project, header, ids, record, terminal_start, elapsed, resumed=True)


def finish(args):
    """Continue only the terminal checks of a fully saved and verified authoring trace."""
    header, rows = load_recipe(args.recipe, args.sha256)
    project = args.output / "Reader.cell"
    require(project.is_dir() and not (args.output / "summary.json").exists(), "a stopped replay is required")
    ids, _, elapsed = verify_authoring_trace(args.output / "replay.jsonl", rows)
    start = time.monotonic()
    with (args.output / "terminal-check.jsonl").open("x", encoding="utf-8") as proof:
        def record(event, receipt):
            proof.write(encode({"event": event, "elapsed_s": round(time.monotonic() - start, 6), "receipt": receipt}) + "\n")
            proof.flush()

        terminal_checks(args, project, header, ids, record, start, elapsed, resumed=True)


def terminal_checks(args, project, header, ids, record, start, authoring_wall, resumed=False):
    name = "saved-cold-resumed" if resumed else "saved-cold"
    with session(args.session, project, args.output, name, "read") as call:
        before = call("document", include_saved=True)
    write(args.output / f"{name}.json", before)
    assert_source(before, FINAL_SEQUENCE, 5, 1000, 0, False)
    compare_saved_body(header["saved_author"], before["saved"], ids)
    require(before["saved_hash"] == before["state"]["author_hash"], "Saved and clean Author bytes differ")

    with session(args.session, project, args.output, "tail") as call:
        for index, action in enumerate(header["terminal_history"], start=1):
            sequence = FINAL_SEQUENCE + index
            result = call("command", sequence=sequence - 1, revision=5, label=action, command={"command": action})
            record(action, result)
            require(result["status"] == "accepted_in_session" and result["to"]["seq"] == sequence, result)
            record("flush", call("flush"))
            after = call("document", include_saved=True)
            redo = action == "undo"
            assert_source(after, sequence, 5, 1000 - redo, int(redo), redo)
            require(before["saved_hash"] == after["saved_hash"] and before["saved_revision"] == after["saved_revision"], action)
            require((after["state"]["author_hash"] == before["saved_hash"]) != redo, action)
            write(args.output / f"{action}.json", after)
    with session(args.session, project, args.output, "final-cold", "read") as call:
        cold = call("document", include_saved=True)
    require(cold == after, "independent process did not recover exact latest Author and exact Saved")
    write(args.output / "final-cold.json", cold)
    write(args.output / "identities.json", ids.forward)
    write(args.output / "summary.json", {"recipe_sha256": args.sha256, "cli_sha256": sha256(args.cli),
          "session_sha256": sha256(args.session), "logical_tail": header["terminal_history"],
          "authoring_wall_s": authoring_wall, "resumed_terminal_checks": resumed,
          "replay_wall_s": None if resumed else time.monotonic() - start,
          "terminal_check_wall_s": time.monotonic() - start if resumed else time.monotonic() - start - authoring_wall,
          "matched_identities": len(ids.forward),
          "course_shape": course_shape(cold["saved"]),
          "final_source": {key: val for key, val in cold["state"].items() if key != "author"}})


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(required=True)
    for name, handler, paths, other in [
        ("freeze", freeze, ("source", "intent", "output"), ()),
        ("build", build, ("artifacts", "output"), ()),
        ("replay", replay, ("recipe", "cli", "session", "output"), ("sha256",)),
        ("finish", finish, ("recipe", "cli", "session", "output"), ("sha256",)),
        ("audit-cut", audit_cut, ("recipe", "cli", "session", "output"), ("sha256",)),
        ("resume", resume, ("recipe", "cli", "session", "output"), ("sha256",)),
        ("reference", reference, ("recipe", "session", "project", "output"), ("sha256",)),
    ]:
        command = commands.add_parser(name)
        if name == "build":
            command.add_argument("--document-project", action="store_true")
        for path in paths:
            command.add_argument(path, type=lambda value: Path(value).resolve())
        for argument in other:
            command.add_argument(argument)
        if name == "resume":
            for path in ("previous-cli", "previous-session", "prefix-author", "prefix-saved"):
                command.add_argument(f"--{path}", type=lambda value: Path(value).resolve(), required=True)
        command.set_defaults(handler=handler)
    args = parser.parse_args()
    args.handler(args)


if __name__ == "__main__":
    main()
