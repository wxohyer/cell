#!/usr/bin/env python3
"""Run the separately frozen 48 Native or 3 real-Chrome performance regressions.

This adds evidence beside the unchanged 180-test and 13-test acceptance gates.
Every group must list exactly its reviewed names before execution. Native
allocation receipts come from captured output of the named passing tests.
"""

import argparse
from collections import Counter
import json
import os
from pathlib import Path
import platform
import re

import run_blueprint_cold_gate as gate


MANIFEST = Path(__file__).with_name("cold_performance_test_manifest.json")
TIMEOUT = 1200
TOTALS = {"native": 48, "web": 3}
GROUP_COUNTS = {
    "native": {"storage-lib": 27, "storage-contract": 3, "ledger-allocation": 5,
               "ledger-algebra": 4, "ledger-stepper-algebra": 3,
               "ledger-stepper": 2, "core-cas-read": 4},
    "web": {"web-conditional-read": 3},
}
NAME = r"[A-Za-z_][A-Za-z_0-9:]*"
RECEIPT_FIELDS = {
    "COLD_STORAGE_READ_ALLOCATION": {
        "legacy_calls", "current_calls", "legacy_bytes", "current_bytes",
        "legacy_path_checks", "current_path_checks"},
    "COLD_LEDGER_DEFINE_ALLOCATION": {
        "current_calls", "current_bytes", "legacy_calls", "legacy_bytes"},
    "COLD_LEDGER_STEPPER_ALLOCATION": {"first_step_calls", "first_step_bytes"},
    "COLD_LEDGER_PLAN_ALLOCATION": {
        "facts", "borrowed_calls", "borrowed_bytes", "owned_calls", "owned_bytes"},
}


def require(condition, message):
    if not condition:
        raise ValueError(message)


def exact_names(actual, expected, label):
    found, wanted = Counter(actual), Counter(expected)
    require(found == wanted, f"{label}: missing={dict(wanted - found)}, "
            f"extra_or_duplicate={dict(found - wanted)}")


def load_manifest():
    manifest = json.loads(MANIFEST.read_text())
    require(manifest["schema_version"] == 1, "Unsupported fixed manifest schema")
    require(set(manifest["modes"]) == set(TOTALS), "Manifest mode inventory changed")
    for mode, total in TOTALS.items():
        catalog = manifest["modes"][mode]
        groups = catalog["groups"]
        require(catalog["expected_tests"] == total, "Fixed total changed")
        require(Counter(g["id"] for g in groups) == Counter(GROUP_COUNTS[mode].keys()),
                "Fixed group inventory changed or duplicated")
        all_names, all_tags = [], []
        for group in groups:
            names = group["tests"]
            require(len(names) == GROUP_COUNTS[mode][group["id"]], "Group count changed")
            require(all(isinstance(n, str) and re.fullmatch(NAME, n) for n in names),
                    "Invalid fixed test name")
            require(group["package"] in ("cell_storage", "cell_project"), "Unknown package")
            features = ["memory-first-authoring"] if group["package"] == "cell_project" else []
            require(group["features"] == features, "Reviewed feature selection changed")
            target = group["target"]
            require(target == {"kind": "lib"} or target in (
                {"kind": "test", "name": "storage_contract"},
                {"kind": "test", "name": "web_conditional_read"}), "Unknown test target")
            require(group["filter"] is None or all(n.startswith(group["filter"]) for n in names),
                    "Filter does not select the fixed names")
            receipts = group["allocation_receipts"]
            require(set(receipts) <= set(RECEIPT_FIELDS) and all(n in names for n in receipts.values()),
                    "Allocation receipt owner is outside its fixed test group")
            all_names.extend(names)
            all_tags.extend(receipts)
        require(len(all_names) == total and len(set(all_names)) == total,
                "Fixed test catalog has omissions or duplicate names")
        exact_names(all_tags, list(RECEIPT_FIELDS) if mode == "native" else [], "receipt catalog")
    return manifest


def parse_listing(text, expected, mode):
    listed, finishes = [], []
    for line in text.splitlines():
        line = line.strip()
        if not line:
            continue
        match = re.fullmatch(f"({NAME}): test", line)
        finish = re.fullmatch(r"(\d+) tests?, (\d+) benchmarks?", line)
        if match:
            listed.append(match[1])
        elif mode == "native" and finish:
            finishes.append(tuple(map(int, finish.groups())))
        else:
            raise ValueError(f"Unexpected --list output: {line[:160]}")
    exact_names(listed, expected, "listed names")
    require(finishes == ([(len(expected), 0)] if mode == "native" else []),
            "Missing, duplicate or incorrect --list summary")
    return listed


