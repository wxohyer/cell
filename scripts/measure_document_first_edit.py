#!/usr/bin/env python3
"""Measure macOS picker confirmation to the first real title edit in a fresh desktop process.

Use an unlocked macOS desktop with Accessibility permission for System Events.
Runs the editor against a disposable copy and stops after RecoverySynced.
The output records observer timing, application markers, RPC receipts, RSS and disk totals.
"""

import argparse
import codecs
import hashlib
import json
import os
from pathlib import Path
import re
import socket
import subprocess
import threading
import time
import uuid
from document_read_audit import audit_first_edit

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("--fixture", required=True, type=Path, help="Frozen source project to copy")
parser.add_argument("--app", required=True, type=Path, help="Signed macOS Cell Editor.app")
parser.add_argument("--cli", required=True, type=Path, help="CLI matching the desktop build")
parser.add_argument("--output", required=True, type=Path, help="Fresh run directory on the evidence volume")
parser.add_argument("--project-id", required=True)
parser.add_argument("--asset-id", required=True)
parser.add_argument("--target", required=True, type=Path, help="Title widget SemanticRef JSON")
parser.add_argument("--expected-saved-revision", required=True, type=int)
parser.add_argument("--lease", type=Path, default=Path(".cell/session.lock"),
                    help="Write lease path inside the selected project copy")
parser.add_argument("--trace-project-reads", action="store_true",
                    help="Record DesktopFsStorage byte-read attempts in each observed phase")
parser.add_argument("--document-gate", action="store_true",
                    help="Open the new document format in the desktop picker and enforce the first-edit gate")
args = parser.parse_args()
if args.document_gate:
    args.trace_project_reads = True

if not __debug__:
    parser.error("Run without Python optimization so receipt checks stay enabled")
app = args.app.resolve(strict=True) / "Contents/MacOS/cell_editor_desktop"
cli_binary = args.cli.resolve(strict=True)
fixture = args.fixture.resolve(strict=True)
target = json.loads(args.target.read_text())
out = args.output.resolve()
if fixture in (out, *out.parents):
    parser.error("--output must be outside the source project")
if any(path.is_symlink() for path in fixture.rglob("*")):
    parser.error("--fixture must be a self-contained project without symbolic links")
if args.lease.is_absolute() or ".." in args.lease.parts:
    parser.error("--lease must be relative to the copied project")
endpoint = out.parent / ("e" + uuid.uuid4().hex[:6])
if len(os.fsencode(endpoint / (str(uuid.UUID(int=0)) + ".sock"))) >= 104:
    parser.error("--output parent is too long for the macOS automation socket; use a shorter directory")

out.mkdir()
project = out / "Reader.cell"
subprocess.run(["/usr/bin/ditto", fixture, project], check=True)
project_id = json.loads((project / "project.json").read_text())["project"]
if project_id != args.project_id:
    raise ValueError(f"Unexpected copied project ID: {project_id}")
asset_id = args.asset_id

def head_digest():
    head = project / ".cell/HEAD.json"
    return hashlib.sha256(head.read_bytes()).hexdigest() if head.is_file() else None

initial_head_hash = head_digest()
endpoint.mkdir(mode=0o700)
stderr_path = out / "gui.stderr"
env = {**os.environ, "CELL_USER_DATA_PATH": str(out / "user"), "CELL_EDITOR_AUTOMATION_DIR": str(endpoint),
       "CELL_EDITOR_AUTOMATION_WRITE": "1", "CELL_SAVED_PREVIEW_TRACE": "1", "CELL_PROJECT_ACCESS": "writable",
       "TMPDIR": str(out / "tmp")}
(out / "tmp").mkdir()
env.pop("CELL_PROJECT_PATH", None)
if args.trace_project_reads:
    env["CELL_TRACE_PROJECT_READS"] = "1"
else:
    env.pop("CELL_TRACE_PROJECT_READS", None)
event_log = (out / "events.jsonl").open("w", buffering=1)
samples = []
stopped = threading.Event()
events = {}
host = None
trace_boundaries = {}

