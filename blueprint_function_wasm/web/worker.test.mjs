// ABI host checks with controlled memory/function doubles. These do not replace
// the same-byte Rust WASM execution cases in the actual browser probe page.
import test from "node:test";
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import vm from "node:vm";

const source = await readFile(new URL("./worker.js", import.meta.url), "utf8");
const module = new WebAssembly.Module(new Uint8Array([0, 97, 115, 109, 1, 0, 0, 0]));
const reply = new TextEncoder().encode('{"wire_version":1,"outputs":{}}');

async function run({ version = 1, allocation, invocation, grow = false, hostMemoryFailure = false, autoGo = true } = {}) {
  const memory = new WebAssembly.Memory({ initial: 1, maximum: 512 });
  let calls = 0;
  let exportCalls = 0;
  const messages = [];
  const exports = {
    memory,
    cell_abi_version: () => { exportCalls += 1; return version; },
    cell_alloc: length => {
      exportCalls += 1;
      calls += 1;
      if (grow) memory.grow(1);
      return allocation ? allocation(calls, length) : calls === 1 ? 128 : 512;
    },
    cell_invoke: (_entry, _request, _len, descriptor) => {
      exportCalls += 1;
      if (invocation) return invocation(memory, descriptor);
      if (grow) memory.grow(1);
      new Uint8Array(memory.buffer).set(reply, 1024);
      const view = new DataView(memory.buffer);
      view.setUint32(descriptor, 1024, true);
      view.setUint32(descriptor + 4, reply.length, true);
      return 0;
    },
  };
  if (hostMemoryFailure) Object.defineProperty(exports, "memory", {
    get() { throw new RangeError("host memory projection failed"); },
  });
  const self = { postMessage: message => messages.push(message) };
  const realm = vm.createContext({ self, performance, ArrayBuffer, Uint8Array, DataView, RangeError,
    WebAssembly: { ...WebAssembly, Module: WebAssembly.Module, Memory: WebAssembly.Memory,
      RuntimeError: WebAssembly.RuntimeError, CompileError: WebAssembly.CompileError,
      Instance: class { constructor() { this.exports = exports; } },
    },
  });
  vm.runInContext(source, realm, { filename: "worker.js" });
  await self.onmessage({ data: { id: 1, type: "invoke", module, entry_key: 0,
    request: new TextEncoder().encode('{"wire_version":1,"inputs":{},"parameters":{}}').buffer } });
  if (autoGo && messages.at(-1)?.type === "ready") await self.onmessage({ data: { type: "go", id: 1 } });
  return { messages, memory, self, exportCalls: () => exportCalls };
}

test("memory.grow during both alloc and invoke refreshes every view before copy", async () => {
  const { messages, memory } = await run({ grow: true });
  assert.deepEqual(messages.map(message => message.type), ["ready", "started", "result"]);
  assert.equal(memory.buffer.byteLength, 4 * 65536);
  assert.deepEqual(new Uint8Array(messages.at(-1).response), reply);
  assert.equal(messages.at(-1).metrics.memory_bytes, memory.buffer.byteLength);
});

test("worker invokes no guest export before go and ignores a duplicate execution permit", async () => {
  const result = await run({ autoGo: false });
  assert.deepEqual(result.messages.map(message => message.type), ["ready"]);
  assert.equal(result.exportCalls(), 0);
  await result.self.onmessage({ data: { type: "go", id: 1 } });
  assert.equal(result.exportCalls(), 4); // version, request alloc, descriptor alloc, invoke
  assert.deepEqual(result.messages.map(message => message.type), ["ready", "started", "result"]);
  await result.self.onmessage({ data: { type: "go", id: 1 } });
  assert.equal(result.exportCalls(), 4);
});

test("allocator overlap, null and out-of-bounds fail before response acceptance", async () => {
  for (const allocation of [() => 0, () => 128, () => -1]) {
    const { messages } = await run({ allocation });
    assert.equal(messages.at(-1).type, "host_error");
    assert.ok(["protocol", "budget"].includes(messages.at(-1).kind));
    assert.ok(messages.every(message => message.type !== "result"));
  }
});

