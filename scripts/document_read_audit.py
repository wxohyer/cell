"""Offline attribution of desktop read spans for the document-project acceptance fixture."""

from collections import Counter, defaultdict
from dataclasses import dataclass
import hashlib
import json
import re
import struct
from uuid import UUID
import zlib


@dataclass(frozen=True)
class Record:
    segment: str
    offset: int
    length: int
    digest: str

    @classmethod
    def from_head(cls, value):
        return cls(value["segment"].removeprefix("blob:"), value["offset"], value["length"],
                   value["digest"].removeprefix("blob:"))

    @classmethod
    def from_page(cls, page, offset):
        segment, start, length, digest = struct.unpack_from("<32sQI32s", page, offset)
        return cls(segment.hex(), start, length, digest.hex())

    def path(self):
        if not re.fullmatch("[0-9a-f]{64}", self.segment) or not 0 < self.length <= 65537:
            raise ValueError("Invalid QA record")
        return f".cell/document-storage/segments/{self.segment}.dat"

    def read_logical(self, root, version):
        with (root / self.path()).open("rb") as stream:
            stream.seek(self.offset)
            framed = stream.read(self.length)
        if len(framed) != self.length:
            raise ValueError("Truncated segment extent")
        if version == 3:
            tag = framed[0]
            if tag == 0:
                data = framed[1:]
            elif tag == 1:
                logical_len, = struct.unpack_from("<I", framed, 1)
                decomp = zlib.decompressobj(-zlib.MAX_WBITS)
                data = decomp.decompress(framed[5:], logical_len + 1)
                if not decomp.eof or decomp.unused_data or len(data) != logical_len:
                    raise ValueError("Invalid v3 deflate frame")
            else:
                raise ValueError(f"Unknown v3 frame tag {tag}")
        else:
            data = framed
        if hashlib.sha256(data).hexdigest() != self.digest:
            raise ValueError("Invalid index digest in diagnostic snapshot")
        return data


class Inventory:
    """Use exact references from the frozen and observed HEADs, never magic-byte searching."""

    def __init__(self):
        self.extents = defaultdict(dict)
        self.documents = set()

    def register(self, rec, owner):
        key = rec.offset, rec.offset + rec.length
        owners = self.extents[rec.path()]
        if key in owners and owners[key] != owner:
            raise ValueError("Inconsistent owner for immutable extent")
        owners[key] = owner

    def scan(self, root, project_id):
        bootstrap = json.loads((root / "project.json").read_bytes())
        head = json.loads((root / ".cell/HEAD.json").read_bytes())
        version = bootstrap["version"]
        if bootstrap["format"] != "cell-document-project" or version not in (1, 2, 3):
            raise ValueError("Diagnostic supports document-project/1, /2, and /3 evidence")
        if bootstrap["project"] != project_id or head["project"] != project_id:
            raise ValueError("Different project in diagnostic snapshot")
        page_magic = b"CDP3" if version == 3 else b"CDP2"
        project = UUID(project_id.removeprefix("project:")).bytes
        visited = set()

        def visit(rec, role, asset=None):
            owner = "asset:" + str(UUID(bytes=asset)) if asset and role in (2, 5, "chunk") else "metadata"
            self.register(rec, owner)
            if (rec, role, asset) in visited:
                return
            visited.add((rec, role, asset))
            if role in (6, 7, "chunk", "result-chunk"):
                return  # Ownership and exact interval come from the parent.
            data = rec.read_logical(root, version)
            if data[:22] != page_magic + bytes((1, role)) + project:
                raise ValueError("Invalid index header in diagnostic snapshot")
            def ref(offset):
                return Record.from_page(data, offset)
            if role == 1:
                height, count = struct.unpack_from("<BH", data, 22)
                pos = 25
                for _ in range(count):
                    if height:
                        visit(ref(pos + 32), 1)
                        pos += 108
                    else:
                        child = data[pos:pos+16]
                        self.documents.add("asset:" + str(UUID(bytes=child)))
                        visit(ref(pos + 40), 7, child)
                        visit(ref(pos + 116), 2, child)
                        pos += 192
            elif role == 2:
                if data[22:38] != asset:
                    raise ValueError("Wrong document root")
                visit(ref(46), 5, asset)
                pos = 122
            elif role == 5:
                if data[22:38] != asset:
                    raise ValueError("Wrong group index")
                count, = struct.unpack_from("<H", data, 38)
                pos = 40
                for _ in range(count):
                    chunks, = struct.unpack_from("<H", data, pos+33)
                    pos += 35
                    for _ in range(chunks):
                        visit(ref(pos), "chunk", asset)
                        pos += 76
            elif role == 8:
                index = json.loads(data[22:])
                for slot in index["slots"]:
                    if slot["record"] is not None:
                        visit(Record.from_head(slot["record"]), 9)
                return
            elif role == 9:
                result = json.loads(data[22:])
                for chunk in result["chunks"]:
                    visit(Record.from_head(chunk), "result-chunk")
                return
            else:
                return  # Checkpoint/WAL record lengths are already bound by their references.
            if pos != len(data):
                raise ValueError("Diagnostic index length disagrees with the recorded extent")

        for name in ("author_directory", "saved_directory"):
            visit(Record.from_head(head[name]), 1)
        for name in ("project_metadata", "saved_project_metadata"):
            visit(Record.from_head(head[name]), 6)
        if head.get("result_root"):
            visit(Record.from_head(head["result_root"]), 8)
        checkpoint = Record.from_head(head["checkpoint"])
        visit(checkpoint, 3)
        count = head["sequence"] - head["checkpoint_through"]
        if not 0 <= count <= 64:
            raise ValueError("Unexpected committed tail length")
        current = Record.from_head(head["wal_tail"]) if count else checkpoint
        for _ in range(count):
            visit(current, 4)
            wal_data = current.read_logical(root, version)
            current = Record.from_page(wal_data, 78)
        if current != checkpoint:
            raise ValueError("Tail failed to reach the selected checkpoint")

    def classify(self, path, offset, length, selected):
        if path in ("project.json", ".cell/HEAD.json"):
            return {"metadata": length}
        if path == ".cell/document-storage/reader-epoch" and offset == 0 and length == 8:
            return {"metadata": length}
        counts = Counter()
        limit = offset + length
        end = offset
        for (a, b), owner in sorted(self.extents.get(path, {}).items()):
            left, right = max(offset, a), min(limit, b)
            if left >= right:
                continue
            if left < end:
                raise ValueError("Overlapping immutable records in the diagnostic inventory")
            counts["unclassified"] += left - end
            group = "selected" if owner == selected else "metadata" if owner == "metadata" else "unrelated"
            counts[group] += right - left
            end = right
        counts["unclassified"] += limit - end
        return dict(counts)


def audit_first_edit(fixture, edited, trace, project_id, asset):
    inventory = Inventory()
    inventory.scan(fixture, project_id)
    if asset not in inventory.documents or not inventory.documents - {asset}:
        raise ValueError("The gate requires an active document and a distinct unopened document")
    inventory.scan(edited, project_id)
    counts = Counter()
    for line in trace.read_text().splitlines():
        row = json.loads(line)
        if row["phase"] == "edit_accepted_to_edit_synced":
            continue
        counts.update(inventory.classify(row["path"], row["offset"], row["length"], asset))
    return {key: counts[key] for key in ("metadata", "selected", "unrelated", "unclassified")}
