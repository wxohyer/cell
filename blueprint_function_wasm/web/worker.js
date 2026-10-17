import {ANIMATOR_TASK_PROFILE,animatorRequest,validateAnimatorReply} from "./animator-task.js";
import {PUBLIC_NUMBER_TASK_PROFILE, numberRequest, validateNumberReply} from "./number-task.js";
import { HOST_TASK_PROFILE, HOST_TASK_LIMITS, progress, validateReply } from "./host-task.js";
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

function prepareInvocation(module, entryKey, request, profile) {
  if (profile !== undefined && profile !== "cell.scalar.v1" && profile !== "cell.typed.v1") throw new AbiError("unsupported trusted data profile");
  const messageBytes = profile === "cell.typed.v1" ? 1024 * 1024 : MAX_MESSAGE_BYTES;
  if (!(module instanceof WebAssembly.Module) ||
      !Number.isInteger(entryKey) || entryKey < 0 || entryKey > 0xffffffff ||
      !(request instanceof ArrayBuffer) || !request.byteLength ||
      request.byteLength > messageBytes) {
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
  return { exports, entryKey, request, messageBytes, instantiateMs: instantiated - instantiateStarted };
}

function invoke({ exports, entryKey, request, messageBytes, instantiateMs }) {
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
  if (responseLength > messageBytes) throw new AbiError("response exceeds its data profile budget", "budget");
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

// The same guest instance remains suspended between real parent replies.
function prepareHostInvocation(module, entryKey, request, context, numberOp = null, animator = false) {
  if (!(module instanceof WebAssembly.Module) || !Number.isInteger(entryKey) || entryKey < 0 || entryKey > 0xffffffff ||
      !(request instanceof ArrayBuffer) || !request.byteLength || request.byteLength > MAX_MESSAGE_BYTES ||
      !(context instanceof ArrayBuffer) || context.byteLength !== HOST_TASK_LIMITS.tokenBytes || !new Uint8Array(context).some(Boolean)) throw new AbiError("invalid Host Task envelope");
  const setup = now();
  const exports = guestBoundary(() => new WebAssembly.Instance(module, {})).exports;
  for (const name of ["cell_abi_version", "cell_alloc", "cell_host_step"]) if (typeof exports[name] !== "function") throw new AbiError(`missing Host Task export ${name}`);
  memoryView(exports.memory);
  const instantiateMs = now() - setup;
  let started = null, requestPointer, descriptorPointer, replyPointer, requestRange, descriptorRange, replyRange;
  let outstanding = null, sequence = 0, completed = 0n, total = null, processed = 0;
  return { run(reply) {
    if (started === null) {
      if (reply !== undefined) throw new AbiError("unexpected initial Host reply");
      started = now(); self.postMessage({type:"started", id:currentId, started});
      if (guestBoundary(() => exports.cell_abi_version()) !== 1) throw new AbiError("Host Task version differs");
      requestPointer = guestBoundary(() => exports.cell_alloc(request.byteLength)) >>> 0;
      descriptorPointer = guestBoundary(() => exports.cell_alloc(8)) >>> 0;
      replyPointer = guestBoundary(() => exports.cell_alloc(16)) >>> 0;
      const memory = memoryView(exports.memory);
      requestRange = range(requestPointer, request.byteLength, memory.length, "Host Task input");
      descriptorRange = range(descriptorPointer, 8, memory.length, "Host Task descriptor");
      replyRange = range(replyPointer, 16, memory.length, "Host Task reply");
      if (overlap(requestRange, descriptorRange) || overlap(requestRange, replyRange) || overlap(descriptorRange, replyRange)) throw new AbiError("Host Task allocator overlaps");
      memory.set(new Uint8Array(request), requestPointer);
    } else {
      try { if(numberOp!==null)(animator?validateAnimatorReply:validateNumberReply)(new Uint8Array(reply),outstanding);else validateReply(new Uint8Array(reply), outstanding); } catch (e) { throw new AbiError(e.message); }
      memoryView(exports.memory).set(new Uint8Array(reply), replyPointer);
    }
    memoryView(exports.memory).fill(0, descriptorRange[0], descriptorRange[1]);
    const status = guestBoundary(() => exports.cell_host_step(entryKey|0, requestPointer|0, request.byteLength|0,
      reply === undefined ? 0 : replyPointer|0, reply === undefined ? 0 : 16, descriptorPointer|0));
    const memory = memoryView(exports.memory), descriptor = new DataView(memory.buffer, descriptorPointer, 8);
    const pointer = descriptor.getUint32(0,true), length = descriptor.getUint32(4,true);
    if (length > MAX_MESSAGE_BYTES) throw new AbiError("Host Task response exceeds budget", "budget");
    const responseRange = range(pointer, length, memory.length, "Host Task response");
    if (overlap(responseRange, requestRange) || overlap(responseRange, descriptorRange) || overlap(responseRange, replyRange)) throw new AbiError("Host Task response aliases protected regions");
    if (status === 2) {
      if (length !== 24) throw new AbiError("Host Task progress length differs");
      let next;
      try { next = numberOp!==null ? (animator?animatorRequest:numberRequest)(memory.slice(pointer,pointer+length),numberOp) : progress(memory.slice(pointer, pointer+length)); } catch (e) { throw new AbiError(e.message); }
      if (next.seq !== sequence+1 || (numberOp!==null&&sequence!==0) || (numberOp===null&&(next.completed < completed || (total !== null && next.total !== total))) ||
          (processed += HOST_TASK_LIMITS.requestBytes+HOST_TASK_LIMITS.replyBytes) > HOST_TASK_LIMITS.bytes) throw new AbiError("Host Task progress order/budget differs");
      sequence = next.seq; completed = next.completed; total = next.total; outstanding = next;
      const wire = new Uint8Array(HOST_TASK_LIMITS.requestBytes);
      wire.set(new Uint8Array(context)); wire.set(memory.subarray(pointer,pointer+length), HOST_TASK_LIMITS.tokenBytes);
      return {yield: wire, number:numberOp!==null, animator};
    }
    if (status !== 0 && status !== 1) throw new AbiError("invalid Host Task terminal status");
    return { status, response: memory.slice(pointer,pointer+length), started, finished: now(), metrics: {
      instantiate_ms: instantiateMs, abi_ms:now()-started, memory_bytes:memory.byteLength,
      request_bytes:request.byteLength, response_bytes:length, host_requests:sequence, host_bytes:processed,
    }};
  }};
}
function runPendingHost(reply) {
  const result = pendingInvocation.run(reply);
  if (result.yield) {
    phase = "awaiting_host";
    self.postMessage({type:result.animator?"animator_request":result.number?"number_request":"host_request",id:currentId,request:result.yield.buffer}, [result.yield.buffer]);
  } else {
    phase = "complete"; pendingInvocation = null;
    self.postMessage({type:"result",id:currentId,status:result.status,response:result.response.buffer,
      started:result.started,finished:result.finished,metrics:result.metrics}, [result.response.buffer]);
  }
}

// Independently bounded cell.buffer.v1 imports. These tables belong to this
// invocation only; their integer slots are transport tokens, never Runtime IDs.
const BUFFER_LIMITS = Object.freeze({ controlBytes: 65536, errorBytes: 4096,
  chunkBytes: 65536, hostCalls: 4096, blockBytes: 8388608, inputBytes: 16777216,
  outputBytes: 16777216, processingBytes: 134217728, slots: 256 });
function prepareBufferInvocation(module, entryKey, request, inputs, admittedOutputCapacity) {
  if (!(module instanceof WebAssembly.Module) || !Number.isInteger(entryKey) ||
      entryKey < 0 || entryKey > 0xffffffff || !(request instanceof ArrayBuffer) ||
      !request.byteLength || request.byteLength > BUFFER_LIMITS.controlBytes ||
      !Array.isArray(inputs) || inputs.length > BUFFER_LIMITS.slots ||
      !Number.isSafeInteger(admittedOutputCapacity) || admittedOutputCapacity < 0 ||
      admittedOutputCapacity > BUFFER_LIMITS.outputBytes) {
    throw new AbiError("invalid buffer invocation envelope");
  }
  const inputTable = new Map(), outputTable = new Map();
  let inputBytes = 0, outputCapacity = 0, processed = 0, calls = 0;
  let completed = null, instance = null, fault = null;
  const positive = (n, label) => {
    if (!Number.isInteger(n) || n < 0) throw new AbiError(`${label} is negative`);
    return n;
  };
  for (const input of inputs) {
    if (!input || Object.keys(input).length !== 2 || !Number.isInteger(input.slot) ||
        input.slot < 1 || input.slot > 0x7fffffff || inputTable.has(input.slot) ||
        !(input.bytes instanceof ArrayBuffer) || input.bytes.byteLength > BUFFER_LIMITS.blockBytes) {
      throw new AbiError("invalid or duplicate input buffer slot");
    }
    inputBytes += input.bytes.byteLength;
    if (inputBytes > BUFFER_LIMITS.inputBytes) throw new AbiError("input aggregate budget", "budget");
    inputTable.set(input.slot, new Uint8Array(input.bytes));
  }
  const count = n => {
    if (completed) throw new AbiError("host call after complete");
    if (++calls > BUFFER_LIMITS.hostCalls || (processed += n) > BUFFER_LIMITS.processingBytes)
      throw new AbiError("buffer processing budget", "budget");
  };
  const view = (ptr, len) => {
    positive(ptr, "pointer"); positive(len, "length");
    if (len > BUFFER_LIMITS.chunkBytes) throw new AbiError("chunk budget", "budget");
    const memory = memoryView(instance.exports.memory); // memory.grow can detach a former view
    if (len === 0) return new Uint8Array(memory.buffer, 0, 0);
    const [start] = range(ptr, len, memory.byteLength, "buffer range");
    return new Uint8Array(memory.buffer, start, len);
  };
  const guarded = fn => (...args) => {
    try { if (fault) return -1; return fn(...args); }
    catch (error) { fault = error; return -1; }
  };
  const imports = { "cell.buffer.v1": {
    control_len: guarded(() => { count(0); return request.byteLength; }),
    control_read: guarded((dst, capacity) => {
      positive(capacity, "control capacity");
      if (capacity < request.byteLength) throw new AbiError("control capacity too small");
      count(request.byteLength); view(dst, request.byteLength).set(new Uint8Array(request));
      return request.byteLength;
    }),
    input_len: guarded(slot => { count(0); const b = inputTable.get(slot);
      if (!b) throw new AbiError("unknown input slot"); return b.byteLength; }),
    input_read: guarded((slot, offset, dst, length) => {
      positive(offset, "input offset"); positive(length, "input length"); count(length);
      const b = inputTable.get(slot);
      if (!b || offset + length > b.byteLength) throw new AbiError("input range");
      view(dst, length).set(b.subarray(offset, offset + length)); return length;
    }),
    output_create: guarded(capacity => {
      positive(capacity, "output capacity"); count(0);
      if (capacity > BUFFER_LIMITS.blockBytes || outputTable.size >= BUFFER_LIMITS.slots ||
          outputCapacity + capacity > admittedOutputCapacity) throw new AbiError(`output capacity budget: reserved=${outputCapacity}, requested=${capacity}, admitted=${admittedOutputCapacity}`, "budget");
      const slot = outputTable.size + 1;
      outputTable.set(slot, {bytes: new Uint8Array(capacity), length: 0, sealed: false});
      outputCapacity += capacity; return slot;
    }),
    output_write: guarded((slot, src, length) => {
      positive(length, "output length"); count(length);
      const b = outputTable.get(slot);
      if (!b || b.sealed || b.length + length > b.bytes.byteLength) throw new AbiError("output write ownership/capacity", "budget");
      b.bytes.set(view(src, length), b.length); b.length += length; return 0;
    }),
    output_seal: guarded(slot => {
      count(0); const b = outputTable.get(slot);
      if (!b || b.sealed) throw new AbiError("unknown or already sealed output");
      b.sealed = true; return 0;
    }),
    complete: guarded((status, src, length) => {
      positive(length, "completion length"); count(length);
      if (![0, 1].includes(status) || !length || length > BUFFER_LIMITS.controlBytes ||
          (status === 1 && length > BUFFER_LIMITS.errorBytes)) throw new AbiError("completion status/size");
      completed = {status, response: view(src, length).slice()}; return 0;
    }),
  }};
  const instantiateStarted = now();
  instance = guestBoundary(() => new WebAssembly.Instance(module, imports));
  if (typeof instance.exports.cell_buffer_abi_version !== "function" ||
      typeof instance.exports.cell_buffer_invoke !== "function") throw new AbiError("missing buffer ABI exports");
  memoryView(instance.exports.memory);
  return {run() {
    const started = now(); self.postMessage({type: "started", id: currentId, started});
    if (guestBoundary(() => instance.exports.cell_buffer_abi_version()) !== 1) throw new AbiError("buffer ABI version");
    const invokeStarted = now();
    const status = guestBoundary(() => instance.exports.cell_buffer_invoke(entryKey | 0));
    const invokeFinished = now();
    if (fault) throw fault;
    if (!completed || completed.status !== status) throw new AbiError("missing or inconsistent buffer completion");
    let control;
    try { control = JSON.parse(new TextDecoder("utf-8", {fatal: true}).decode(completed.response)); }
    catch { throw new AbiError("buffer completion control is not valid UTF-8 JSON"); }
    const buffers = [], used = new Set();
    if (status === 0 && [...outputTable.values()].some(b => !b.sealed)) throw new AbiError("unsealed owned output at completion");
    if (status === 0) {
      if (!control.outputs || typeof control.outputs !== "object" || Array.isArray(control.outputs)) throw new AbiError("missing output tuple");
      for (const value of Object.values(control.outputs)) {
        if (value?.kind !== "bytes") continue;
        const b = outputTable.get(value.slot);
        if (!b || !b.sealed || used.has(value.slot) || value.length !== b.length) throw new AbiError("unowned/unsealed/duplicate output reference");
        used.add(value.slot);
        // Transfer the existing capacity allocation. Main Rust validates the
        // exact logical length; no unreserved output-sized copy is made here.
        buffers.push({slot: value.slot, bytes: b.bytes.buffer, length: b.length});
      }
    }
    if (status === 0 && used.size !== outputTable.size) throw new AbiError("unreturned owned output slot");
    const finished = now();
    return {status, response: completed.response, buffers, started, finished,
      metrics: {instantiate_ms: invokeStarted - instantiateStarted, invoke_ms: invokeFinished - invokeStarted,
        memory_bytes: memoryView(instance.exports.memory).byteLength, request_bytes: request.byteLength,
        input_bytes: inputBytes, output_capacity_bytes: outputCapacity, admitted_output_capacity: admittedOutputCapacity, host_calls: calls, processing_bytes: processed}};
  }};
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
  if (phase === "awaiting_host") {
    try {
      if (data?.type !== "host_reply" || data.id !== currentId || Object.keys(data).length !== 3 ||
          !(data.reply instanceof ArrayBuffer) || data.reply.byteLength !== HOST_TASK_LIMITS.guestReplyBytes) throw new AbiError("invalid Host Task resume envelope");
      phase = "executing"; runPendingHost(data.reply);
    } catch (error) { fail(error); }
    return;
  }
  if (phase === "awaiting_go") {
    try {
      if (data?.type !== "go" || data.id !== currentId || Object.keys(data).length !== 2) {
        throw new AbiError("invalid execution permit");
      }
      phase = "executing";
      if (pendingInvocation.hostTask) { runPendingHost(); return; }
      const invocation = pendingInvocation;
      pendingInvocation = null;
      const result = invocation.run ? invocation.run() : invoke(invocation);
      phase = "complete";
      self.postMessage({ type: "result", id: currentId,
        status: result.status, response: result.response.buffer,
        started: result.started, finished: result.finished, metrics: result.metrics,
      ...(result.buffers ? {buffers: result.buffers} : {}),
      }, [result.response.buffer, ...(result.buffers ?? []).map(b => b.bytes)]);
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
      if(data.profile===ANIMATOR_TASK_PROFILE&&![4,5].includes(data.animator_op))throw new AbiError("exact Animator operation required");
      if(data.profile===PUBLIC_NUMBER_TASK_PROFILE&&![2,3].includes(data.number_op))throw new AbiError("exact Number operation required");
      pendingInvocation = data.profile === HOST_TASK_PROFILE ?
        Object.assign(prepareHostInvocation(data.module,data.entry_key,data.request,data.host_context), {hostTask:true}) :
        data.profile === ANIMATOR_TASK_PROFILE ?
        Object.assign(prepareHostInvocation(data.module,data.entry_key,data.request,data.host_context,data.animator_op,true),{hostTask:true}) :
        data.profile === PUBLIC_NUMBER_TASK_PROFILE ?
        Object.assign(prepareHostInvocation(data.module,data.entry_key,data.request,data.host_context,data.number_op),{hostTask:true}) :
        data.profile === "cell.buffer.v1" ?
        prepareBufferInvocation(data.module, data.entry_key, data.request, data.inputs, data.output_capacity) :
        prepareInvocation(data.module, data.entry_key, data.request, data.profile);
      phase = "awaiting_go";
      self.postMessage({ type: "ready", id: currentId });
    } else {
      throw new AbiError("unknown worker operation");
    }
  } catch (error) { fail(error); }
};