test("bad version, unsupported status and engine trap have fixed host classifications", async () => {
  for (const [options, kind] of [
    [{ version: 2 }, "protocol"],
    [{ invocation: () => 99 }, "protocol"],
    [{ invocation: () => { throw new WebAssembly.RuntimeError("unreachable"); } }, "trap"],
  ]) {
    const { messages } = await run(options);
    assert.equal(messages.at(-1).type, "host_error");
    assert.equal(messages.at(-1).kind, kind);
  }
});

test("response alias, descriptor alias, overflowing end and oversized bytes are rejected", async () => {
  for (const [pointer, length, kind] of [[128, 1, "protocol"], [512, 8, "protocol"],
    [0xfffffff0, 32, "protocol"], [1024, 65537, "budget"], [1024, 0, "protocol"]]) {
    const { messages } = await run({ invocation: (memory, descriptor) => {
      const view = new DataView(memory.buffer);
      view.setUint32(descriptor, pointer, true);
      view.setUint32(descriptor + 4, length, true);
      return 0;
    } });
    assert.equal(messages.at(-1).type, "host_error");
    assert.equal(messages.at(-1).kind, kind);
    assert.ok(messages.every(message => message.type !== "result"));
  }
});

test("real WebAssembly recursion exhaustion is a trap at the guest export boundary", async () => {
  const leb = number => {
    const result = [];
    do { const byte = number & 127; number >>>= 7; result.push(byte | (number ? 128 : 0)); } while (number);
    return result;
  };
  const section = (id, contents) => [id, ...leb(contents.length), ...contents];
  const exported = (name, kind, index) => [...leb(name.length), ...new TextEncoder().encode(name), kind, index];
  const body = instructions => [...leb(instructions.length + 2), 0, ...instructions, 0x0b];
  const recursive = new WebAssembly.Module(new Uint8Array([
    0, 97, 115, 109, 1, 0, 0, 0,
    ...section(1, [3, 0x60, 0, 1, 0x7f, 0x60, 1, 0x7f, 1, 0x7f,
      0x60, 4, 0x7f, 0x7f, 0x7f, 0x7f, 1, 0x7f]),
    ...section(3, [3, 0, 1, 2]),
    ...section(5, [1, 1, 1, ...leb(512)]),
    ...section(7, [4, ...exported("memory", 2, 0), ...exported("cell_abi_version", 0, 0),
      ...exported("cell_alloc", 0, 1), ...exported("cell_invoke", 0, 2)]),
    // Version query recursively calls itself; the other ABI exports are valid.
    ...section(10, [3, ...body([0x10, 0]), ...body([0x41, 0x80, 1]), ...body([0x41, 0])]),
  ]));
  assert.throws(() => new WebAssembly.Instance(recursive).exports.cell_abi_version(),
    error => error instanceof RangeError || error instanceof WebAssembly.RuntimeError);
  const messages = [];
  const self = { postMessage: message => messages.push(message) };
  const realm = vm.createContext({ self, performance, ArrayBuffer, Uint8Array, DataView, RangeError, WebAssembly });
  vm.runInContext(source, realm, { filename: "worker.js" });
  await self.onmessage({ data: { id: 1, type: "invoke", module: recursive, entry_key: 0,
    request: new TextEncoder().encode('{"wire_version":1,"inputs":{},"parameters":{}}').buffer } });
  assert.deepEqual(messages.map(message => message.type), ["ready"], "recursive guest is not entered before go");
  await self.onmessage({ data: { type: "go", id: 1 } });
  assert.deepEqual(messages.map(message => message.type), ["ready", "started", "host_error"]);
  assert.equal(messages.at(-1).kind, "trap");
});

test("host RangeError outside guest export and instance boundaries remains a worker failure", async () => {
  const { messages } = await run({ hostMemoryFailure: true });
  assert.equal(messages.at(-1).type, "host_error");
  assert.equal(messages.at(-1).kind, "worker");
});
