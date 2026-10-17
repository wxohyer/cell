#!/usr/bin/env python3
"""Assemble one exact-byte vector plan for both native_vector_probe and web/index.html.

Inputs are outputs of the checked-in Rust guest/vector exporters. This utility
copies local fixtures only; it does not compile, instantiate or execute a guest.
The output must be a new directory so prior failure evidence is never replaced.
"""
import argparse
import hashlib
import json
from pathlib import Path
import shutil


def digest(path):
    return "sha256:" + hashlib.sha256(path.read_bytes()).hexdigest()


def read_json(path):
    return json.loads(path.read_text(encoding="utf-8"))


def assemble(args):
    plan = read_json(args.direct_vectors)
    if plan.get("schema_version") != 1:
        raise ValueError("direct vector schema must be 1")
    args.output.mkdir(parents=True, exist_ok=False)
    shutil.copyfile(args.module, args.output / "cell_function_wasm_fixture.wasm")
    plan.update(
        module="cell_function_wasm_fixture.wasm",
        module_digest=digest(args.module),
        source={
            "direct_rust": "cell-function-wasm-vectors",
            "direct_vectors_digest": digest(args.direct_vectors),
            "guest": "cell_function_wasm_fixture",
        },
        performance={"case": "lerp-default", "iterations": 50},
    )
    abi = {
        "badversion", "overlap", "overflow", "outofbounds", "responseoverlap",
        "metadataalias", "responseoverflow", "responseoutofbounds", "wrongstatus",
    }
    wire = {
        "undeclarederror", "statusmismatch", "invalidutf8", "duplicatekey",
        "extraoutput", "partialtuple",
    }
    loops = {"versionloop", "allocationloop", "invokeloop", "bulkloop"}
    for vector in read_json(args.runtime_faults / "native-fault-vectors.json"):
        name = vector["name"]
        source = args.runtime_faults / f"{name}.wasm"
        if digest(source) != vector["module_digest"]:
            raise ValueError(f"runtime fault digest mismatch: {name}")
        module = f"fault-{name}.wasm"
        shutil.copyfile(source, args.output / module)
        case = dict(
            name=f"abi-{name}", module=module,
            module_digest=vector["module_digest"], function_id="lerp",
            request=read_json(args.runtime_faults / f"{name}.request.json"),
        )
        if vector["expected_success"]:
            case["expected"] = {
                "wire_version": 1,
                "outputs": {"result": {"kind": "number", "value": 1 if name == "freshstate" else 12.5}},
            }
        elif name == "business":
            case["expected_error_wire"] = {
                "wire_version": 1,
                "error": {"code": "org.example.math.invalid_input", "message": "invalid input", "field": "a"},
            }
        else:
            native, web = (
                ("Abi", "protocol") if name in abi else
                ("Abi", "budget") if name == "zeroallocation" else
                ("Wire", "protocol") if name in wire else
                ("Fuel", "timeout") if name in loops else
                ("Budget", "budget") if name == "responsetoolarge" else
                ("Trap", "trap") if name in {"exhaustmemory", "deeprecursion"} else
                (None, None)
            )
            if native is None:
                raise ValueError(f"missing explicit expectation for {name}")
            case.update(expected_native_kind=native, expect_host_kind=web)
        plan["fault_cases"].append(case)
        if name == "invokeloop":
            plan["lifecycle"] = {key: case[key] for key in ["module", "module_digest", "function_id", "request"]}
    for case in read_json(args.static_faults / "probe-vectors.json")["cases"]:
        source = args.static_faults / case["module"]
        if digest(source) != case["module_digest"]:
            raise ValueError(f"static fault digest mismatch: {case['name']}")
        case["module"] = "static-" + case["module"]
        case["name"] = "static-" + case["name"]
        shutil.copyfile(source, args.output / case["module"])
        plan["fault_cases"].append(case)
    malformed = [
        ("duplicate-key", "lerp", '{"wire_version":1,"wire_version":1,"inputs":{},"parameters":{}}'),
        ("invalid-unicode", "concat", '{"wire_version":1,"inputs":{"left":{"kind":"string","value":"\\ud800"},"right":{"kind":"string","value":""}},"parameters":{}}'),
        ("nonfinite-number", "lerp", '{"wire_version":1,"inputs":{"a":{"kind":"number","value":1e999},"b":{"kind":"number","value":1},"t":{"kind":"number","value":0.5}},"parameters":{}}'),
    ]
    for name, function_id, request in malformed:
        plan["fault_cases"].append(dict(
            name=f"request-{name}", function_id=function_id, request_text=request,
            expected_native_kind="Wire", expect_host_kind="input",
        ))
    (args.output / "probe-vectors.json").write_text(
        json.dumps(plan, ensure_ascii=False, indent=2) + "\n", encoding="utf-8",
    )
    print(json.dumps({"cases": len(plan["cases"]), "fault_cases": len(plan["fault_cases"]), "module_digest": plan["module_digest"]}))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ["module", "direct-vectors", "runtime-faults", "static-faults", "output"]:
        parser.add_argument(f"--{name}", type=Path, required=True)
    assemble(parser.parse_args())