def emit(phase, **data):
    now = time.monotonic()
    events[phase] = now
    if args.trace_project_reads and phase in (
        "selection_input", "present", "handoff", "edit_accepted", "edit_synced"
    ):
        trace_boundaries[phase] = stderr_path.stat().st_size
    event_log.write(json.dumps(dict(phase=phase,t=now,**data),ensure_ascii=False)+"\n")
    print(phase, data if phase in ("complete", "failure") else "", flush=True)
    return now

def collect_read_spans():
    counts = {}
    with stderr_path.open("rb") as source, (out/"project-reads.jsonl").open("w") as rows:
        for start, end in zip(trace_boundaries, list(trace_boundaries)[1:]):
            source.seek(trace_boundaries[start])
            phase = start + "_to_" + end
            calls = requested = 0
            while source.tell() < trace_boundaries[end]:
                line = source.readline()
                if not line:
                    break
                if line.startswith(b"CELL_PROJECT_READ\t"):
                    _, offset, length, path = line.rstrip(b"\n").split(b"\t", 3)
                    path = codecs.escape_decode(path)[0].decode("utf-8")
                    rows.write(json.dumps(dict(phase=phase, path=path, offset=int(offset),
                                               length=int(length)), ensure_ascii=False)+"\n")
                    calls += 1
                    requested += int(length)
            counts[phase] = dict(attempts=calls, requested_bytes=requested)
    if sum(r["attempts"] for r in counts.values()) == 0:
        raise RuntimeError("No native project read spans observed in the selected run")
    return counts

def inventory():
    rows = {}
    for directory, subdirs, files in os.walk(project):
        for name in files:
            path = Path(directory) / name
            key = path.relative_to(project).as_posix()
            group = "whole_remaining"
            for prefix, label in ((".cell/objects/", "objects"), (".cell/recovery/", "recovery"), (".cell/", "metadata")):
                if key.startswith(prefix):
                    group = label
                    break
            try:
                info = path.stat()
            except FileNotFoundError:
                continue
            row = rows.setdefault(group, [0,0,0])
            row[0] += 1
            row[1] += info.st_size
            row[2] += info.st_blocks * 512
    rows["whole"] = [sum(row[i] for row in rows.values()) for i in range(3)]
    return rows

def sample_rss(pid):
    with (out/"rss.jsonl").open("w",buffering=1) as log:
        while not stopped.is_set():
            tick = time.monotonic()
            sample = subprocess.run(["/bin/ps","-p",str(pid),"-o","rss="],capture_output=True,text=True)
            if sample.returncode:
                return
            row = (tick,int(sample.stdout.strip()))
            samples.append(row)
            log.write(json.dumps(dict(t=row[0],rss_KiB=row[1]))+"\n")
            stopped.wait(max(0, .2-(time.monotonic()-tick)))

def osascript(script, *values):
    result = subprocess.run(["osascript","-e",script,*map(str,values)],capture_output=True,text=True,timeout=20)
    (out/"ui-control.log").open("a").write(result.stdout+result.stderr)
    result.check_returncode()

def keys(pid, command):
    osascript('on run argv\n tell application "System Events"\n set proc to first application process whose unix id is (item 1 of argv as integer)\n set frontmost of proc to true\n tell proc\n '+command+'\n end tell\n end tell\n end run',pid)

def picker(pid):
    keys(pid,'keystroke "o" using {command down}')
    time.sleep(1.5)
    osascript(r'''on run argv
 tell application "System Events"
  set proc to first application process whose unix id is (item 1 of argv as integer)
  set frontmost of proc to true
  tell proc
   keystroke "g" using {command down, shift down}
   delay 0.8
   set navField to value of attribute "AXFocusedUIElement"
   if role of navField is not "AXTextField" and role of navField is not "AXComboBox" then error "Go to Folder field was not focused"
   keystroke "a" using {command down}
   set value of navField to (item 2 of argv)
   delay 1
   repeat 15 times
    if (value of navField as text) is (item 2 of argv) then exit repeat
    delay 0.2
   end repeat
   set selectedPath to value of navField as text
   if selectedPath is not (item 2 of argv) then error ("Go to Folder field value: " & selectedPath)
   key code 36
   return selectedPath
  end tell
 end tell
end run''', pid, project)
    time.sleep(1.5)
    emit("selection_input")
    keys(pid,'key code 36')