def parse_finish(text, expected, mode):
    lines = [line.strip() for line in text.splitlines() if line.strip().startswith("test result:")]
    measured = r" (\d+) measured;" if mode == "native" else ""
    pattern = (r"test result: (ok|FAILED)\. (\d+) passed; (\d+) failed; (\d+) ignored;"
               + measured + r" (\d+) filtered out; finished in [^\r\n]+")
    require(len(lines) == 1, "Missing or duplicate test result summary")
    match = re.fullmatch(pattern, lines[0])
    require(match is not None, "Unrecognized test result summary")
    values = list(map(int, match.groups()[1:]))
    require(match[1] == "ok" and values[:3] == [len(expected), 0, 0],
            "Test result must contain exactly all expected passes and zero failed/ignored")
    require(values[3] == 0, "Measured Native tests or filtered Web tests are not accepted")
    return {"passed": values[0], "failed": values[1], "ignored": values[2],
            "filtered_out": values[-1]}


def run_header(text, expected):
    headers = list(re.finditer(r"(?m)^running (\d+) tests?\s*$", text))
    require(len(headers) == 1 and int(headers[0][1]) == len(expected),
            "Missing, duplicate or incorrect running-test count")
    return headers[0].end()


def parse_native_run(text, expected):
    start = run_header(text, expected)
    marker = re.search(r"(?m)^(?:successes:|failures:|test result:)", text[start:])
    require(marker is not None, "Native harness result boundary is missing")
    outcomes = []
    for line in text[start:start + marker.start()].splitlines():
        if not line.strip():
            continue
        match = re.fullmatch(f"test ({NAME}) \\.\\.\\. (.+)", line.strip())
        require(match is not None, f"Unexpected Native harness output: {line[:160]}")
        outcomes.append(match.groups())
    exact_names([name for name, _ in outcomes], expected, "Native completed names")
    require(all(status == "ok" for _, status in outcomes), "Native non-passing outcome")
    finish = parse_finish(text, expected, "native")
    return {"completed_names": [name for name, _ in outcomes],
            "passed_names": [name for name, status in outcomes if status == "ok"],
            "finish": finish}


def wasm_artifact(stderr, target):
    matches = re.findall(r"(?m)^\s*Running tests/" + re.escape(target)
                         + r"\.rs \(([^\r\n]+\.wasm)\)\s*$", stderr)
    require(len(matches) == 1 and "/wasm32-unknown-unknown/release/deps/" in matches[0],
            "Cargo did not invoke exactly the expected Release wasm32 test artifact")
    return matches[0]


def parse_web_run(text, stderr, expected, target):
    artifact = wasm_artifact(stderr, target)
    banners = re.findall(r"(?m)^Running headless tests in Chrome on `http://127\.0\.0\.1:\d+/`\s*$", text)
    require(len(banners) == 1 and text.splitlines().count("Loading Wasm module...") == 1,
            "Real Chrome/Wasm runner evidence is missing or duplicated")
    start = run_header(text, expected)
    events = []
    for line in text[start:].splitlines():
        line = line.strip()
        invoked = re.fullmatch(f"Invoking test: ({NAME})", line)
        outcome = re.fullmatch(f"test ({NAME}) \\.\\.\\. (.+)", line)
        if invoked:
            events.append(("invoke", invoked[1]))
        elif outcome:
            events.append((outcome[2], outcome[1]))
        elif line.startswith(("Invoking test:", "test ")) and not line.startswith("test result:"):
            raise ValueError(f"Unrecognized browser test event: {line[:160]}")
    require(len(events) == 2 * len(expected), "Browser invocation/outcome count changed")
    invoked, passed = [], []
    for index in range(0, len(events), 2):
        begin, end = events[index:index + 2]
        require(begin[0] == "invoke" and end == ("ok", begin[1]),
                "Each Chrome invocation must finish exactly once with its matching ok")
        invoked.append(begin[1])
        passed.append(end[1])
    exact_names(invoked, expected, "Chrome invoked names")
    exact_names(passed, expected, "Chrome passed names")
    return {"wasm_artifact": artifact, "invoked_names": invoked, "passed_names": passed,
            "finish": parse_finish(text, expected, "web")}


