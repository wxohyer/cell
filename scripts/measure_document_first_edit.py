#!/usr/bin/env python3
"""Measure macOS picker confirmation to the first real title edit in a fresh desktop process.

Use an unlocked macOS desktop with Accessibility permission for the runner and permission to control System Events.
Runs the editor against a disposable copy and stops after RecoverySynced.
The output records observer timing, application markers, RPC receipts, RSS and disk totals.
"""

import argparse
import codecs
import ctypes as c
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
parser.add_argument("--default-document-gate", action="store_true",
                    help="Check the document format and the timing gate through the default desktop entry point")
args = parser.parse_args()
document_launch_args = ["--document-project"] if args.document_gate and not args.default_document_gate else []
args.document_gate = args.document_gate or args.default_document_gate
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
            calls = requested = digests = hashed_bytes = 0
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
                elif line.startswith(b"CELL_BLOB_DIGEST\t"):
                    digests += 1
                    hashed_bytes += int(line.split(b"\t", 1)[1])
            counts[phase] = dict(attempts=calls, requested_bytes=requested)
            if digests:
                counts[phase].update(blob_digest_calls=digests, blob_digest_input_bytes=hashed_bytes)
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

class PickerSetupError(RuntimeError):
    pass


class NativePicker:
    COMMAND = 1 << 20
    KEY_O = 31
    PANEL_MESSAGE = "打开 Cell 项目目录"
    OPEN_TITLES = {"Open", "打开"}
    COLLECTIONS = {"AXBrowser", "AXList", "AXOutline", "AXTable"}
    FILE_VIEWS = {"ListView", "ColumnView", "IconView"}
    TRANSIENTS = {"AXSheet", "AXPopover"}

    def __init__(self, process, executable, log):
        self.process = process
        self.executable = executable
        self.log = log
        self.stage = "authorize Accessibility"
        self.deadline = None
        self.detail = None
        self.cf = c.CDLL("/System/Library/Frameworks/CoreFoundation.framework/CoreFoundation")
        self.ax = c.CDLL("/System/Library/Frameworks/ApplicationServices.framework/ApplicationServices")
        self.cg = c.CDLL("/System/Library/Frameworks/CoreGraphics.framework/CoreGraphics")
        self.proc = c.CDLL("/usr/lib/libproc.dylib")
        ptr, index, integer = c.c_void_p, c.c_long, c.c_int
        for library, signatures in (
            (self.cf, (
                ("CFRelease", None, ptr),
                ("CFRetain", ptr, ptr),
                ("CFEqual", c.c_bool, ptr, ptr),
                ("CFStringCreateWithCString", ptr, ptr, c.c_char_p, c.c_uint32),
                ("CFStringGetCString", c.c_bool, ptr, ptr, index, c.c_uint32),
                ("CFGetTypeID", c.c_ulong, ptr),
                ("CFStringGetTypeID", c.c_ulong),
                ("CFArrayGetTypeID", c.c_ulong),
                ("CFBooleanGetTypeID", c.c_ulong),
                ("CFArrayGetCount", index, ptr),
                ("CFArrayGetValueAtIndex", ptr, ptr, index),
                ("CFBooleanGetValue", c.c_bool, ptr),
            )),
            (self.ax, (
                ("AXIsProcessTrusted", c.c_bool),
                ("AXUIElementGetTypeID", c.c_ulong),
                ("AXUIElementCreateApplication", ptr, integer),
                ("AXUIElementCreateSystemWide", ptr),
                ("AXUIElementGetPid", integer, ptr, c.POINTER(integer)),
                ("AXUIElementSetMessagingTimeout", integer, ptr, c.c_float),
                ("AXUIElementCopyAttributeValue", integer, ptr, ptr, c.POINTER(ptr)),
                ("AXUIElementIsAttributeSettable", integer, ptr, ptr, c.POINTER(c.c_bool)),
                ("AXUIElementSetAttributeValue", integer, ptr, ptr, ptr),
                ("AXUIElementCopyActionNames", integer, ptr, c.POINTER(ptr)),
                ("AXUIElementPerformAction", integer, ptr, ptr),
            )),
            (self.cg, (
                ("CGEventCreateKeyboardEvent", ptr, ptr, c.c_uint16, c.c_bool),
                ("CGEventSetFlags", None, ptr, c.c_uint64),
                ("CGEventPostToPid", None, integer, ptr),
            )),
            (self.proc, (("proc_pidpath", integer, integer, ptr, c.c_uint32),)),
        ):
            for name, result_type, *arg_types in signatures:
                fn = getattr(library, name)
                fn.restype = result_type
                fn.argtypes = arg_types
        if not self.ax.AXIsProcessTrusted():
            raise PickerSetupError("Accessibility permission missing for the measurement runner")
        self.check_process()
        self.application = self.Ref(self.cf, self.ax.AXUIElementCreateApplication(process.pid))
        self.ax.AXUIElementSetMessagingTimeout(self.application.pointer, .3)
        self.system = self.Ref(self.cf, self.ax.AXUIElementCreateSystemWide())
        self.ax.AXUIElementSetMessagingTimeout(self.system.pointer, .3)

    class Ref:
        def __init__(self, cf, pointer):
            self.cf = cf
            self.pointer = pointer

        def __del__(self):
            if self.pointer:
                self.cf.CFRelease(self.pointer)

    def string(self, value):
        return self.Ref(self.cf, self.cf.CFStringCreateWithCString(None, value.encode(), 0x08000100))

    def unpack(self, pointer):
        if not pointer:
            return None
        kind = self.cf.CFGetTypeID(pointer)
        if kind == self.ax.AXUIElementGetTypeID():
            return self.Ref(self.cf, self.cf.CFRetain(pointer))
        if kind == self.cf.CFStringGetTypeID():
            buffer = c.create_string_buffer(4096)
            if self.cf.CFStringGetCString(pointer, buffer, len(buffer), 0x08000100):
                return buffer.value.decode()
        if kind == self.cf.CFArrayGetTypeID():
            count = self.cf.CFArrayGetCount(pointer)
            if count <= 256:
                return [self.unpack(self.cf.CFArrayGetValueAtIndex(pointer, i)) for i in range(count)]
        if kind == self.cf.CFBooleanGetTypeID():
            return bool(self.cf.CFBooleanGetValue(pointer))
        return None

    def attribute(self, item, name):
        if item is None:
            return None
        if self.deadline is not None and time.monotonic() >= self.deadline:
            raise PickerSetupError(self.setup_error())
        key = self.string(name)
        value = c.c_void_p()
        if self.ax.AXUIElementCopyAttributeValue(item.pointer, key.pointer, c.byref(value)) == 0:
            result = self.Ref(self.cf, value.value)
            return self.unpack(result.pointer)
        return None

    def action_names(self, item):
        value = c.c_void_p()
        if self.ax.AXUIElementCopyActionNames(item.pointer, c.byref(value)) == 0:
            result = self.Ref(self.cf, value.value)
            return self.unpack(result.pointer) or []
        return []

    def settable(self, item, name):
        key = self.string(name)
        result = c.c_bool()
        return (self.ax.AXUIElementIsAttributeSettable(item.pointer, key.pointer, c.byref(result)) == 0
                and result.value)

    def set_value(self, item, name, value):
        key = self.string(name)
        result = self.ax.AXUIElementSetAttributeValue(item.pointer, key.pointer, value)
        if result:
            raise PickerSetupError(f"{self.stage}: setting {name} failed ({result})")

    def same(self, first, second):
        return first is not None and second is not None and self.cf.CFEqual(first.pointer, second.pointer)

    def descendants(self, root):
        todo = [(root, 0)]
        visited = 0
        while todo:
            item, depth = todo.pop()
            visited += 1
            if visited > 256 or depth > 12:
                raise PickerSetupError(f"{self.stage}: Accessibility tree exceeded the picker bounds")
            role = self.attribute(item, "AXRole")
            yield item, role
            if role not in self.COLLECTIONS:
                todo.extend((child, depth + 1) for child in (self.attribute(item, "AXChildren") or [])
                            if isinstance(child, self.Ref))

    def check_process(self, frontmost=False):
        buffer = c.create_string_buffer(4096)
        pid = self.process.pid
        if (self.process.poll() is not None
                or self.proc.proc_pidpath(pid, buffer, len(buffer)) <= 0
                or Path(os.fsdecode(buffer.value)) != self.executable):
            raise PickerSetupError(f"{self.stage}: the launched QA executable no longer owns PID {pid}")
        if frontmost and self.attribute(self.application, "AXFrontmost") is not True:
            raise PickerSetupError(f"{self.stage}: the launched QA process lost the foreground")

    def wait_for(self, stage, inspect, seconds=6):
        self.stage = stage
        self.detail = None
        self.deadline = time.monotonic() + seconds
        try:
            while time.monotonic() < self.deadline:
                self.check_process()
                result = inspect()
                if result is not None:
                    print(stage, file=self.log, flush=True)
                    return result
                time.sleep(.1)
            raise PickerSetupError(self.setup_error())
        finally:
            self.deadline = None

    def setup_error(self):
        return f"{self.stage}: {self.detail or 'expected picker state was not observed'}"

    def element_pid(self, item):
        pid = c.c_int()
        if self.ax.AXUIElementGetPid(item.pointer, c.byref(pid)) != 0 or pid.value <= 0:
            raise PickerSetupError(f"{self.stage}: the verified picker element has no process")
        return pid.value

    def open_shortcut(self, main):
        self.check_process(frontmost=True)
        if self.element_pid(main) != self.process.pid:
            raise PickerSetupError(f"{self.stage}: the blank window belongs to another process")
        events = [self.Ref(self.cf, self.cg.CGEventCreateKeyboardEvent(None, self.KEY_O, down))
                  for down in (True, False)]
        if not all(event.pointer for event in events):
            raise PickerSetupError(f"{self.stage}: couldn't create a QA keyboard event")
        for event in events:
            self.cg.CGEventSetFlags(event.pointer, self.COMMAND)
            self.cg.CGEventPostToPid(self.process.pid, event.pointer)

    def panel_shortcut(self, focused, submit=False):
        # Targeted keyboard events to the host do not reach the remote file panel.
        self.check_process(frontmost=True)
        active = self.attribute(self.system, "AXFocusedApplication")
        if (active is None or self.element_pid(active) != self.process.pid
                or not self.same(focused, self.attribute(active, "AXFocusedWindow"))):
            raise PickerSetupError(f"{self.stage}: the verified picker window no longer has system focus")
        identifier = self.attribute(focused, "AXIdentifier")
        if identifier not in {"open-panel", "GoToWindow"}:
            raise PickerSetupError(f"{self.stage}: unexpected focused picker element {identifier!r}")
        command = "key code 36" if submit else 'keystroke "g" using {command down, shift down}'
        reply = subprocess.run(
            ["/usr/bin/osascript", "-e", f"""on run argv
tell application "System Events"
 set proc to first application process whose unix id is (item 1 of argv as integer) and frontmost is true
 set focusedWindow to value of attribute "AXFocusedWindow" of proc
 if focusedWindow is missing value then error "Picker lost its focused window"
 if value of attribute "AXIdentifier" of focusedWindow is not (item 2 of argv) then error "Picker focus changed"
 tell proc to {command}
end tell
end run""", str(self.process.pid), identifier],
            capture_output=True, text=True, timeout=5)
        if reply.returncode:
            raise PickerSetupError(f"{self.stage}: {reply.stderr.strip()}")

    def press(self, button, before=None):
        self.check_process(frontmost=True)
        action = self.string("AXPress")
        if before is not None:
            before()
        result = self.ax.AXUIElementPerformAction(button.pointer, action.pointer)
        if result == -25204 and before is not None:
            # AppKit can close the panel and open the project before replying to AX.
            # Keep the original input timestamp. The caller independently requires
            # the exact first-frame identity and this copy's PID-owned write lease.
            emit("selection_reply_timeout", ax_error=result)
            return
        if result:
            raise PickerSetupError(f"{self.stage}: AXPress failed ({result})")

    def main_window(self):
        windows = self.attribute(self.application, "AXWindows") or []
        if len(windows) == 1:
            # Accessibility providers may expose the root of the content tree
            # through AXWindows while returning the native window on AXMainWindow.
            candidates = [windows[0], self.attribute(self.application, "AXMainWindow"),
                          self.attribute(self.application, "AXFocusedWindow")]
            for window in candidates:
                if (self.attribute(window, "AXRole") == "AXWindow"
                        and self.attribute(window, "AXSubrole") == "AXStandardWindow"
                        and self.attribute(window, "AXTitle") == "Cell Editor"
                        and not self.attribute(window, "AXSheets")):
                    return window
        self.detail = f"launched QA process has {len(windows)} AX windows"
        if len(windows) == 1:
            window = windows[0]
            self.detail += (f"; role={self.attribute(window, 'AXRole')!r}"
                            f", subrole={self.attribute(window, 'AXSubrole')!r}"
                            f", expected_title={self.attribute(window, 'AXTitle') == 'Cell Editor'}"
                            f", sheets={len(self.attribute(window, 'AXSheets') or [])}"
                            f", main={self.attribute(self.attribute(self.application,'AXMainWindow'),'AXRole')}"
                            f", focused={self.attribute(self.attribute(self.application,'AXFocusedWindow'),'AXRole')}")
        return None

    def native_panel(self, main):
        windows = self.attribute(self.application, "AXWindows") or []
        if (len(windows) != 2 or not any(self.same(main, item) for item in windows)
                or self.attribute(main, "AXSheets")):
            return None
        panel = next(item for item in windows if not self.same(main, item))
        if (self.attribute(panel, "AXRole") != "AXWindow"
                or self.attribute(panel, "AXSubrole") != "AXDialog"
                or self.attribute(panel, "AXIdentifier") != "open-panel"
                or self.attribute(panel, "AXTitle") not in self.OPEN_TITLES | {self.PANEL_MESSAGE}):
            return None
        if not any(role == "AXStaticText" and self.attribute(item, "AXIdentifier") == "_messageTextField"
                   and self.attribute(item, "AXValue") == self.PANEL_MESSAGE
                   for item, role in self.descendants(panel)):
            return None
        return panel

    def go_to(self, panel):
        if panel is None:
            return None
        candidates = [item for item, role in self.descendants(panel) if role in self.TRANSIENTS]
        if len(candidates) != 1:
            return None
        overlay = candidates[0]
        if self.attribute(overlay, "AXIdentifier") != "GoToWindow":
            return None
        fields = [item for item, role in self.descendants(overlay)
                  if role in {"AXTextField", "AXComboBox"}
                  and self.attribute(item, "AXIdentifier") == "PathTextField"
                  and self.settable(item, "AXValue")]
        if len(fields) == 1:
            return overlay, fields[0]
        return None

    def open_controls(self, panel, project):
        if not self.same(panel, self.attribute(self.application, "AXFocusedWindow")):
            return None
        controls = list(self.descendants(panel))
        if any(role in self.TRANSIENTS | {"AXMenu"} for _, role in controls):
            return None
        buttons = [item for item, role in controls
                   if role == "AXButton" and self.attribute(item, "AXIdentifier") == "OKButton"
                   and self.attribute(item, "AXTitle") in self.OPEN_TITLES
                   and self.attribute(item, "AXEnabled") is True and "AXPress" in self.action_names(item)]
        if len(buttons) != 1:
            return None
        default = self.attribute(panel, "AXDefaultButton")
        if default is not None and not self.same(default, buttons[0]):
            return None
        locations = [item for item, role in controls
                     if role == "AXPopUpButton" and self.attribute(item, "AXIdentifier") == "where popup"]
        if len(locations) != 1 or self.attribute(locations[0], "AXValue") != project.name:
            self.detail = f"Open panel did not navigate to {project.name}"
            return None
        views = [item for item, role in controls
                 if role in self.COLLECTIONS and self.attribute(item, "AXIdentifier") in self.FILE_VIEWS]
        if len(views) != 1:
            self.detail = "could not identify the Open panel's file view"
            return None
        selections = [self.attribute(views[0], name) for name in ("AXSelectedRows", "AXSelectedChildren")]
        # Open with an empty selection chooses the current folder in this folder-only panel.
        if [] not in selections or any(selections):
            self.detail = "could not prove that the current folder is the Open panel's only selection"
            return None
        return locations[0], buttons[0]

    def exact_breadcrumb(self, location, expected):
        menu = next((item for item, role in self.descendants(location) if role == "AXMenu"), None)
        if menu is None:
            return None
        entries = [item for item in (self.attribute(menu, "AXChildren") or [])
                   if self.attribute(item, "AXRole") == "AXMenuItem"]
        titles = [self.attribute(item, "AXTitle") for item in entries]
        # AppKit adds the computer above the mounted volume, then separates the history.
        boundary = len(expected) + 1
        if (len(titles) <= boundary or titles[:len(expected)] != expected
                or not titles[len(expected)] or titles[boundary]):
            self.detail = f"Open panel did not prove the absolute folder path: {titles[:boundary + 1]}"
            return None
        if "AXPress" not in self.action_names(entries[0]):
            self.detail = "the verified current-folder breadcrumb has no AXPress action"
            return None
        return entries[0]

    def select_project(self, project, confirm):
        if self.attribute(self.application, "AXFrontmost") is not True:
            self.check_process()
            enabled = c.c_void_p.in_dll(self.cf, "kCFBooleanTrue")
            self.set_value(self.application, "AXFrontmost", enabled)
        window = self.wait_for("verify blank Cell Editor window", self.main_window, seconds=40)
        self.wait_for("focus blank Cell Editor window",
                      lambda: window if self.main_window() is not None
                      and self.same(window, self.attribute(self.application, "AXFocusedWindow"))
                      and self.attribute(self.application, "AXFrontmost") is True else None)
        self.open_shortcut(window)
        panel = self.wait_for("verify native Open panel", lambda: self.native_panel(window))

        def ready_for_navigation():
            if (self.same(panel, self.native_panel(window))
                    and self.same(panel, self.attribute(self.application, "AXFocusedWindow"))
                    and not any(role in self.TRANSIENTS | {"AXMenu"} for _, role in self.descendants(panel))):
                return panel
            return None

        self.wait_for("focus native Open panel without extra dialogs", ready_for_navigation)
        self.panel_shortcut(panel)
        overlay, field = self.wait_for("locate Go to Folder field",
                                       lambda: self.go_to(self.native_panel(window)))
        self.check_process(frontmost=True)
        path = self.string(str(project))
        self.set_value(field, "AXValue", path.pointer)

        def verified_go_to():
            current = self.go_to(self.native_panel(window))
            if (current is not None and self.same(overlay, current[0]) and self.same(field, current[1])
                    and self.attribute(field, "AXValue") == str(project)):
                return current[0]
            return None

        self.wait_for("verify exact Go to Folder path", verified_go_to)
        print(f"Go to Folder path: {project}", file=self.log)
        default = self.attribute(overlay, "AXDefaultButton")
        if (default is not None and self.attribute(default, "AXRole") == "AXButton"
                and self.attribute(default, "AXTitle") in {"Go", "前往"}
                and self.attribute(default, "AXEnabled") is True and "AXPress" in self.action_names(default)):
            self.press(default)
        else:
            focused_window = self.attribute(self.application, "AXFocusedWindow")
            if not self.same(focused_window, panel) and not self.same(focused_window, overlay):
                raise PickerSetupError(f"{self.stage}: Go to Folder no longer owns the focused window")
            self.panel_shortcut(focused_window, submit=True)
        def current_controls():
            if self.same(panel, self.native_panel(window)):
                return self.open_controls(panel, project)
            return None

        location, button = self.wait_for("verify Open folder and confirmation button", current_controls)
        mount = next((parent for parent in project.parents if parent.is_mount()), None)
        if mount is None or mount == Path("/"):
            raise PickerSetupError("can't prove the Open panel's mounted volume for the QA copy")
        expected = list(reversed(project.relative_to(mount.parent).parts))
        if "AXPress" not in self.action_names(location):
            raise PickerSetupError("the Open panel's Where menu has no AXPress action")
        self.press(location)
        crumb = self.wait_for("verify full Open folder breadcrumbs",
                              lambda: self.exact_breadcrumb(location, expected)
                              if self.same(panel, self.native_panel(window)) else None)
        # Choose the already-active path on our own menu, leaving other dialogs alone.
        self.press(crumb)
        latest_location, latest_button = self.wait_for("recheck Open folder and button", current_controls)
        if not self.same(location, latest_location) or not self.same(button, latest_button):
            raise PickerSetupError("the verified Open folder or button changed")
        print(f"verified Open selection: {project}", file=self.log)
        self.press(latest_button, before=confirm)


def picker(process):
    with (out/"ui-control.log").open("w", buffering=1) as log:
        try:
            NativePicker(process, app, log).select_project(project, lambda: emit("selection_input"))
        except (PickerSetupError, OSError, AttributeError, subprocess.TimeoutExpired) as error:
            print(f"setup failure: {error}", file=log)
            emit("picker_setup_failure", error=str(error))
            raise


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
    process=subprocess.Popen([app] + document_launch_args,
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
            picker(process)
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