def exchange(method, grant=None):
    with socket.socket(socket.AF_UNIX) as conn:
        conn.settimeout(.7)
        conn.connect(host["socket"])
        body=dict(schema_id="cell.automation_request",version=1,request_id=str(uuid.uuid4()),
                  instance=host["instance"],grant=grant,request={"method":method})
        conn.sendall(json.dumps(body).encode()+b"\n")
        data=json.loads(conn.makefile("rb").readline())["reply"]
        return data.get("Ok") or data.get("ok") or data.get("value") or data

def cli(*words, body=None, acknowledge=True):
    argv=[str(cli_binary),"--instance",host["instance"],"--json",*words]
    started=time.monotonic()
    job=subprocess.run(argv,input=None if body is None else json.dumps(body),text=True,capture_output=True,env=env,timeout=150)
    envelope=json.loads(job.stdout)
    data=envelope["result"] if envelope["schema_id"]=="cell.agent_reply" else envelope["value"]
    with (out/"rpc.jsonl").open("a") as stream:
        stream.write(json.dumps(dict(t=started,end=time.monotonic(),request=body,command=words,envelope=envelope,exit=job.returncode,stderr=job.stderr))+"\n")
    assert job.returncode == 0, data
    receipt=data.get("receipt")
    if not receipt:
        return data
    operation=data["operation"]
    if receipt["state"]=="pending":
        value=cli("operation","wait",operation,"--timeout-ms","120000",acknowledge=False)
    else:
        assert receipt["state"]=="completed", data
        value=receipt["result"]
    if acknowledge:
        cli("operation","ack",operation,acknowledge=False)
    return value

def status():
    return cli("session","status")

def sync(cursor):
    deadline=time.monotonic()+90
    while time.monotonic()<deadline:
        now=status()
        if now["cursor"]==now["recovery_synced"]==cursor:
            return now
        time.sleep(.2)
    raise RuntimeError("RecoverySynced unobserved")

def title_view():
    params={"schema_version":1,"asset":asset_id,"query":{"scope":target,
            "kinds":[],"include_descendants":False,"cursor":None,"limit":4}}
    view=cli("document","query",body={"query":params})
    node, = [node for node in view["snapshot"]["nodes"] if node["reference"]==target]
    return view, node["properties"]["ui.text"]["value"]["value"]

def edit(state):
    view, before=title_view()
    assert view["context"]==state["context"],view["context"]
    edited=before+" · 基线"
    plan=cli("agent","edit","plan",body={"expected_context":state["context"],
        "asset":asset_id,"document_revision":view["document_revision"],"target":target,
        "edit":{"intent":"set_property","property":"ui.text","value":{"kind":"text","value":edited}},
        "label":"基线：课件标题文本"})
    prepared=plan["prepared"]
    if isinstance(prepared,dict):
        prepared=prepared["handle"]
    emit("edit_start",previous=before,expected=edited)
    result=cli("command","apply",prepared,body={"expected_context":state["context"]},acknowledge=False)
    assert result["status"]=="accepted_in_session" and result["from"]==state["cursor"],result
    emit("edit_accepted",result=result)
    synced=sync(result["to"])
    emit("edit_synced",state=synced)
    return synced,before,edited

emit("initial_disk",rows=inventory())
emit("launch",route="picker",project=str(project))
with (out/"gui.stdout").open("wb") as stdout, stderr_path.open("wb") as stderr:
    process=subprocess.Popen([app] + (["--document-project"] if args.document_gate else []),
                             env=env,stdout=stdout,stderr=stderr)