def allocation_receipts(text, owners):
    tags = re.findall(r"(?m)^(COLD_[A-Z_]*ALLOCATION)\b", text)
    exact_names(tags, list(owners), "actual allocation receipt tags")
    headers = list(re.finditer(r"(?m)^---- (" + NAME + r") stdout ----\s*$", text))
    sections = {}
    for index, header in enumerate(headers):
        require(header[1] not in sections, "Duplicate captured test-output section")
        end = headers[index + 1].start() if index + 1 < len(headers) else len(text)
        body = text[header.end():end]
        boundary = re.search(r"(?m)^(?:successes:|failures:|test result:)", body)
        sections[header[1]] = body[:boundary.start()] if boundary else body
    result = {}
    for tag, owner in owners.items():
        require(owner in sections, f"Missing --show-output section for {owner}")
        lines = [line for line in sections[owner].splitlines() if line.startswith(tag + " ")]
        require(len(lines) == 1, f"Missing or duplicate {tag} in its passing owner")
        fields = [re.fullmatch(r"([a-z_]+)=(0|[1-9][0-9]*)", token)
                  for token in lines[0].split()[1:]]
        require(all(fields), f"Malformed numeric fields in {tag}")
        exact_names([field[1] for field in fields], list(RECEIPT_FIELDS[tag]), tag + " fields")
        values = {field[1]: int(field[2]) for field in fields}
        if tag == "COLD_STORAGE_READ_ALLOCATION":
            valid = (values["legacy_path_checks"] == 2 and values["current_path_checks"] == 1
                     and values["legacy_calls"] > values["current_calls"] > 0
                     and values["legacy_bytes"] > values["current_bytes"] > 0)
        elif tag == "COLD_LEDGER_DEFINE_ALLOCATION":
            valid = (values["current_calls"] == 2 and values["legacy_calls"] == 3
                     and values["legacy_bytes"] > values["current_bytes"] > 0)
        elif tag == "COLD_LEDGER_STEPPER_ALLOCATION":
            valid = values["first_step_calls"] == 2 and values["first_step_bytes"] > 0
        else:
            valid = (values["facts"] == 3 and values["borrowed_calls"] == 0
                     and values["borrowed_bytes"] == 0 and values["owned_calls"] == 1
                     and values["owned_bytes"] > 0)
        require(valid, f"Actual allocation control did not establish the expected reduction: {tag}")
        result[tag] = {"test": owner, "measurements": values}
    return result


