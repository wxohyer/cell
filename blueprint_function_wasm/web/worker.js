// Trusted Cell host script. Guest bytes contain only statically checked Core WASM.
// Each worker handles one preparation OR one invocation and is then terminated.
const MAX_MODULE_BYTES = 8 * 1024 * 1024;
const MAX_MESSAGE_BYTES = 64 * 1024;
const MAX_MEMORY_BYTES = 32 * 1024 * 1024;
// All Worker timestamps are local telemetry. The supervisor owns deadlines on
// its own monotonic clock; no comparison assumes aligned Window/Worker epochs.
const now = () => performance.now();

class AbiError extends Error {
  constructor(message, kind = "protocol") {
    super(message);
    this.kind = kind;
  }
}

function guestBoundary(operation) {
  try {
    return operation();
  } catch (error) {
    // V8 can report exhausted guest call stacks as RangeError rather than
    // WebAssembly.RuntimeError. Only errors crossing an explicit instantiation
    // or guest export boundary receive this classification; host range/copy
    // errors elsewhere must retain their host/protocol category.
    if (error instanceof RangeError) throw new AbiError(error.message, "trap");
    throw error;
  }
}

function memoryView(memory) {
  if (!(memory instanceof WebAssembly.Memory) ||
      !(memory.buffer instanceof ArrayBuffer) ||
      memory.buffer.byteLength > MAX_MEMORY_BYTES) {
    throw new AbiError("guest memory exceeds cell.scalar.v1", "budget");
  }
  return new Uint8Array(memory.buffer);
}

function range(pointer, length, memoryLength, label) {
  const start = pointer >>> 0;
  const end = start + length;
  if (!start || !Number.isInteger(length) || length <= 0 ||
      end > 0x100000000 || end > memoryLength) {
    throw new AbiError(`${label} is empty, null, overflowing or outside memory`);
  }
  return [start, end];
}

const overlap = (a, b) => a[0] < b[1] && b[0] < a[1];

function prepareInvocation(module, entryKey, request) {
  if (!(module instanceof WebAssembly.Module) ||
      !Number.isInteger(entryKey) || entryKey < 0 || entryKey > 0xffffffff ||
      !(request instanceof ArrayBuffer) || !request.byteLength ||
      request.byteLength > MAX_MESSAGE_BYTES) {
    throw new AbiError("invalid trusted invocation envelope");
  }
  const instantiateStarted = now();
  const instance = guestBoundary(() => new WebAssembly.Instance(module, {}));
  const exports = instance.exports;
  const instantiated = now();
  for (const name of ["cell_abi_version", "cell_alloc", "cell_invoke"]) {
    if (typeof exports[name] !== "function") throw new AbiError(`missing ABI export ${name}`);
  }
  memoryView(exports.memory);
  return { exports, entryKey, request, instantiateMs: instantiated - instantiateStarted };
}

function invoke({ exports, entryKey, request, instantiateMs }) {
  const started = now();
  // This notification precedes every guest function, including version/alloc.
  self.postMessage({ type: "started", id: currentId, started });
  if (guestBoundary(() => exports.cell_abi_version()) !== 1) throw new AbiError("guest ABI version is not 1");
  const requestPointer = guestBoundary(() => exports.cell_alloc(request.byteLength)) >>> 0;
  const descriptorPointer = guestBoundary(() => exports.cell_alloc(8)) >>> 0;
  if (!requestPointer || !descriptorPointer) throw new AbiError("guest allocation failed", "budget");
  // Either allocation may grow memory: never reuse a detached view.
  let memory = memoryView(exports.memory);
  const requestRange = range(requestPointer, request.byteLength, memory.length, "request");
  const descriptorRange = range(descriptorPointer, 8, memory.length, "response descriptor");
  if (overlap(requestRange, descriptorRange)) throw new AbiError("allocator returned overlapping regions");
  memory.set(new Uint8Array(request), requestRange[0]);
  memory.fill(0, descriptorRange[0], descriptorRange[1]);
  const invokeStarted = now();
  const status = guestBoundary(() => exports.cell_invoke(entryKey | 0, requestPointer | 0,
    request.byteLength | 0, descriptorPointer | 0));
  const invokeFinished = now();
  if (status !== 0 && status !== 1) throw new AbiError("guest returned an unsupported ABI status");
  memory = memoryView(exports.memory);
  range(descriptorPointer, 8, memory.length, "response descriptor");
  const descriptor = new DataView(memory.buffer, descriptorPointer, 8);
  const responsePointer = descriptor.getUint32(0, true);
  const responseLength = descriptor.getUint32(4, true);
  if (responseLength > MAX_MESSAGE_BYTES) throw new AbiError("response exceeds 64 KiB", "budget");
  const responseRange = range(responsePointer, responseLength, memory.length, "response");
  if (overlap(responseRange, requestRange) || overlap(responseRange, descriptorRange)) {
    throw new AbiError("response aliases request or descriptor");
  }
  // Bounded copy owns the complete response before any value can be accepted.
  const response = memory.slice(responseRange[0], responseRange[1]);
  const finished = now();
  return { status, response, started, finished, metrics: {
    instantiate_ms: instantiateMs,
    abi_ms: finished - started,
    invoke_ms: invokeFinished - invokeStarted,
    response_copy_ms: finished - invokeFinished,
    memory_bytes: memory.byteLength,
    request_bytes: request.byteLength,
    response_bytes: response.byteLength,
  } };
}

let phase = "idle";
let currentId = 0;
let pendingInvocation = null;

function fail(error) {
  phase = "complete";
  pendingInvocation = null;
  const kind = error instanceof AbiError ? error.kind :
    error instanceof WebAssembly.RuntimeError ? "trap" :
    error instanceof WebAssembly.CompileError ? "validation" : "worker";
  self.postMessage({ type: "host_error", id: currentId, kind,
    message: String(error?.message ?? error).slice(0, 4096), finished: now() });
}

self.onmessage = async ({ data }) => {
  if (phase === "awaiting_go") {
    try {
      if (data?.type !== "go" || data.id !== currentId || Object.keys(data).length !== 2) {
        throw new AbiError("invalid execution permit");
      }
      phase = "executing";
      const invocation = pendingInvocation;
      pendingInvocation = null;
      const result = invoke(invocation);
      phase = "complete";
      self.postMessage({ type: "result", id: currentId,
        status: result.status, response: result.response.buffer,
        started: result.started, finished: result.finished, metrics: result.metrics,
      }, [result.response.buffer]);
    } catch (error) { fail(error); }
    return;
  }
  if (phase !== "idle") return; // Never accept another guest, entry or execution permit.
  phase = "preparing";
  currentId = data?.id;
  if (!Number.isSafeInteger(currentId) || currentId < 1) return;
  try {
    if (data.type === "prepare") {
      if (!(data.bytes instanceof ArrayBuffer) || !data.bytes.byteLength ||
          data.bytes.byteLength > MAX_MODULE_BYTES) {
        throw new AbiError("invalid module preparation buffer", "budget");
      }
      const started = now();
      const module = await WebAssembly.compile(data.bytes);
      phase = "complete";
      self.postMessage({ type: "compiled", id: currentId, module, compile_ms: now() - started });
    } else if (data.type === "invoke") {
      // The profile forbids start sections. Instantiating and checking exports
      // here runs no guest export; wait for the supervisor's timed permit.
      pendingInvocation = prepareInvocation(data.module, data.entry_key, data.request);
      phase = "awaiting_go";
      self.postMessage({ type: "ready", id: currentId });
    } else {
      throw new AbiError("unknown worker operation");
    }
  } catch (error) { fail(error); }
};