rss_thread=threading.Thread(target=sample_rss,args=(process.pid,),daemon=True)
rss_thread.start()
try:
    emit("pid",pid=process.pid)
    deadline=time.monotonic()+180
    visible=None
    selected=False
    picker_at=None
    while time.monotonic()<deadline:
        assert process.poll() is None, f"unexpected app exit {process.returncode}"
        if host is None:
            found=list(endpoint.glob("*.json"))
            if found:
                host=json.loads(found[0].read_text())
                assert host["pid"]==process.pid and host["executable"]==str(app),host
                emit("registered",instance=host)
                picker_at=time.monotonic()+1
        if picker_at is not None and not selected and time.monotonic()>=picker_at:
            picker(process.pid)
            selected=True
        lines=stderr_path.read_text(errors="replace").splitlines()
        failure=next((line for line in lines if line.startswith("SAVED_PREVIEW_OPEN_FAILED")),None)
        if failure:
            raise RuntimeError(failure)
        if visible is None:
            for line in lines:
                if line.startswith("SAVED_PREVIEW_PRESENTED"):
                    assert f"project={project_id}" in line and f"asset={asset_id}" in line,line
                    assert f" revision={args.expected_saved_revision} " in line,line
                    elapsed=float(re.search(r"elapsed_us=(\d+)",line)[1])/1e6
                    visible=emit("present",source_elapsed_seconds=elapsed,marker=line)
                    break
        if visible is not None and host:
            try:
                current=exchange("state",exchange("attach")["grant"])
            except (OSError, KeyError, ValueError):
                time.sleep(.1)
                continue
            if current.get("project")==project_id and current.get("pending") is False and current.get("write_enabled") is True and current.get("active_view",{}).get("asset")==asset_id:
                lock=project/args.lease
                assert lock.is_file(), f"Selected native mount is not {project}"
                lease=json.loads(lock.read_text())
                assert lease.get("process_id", lease.get("pid")) == process.pid, lease
                emit("handoff", state=current, lease=lease)
                break
        time.sleep(.1)
    else:
        raise RuntimeError("No observed writable handoff")
    state=status()
    emit("author_start",state=state)
    state,before,edited=edit(state)
    assert title_view()[1]==edited
    emit("verified_author_text",before=before,after=edited)
    stopped.set()
    rss_thread.join(timeout=2)
    final_head_hash=head_digest()
    emit("final_disk",rows=inventory(),initial_head_sha256=initial_head_hash,final_head_sha256=final_head_hash)
    open_samples=[rss for t,rss in samples if events["selection_input"]<=t<=events["edit_accepted"]]
    marks=["present","handoff","edit_start","edit_accepted","edit_synced"]
    result = {"pid":process.pid, "seconds_from_picker_confirm":{mark:events[mark]-events["selection_input"] for mark in marks},
              "program_reported_present_seconds":elapsed,"rss_peak_KiB":max(open_samples),
              "rss_samples":len(open_samples),"project":project_id,"asset":asset_id}
    if args.trace_project_reads:
        result["native_project_read_attempts"] = collect_read_spans()
    if args.document_gate:
        result["first_edit_read_bytes"] = audit_first_edit(
            fixture, project, out/"project-reads.jsonl", project_id, asset_id)
    (out/"summary.json").write_text(json.dumps(result,indent=2)+"\n")
    if args.document_gate:
        reads = result["first_edit_read_bytes"]
        times = result["seconds_from_picker_confirm"]
        if (max(times["present"], times["edit_accepted"]) > 2 or reads["selected"] <= 0
                or reads["unrelated"] or reads["unclassified"]):
            raise RuntimeError(f"Document first-edit gate failed: {result}")
    emit("complete",**result)
except BaseException as error:
    emit("failure",error=repr(error))
    raise
finally:
    stopped.set()
    if process.poll() is None:
        process.terminate()
        try:
            process.wait(timeout=15)
        except subprocess.TimeoutExpired:
            process.kill()
            process.wait()