def command_for(group, mode):
    command = ["cargo", "test", "--locked", "--offline", "--release", "-j2",
               "-p", group["package"]]
    if mode == "web":
        command += ["--target", "wasm32-unknown-unknown"]
    if group["features"]:
        command += ["--features", ",".join(group["features"])]
    target = group["target"]
    command += ["--lib"] if target["kind"] == "lib" else ["--test", target["name"]]
    if group["filter"]:
        command.append(group["filter"])
    return command


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--mode", choices=tuple(TOTALS), required=True)
    parser.add_argument("--output-root", type=Path, required=True)
    parser.add_argument("--expected-head", required=True)
    args = parser.parse_args()
    if re.fullmatch(r"[0-9a-f]{40}", args.expected_head) is None:
        parser.error("--expected-head must be the explicit complete 40-character commit SHA")
    output = args.output_root.absolute()
    try:
        output.mkdir(mode=0o700, parents=True, exist_ok=False)
    except OSError as error:
        parser.error(f"A new output directory is required; refusing to overwrite evidence: {error}")
    summary = {"status": "running", "mode": args.mode, "expected_head": args.expected_head,
               "expected_tests": TOTALS[args.mode], "process_timeout_seconds": TIMEOUT,
               "platform": platform.platform(), "groups": [],
               "scope": "Additional fixed regressions; unchanged S0/180 Native/13 Web evidence is separate"}
    before = None
    files = [Path(__file__).resolve(), MANIFEST.resolve(), Path(gate.__file__).resolve()]
    frozen = {}

    def save():
        gate.write_json(output / "summary.json", summary)

    def unchanged():
        require(gate.source_state() == before, "HEAD, tracked source, Cargo.lock or toolchain changed")
        require({str(p.relative_to(gate.ROOT)): gate.digest(p) for p in files} == frozen,
                "Runner, fixed manifest or reused gate helper changed")

    try:
        frozen = {str(path.relative_to(gate.ROOT)): gate.digest(path) for path in files}
        manifest = load_manifest()
        groups = manifest["modes"][args.mode]["groups"]
        summary["runner_sha256"] = frozen
        before = gate.source_state()
        summary["source_before"] = before
        require(before["commit"] == args.expected_head and not before["tracked_changes"],
                "Expected HEAD must match a clean tracked checkout")
        env = os.environ.copy()
        env["CARGO_TERM_COLOR"] = "never"
        if args.mode == "web":
            require(bool(env.get("CHROMEDRIVER")), "Web mode requires the configured real CHROMEDRIVER")
            env["CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER"] = "wasm-bindgen-test-runner"
            env["WASM_BINDGEN_TEST_TIMEOUT"] = "180"
            summary["browser_environment"] = {key: env.get(key) for key in (
                "CHROMEDRIVER", "CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER",
                "WASM_BINDGEN_TEST_TIMEOUT", "WASM_BINDGEN_TEST_WEBDRIVER_JSON")}
        save()
        for group in groups:
            row = {"group": group["id"], "status": "running", "package": group["package"],
                   "expected_names": group["tests"]}
            summary["groups"].append(row)
            destination = output / group["id"]
            destination.mkdir(mode=0o700)
            save()
            try:
                unchanged()
                command = command_for(group, args.mode)
                listing = gate.execute(command + ["--", "--list"], destination, "list", TIMEOUT, env)
                row["list_process"] = listing
                require(listing["exit_code"] == 0 and not listing["timed_out"], "Build/list command failed")
                if args.mode == "web":
                    row["listed_wasm_artifact"] = wasm_artifact(
                        (destination / "list.stderr.log").read_text(), group["target"]["name"])
                row["listed_names"] = parse_listing(
                    (destination / "list.stdout.log").read_text(), group["tests"], args.mode)
                unchanged()
                options = ["--show-output", "--test-threads=1"] if args.mode == "native" else ["--nocapture"]
                result = gate.execute(command + ["--", *options], destination, "run", TIMEOUT, env)
                row["run_process"] = result
                require(result["exit_code"] == 0 and not result["timed_out"], "Test command failed")
                text = (destination / "run.stdout.log").read_text()
                if args.mode == "native":
                    row["observed"] = parse_native_run(text, group["tests"])
                    row["allocation_receipts"] = allocation_receipts(text, group["allocation_receipts"])
                else:
                    row["observed"] = parse_web_run(text, (destination / "run.stderr.log").read_text(),
                                                    group["tests"], group["target"]["name"])
                unchanged()
                row["status"] = "passed"
            except Exception as error:
                row.update(status="failed", error=f"{type(error).__name__}: {error}")
            row["raw_sha256"] = {path.name: gate.digest(path) for path in sorted(destination.iterdir())
                                 if path.is_file()}
            gate.write_json(destination / "outcome.json", row)
            save()
            print(f"{group['id']}: {row['status']}", flush=True)
    except Exception as error:
        summary["error"] = f"{type(error).__name__}: {error}"
    try:
        summary["source_after"] = gate.source_state()
        unchanged()
        summary["source_unchanged"] = True
    except Exception as error:
        summary.update(source_unchanged=False, source_error=f"{type(error).__name__}: {error}")
    counts = {"listed": sum(len(row.get("listed_names", [])) for row in summary["groups"]),
              "passed": sum(len(row.get("observed", {}).get("passed_names", [])) for row in summary["groups"]),
              "failed": sum(row.get("observed", {}).get("finish", {}).get("failed", 0)
                            for row in summary["groups"]),
              "ignored": sum(row.get("observed", {}).get("finish", {}).get("ignored", 0)
                             for row in summary["groups"])}
    summary["actual_counts"] = counts
    summary["status"] = "passed" if (
        "error" not in summary and summary["source_unchanged"]
        and len(summary["groups"]) == len(GROUP_COUNTS[args.mode])
        and all(row["status"] == "passed" for row in summary["groups"])
        and counts == {"listed": TOTALS[args.mode], "passed": TOTALS[args.mode], "failed": 0, "ignored": 0}
    ) else "failed"
    save()
    print(f"Cold performance {args.mode}: {summary['status']}; actual {counts}; evidence {output}", flush=True)
    return 0 if summary["status"] == "passed" else 1


if __name__ == "__main__":
    raise SystemExit(main())
