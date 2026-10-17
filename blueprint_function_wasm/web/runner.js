import {ANIMATOR_TASK_PROFILE,animatorFailure} from "./animator-task.js";
import {PUBLIC_NUMBER_TASK_PROFILE, numberFailure} from "./number-task.js";
import {HOST_TASK_PROFILE, HOST_TASK_LIMITS} from "./host-task.js";
// Browser host for cell.scalar.v1. Importing this module does not start a guest.
export const SCALAR_PROBE_LIMITS = Object.freeze({
  active: 2, queued: 16, preparing: 1, prepareQueued: 4,
  wallMs: 2000, prepareMs: 10000,
  moduleBytes: 8 * 1024 * 1024, messageBytes: 64 * 1024,
  stringBytes: 32 * 1024, memoryBytes: 32 * 1024 * 1024,
  cacheEntries: 8, cacheBytes: 32 * 1024 * 1024,
  stagingBytes: 1024 * 1024,
});
export const TYPED_TASK_LIMITS = Object.freeze({messageBytes: 1024 * 1024, stagingBytes: 64 * 1024 * 1024, callStagingBytes: 36 * 1024 * 1024});
export const BUFFER_TASK_LIMITS = Object.freeze({controlBytes: 65536, errorBytes: 4096,
  chunkBytes: 65536, hostCalls: 4096, blockBytes: 8388608, inputBytes: 16777216,
  outputBytes: 16777216, processingBytes: 134217728, slots: 256});
export const BUFFER_TRANSPORT_LIMITS = Object.freeze({inputBytes: 32 * 1024 * 1024, outputBytes: 32 * 1024 * 1024});
const clock = () => performance.now();
const digestPattern = /^sha256:[0-9a-f]{64}$/;
const encoder = new TextEncoder();
const decoder = new TextDecoder("utf-8", { fatal: true });

function boundedUtf8(text, maximum) {
  text = String(text);
  let bytes = 0, end = 0;
  for (const character of text) {
    const point = character.codePointAt(0);
    const count = point <= 0x7f ? 1 : point <= 0x7ff ? 2 : point <= 0xffff ? 3 : 4;
    if (bytes + count > maximum) break;
    bytes += count;
    end += character.length;
  }
  return text.slice(0, end);
}

export class WasmTaskError extends Error {
  constructor(kind, message, code = `cell.wasm.${kind}`, field) {
    const boundedCode = typeof code === "string" && /^[a-z][a-z0-9_.-]{0,192}$/.test(code) ?
      code : `cell.wasm.${kind}`;
    const boundedField = typeof field === "string" && /^[a-z][a-z0-9_-]{0,63}$/.test(field) ? field : undefined;
    super(boundedUtf8(message, 4096 - boundedCode.length - (boundedField?.length ?? 0)));
    this.name = "WasmTaskError";
    this.kind = kind;
    this.code = boundedCode;
    if (boundedField !== undefined) this.field = boundedField;
  }
  toJSON() { return { kind: this.kind, code: this.code, message: this.message,
    ...(this.field === undefined ? {} : { field: this.field }) }; }
}

function bridgeError(kind, failure) {
  if (failure instanceof WasmTaskError) return failure;
  try {
    const detail = JSON.parse(String(failure));
    if (typeof detail.code === "string" && typeof detail.message === "string") {
      // Only this fixed trusted Rust code refines preparation classification.
      // The guest/diagnostic's own `kind` remains ignored.
      const selected = kind === "validation" && detail.code === "cell.wasm.identity_mismatch" ?
        "identity_mismatch" : kind;
      return new WasmTaskError(selected, detail.message, detail.code, detail.field);
    }
  } catch { /* non-JSON Rust/engine errors stay in the host-selected category */ }
  return new WasmTaskError(kind, failure?.message ?? failure);
}

function sameOriginUrl(value, base = import.meta.url) {
  const url = new URL(value, base);
  if (typeof location !== "undefined" &&
      (url.origin !== location.origin || !["http:", "https:"].includes(url.protocol))) {
    throw new WasmTaskError("validation", "host scripts and probe assets must use the current HTTP(S) origin");
  }
  return url.href;
}

// Capture intrinsics once: caller subclasses/own properties must not underreport
// allocation capacity or replace the backing buffer between preflight and copy.
const typedArrayPrototype = Object.getPrototypeOf(Uint8Array.prototype);
const typedArrayByteLength = Object.getOwnPropertyDescriptor(typedArrayPrototype, "byteLength").get;
const typedArrayByteOffset = Object.getOwnPropertyDescriptor(typedArrayPrototype, "byteOffset").get;
const typedArrayBuffer = Object.getOwnPropertyDescriptor(typedArrayPrototype, "buffer").get;
const arrayBufferByteLength = Object.getOwnPropertyDescriptor(ArrayBuffer.prototype, "byteLength").get;
function actualByteView(value) {
  if (value instanceof Uint8Array) {
    const buffer = typedArrayBuffer.call(value);
    arrayBufferByteLength.call(buffer); // rejects SharedArrayBuffer and proxies
    return new Uint8Array(buffer, typedArrayByteOffset.call(value), typedArrayByteLength.call(value));
  }
  if (value instanceof ArrayBuffer) return new Uint8Array(value, 0, arrayBufferByteLength.call(value));
  throw new WasmTaskError("input", "unshared actual byte buffer required");
}

function ownedBytes(value, maximum, label, kind = "input") {
  let bytes;
  try { bytes = actualByteView(value); }
  catch { throw new WasmTaskError(kind, `${label} must be an unshared byte buffer`); }
  if (!bytes.byteLength || bytes.byteLength > maximum) {
    throw new WasmTaskError("budget", `${label} exceeds its nonempty ${maximum}-byte budget`);
  }
  return new Uint8Array(bytes); // also copies Buffer and offset views correctly
}

function requestBytes(value, maximum = SCALAR_PROBE_LIMITS.messageBytes) {
  if (typeof value === "string") {
    if (value.length > maximum) {
      throw new WasmTaskError("budget", "request text exceeds its profile budget before UTF-8 encoding");
    }
    value = encoder.encode(value);
  }
  else if (!(value instanceof Uint8Array) && !(value instanceof ArrayBuffer)) {
    try {
      const json = JSON.stringify(value);
      if (typeof json !== "string" || json.length > maximum) {
        throw new WasmTaskError("budget", "request JSON exceeds its profile budget before UTF-8 encoding");
      }
      value = encoder.encode(json);
    }
    catch (error) { throw bridgeError("input", error); }
  }
  return ownedBytes(value, maximum, "request");
}

const exactKeys = (value, keys) => value && typeof value === "object" &&
  !Array.isArray(value) && Object.keys(value).length === keys.length &&
  keys.every(key => Object.hasOwn(value, key));

function freezeTree(value) {
  if (value instanceof ArrayBuffer || ArrayBuffer.isView(value)) return value;
  if (value && typeof value === "object") {
    for (const child of Object.values(value)) freezeTree(child);
    Object.freeze(value);
  }
  return value;
}

function clockProtocolError(message, job, data, receivedAt, phase) {
  const finite = value => Number.isFinite(value) ? value : null;
  const diagnostics = {
    phase,
    host_clock: "window.performance.now",
    worker_clock: "worker.performance.now",
    go_issued: job.executionIssuedAt !== null,
    already_started: job.started !== null,
    host_dispatched: finite(job.dispatchedAt),
    host_go: finite(job.executionIssuedAt),
    host_received: finite(receivedAt),
    host_deadline: finite(job.deadline),
    host_since_go_ms: job.executionIssuedAt === null ? null : finite(receivedAt - job.executionIssuedAt),
    stored_worker_started: finite(job.started),
    message_worker_started: finite(data.started),
    message_worker_finished: finite(data.finished),
    worker_elapsed_ms: finite(data.finished - data.started),
    response_start_matches: data.started === job.started,
  };
  return new WasmTaskError("protocol", `${message}; host timing diagnostics=${JSON.stringify(diagnostics)}`);
}

/** One executor belongs to one project/owner task host. It owns all acceptance
 * gates; external callers receive opaque handles, never mutable guest instances.
 * `validator` is the initialized generated wasm-bindgen module supplied by the
 * trusted composition root. Use create() to load that module from a same-origin URL.
 */
export class WasmTaskExecutor {
  #validator;
  #workerUrl;
  #limits;
  #closed = false;
  #sequence = 0;
  #handles = new WeakMap();
  #cache = new Map();
  #cacheBytes = 0;
  #prepareQueue = [];
  #taskQueue = [];
  #preparing = new Set();
  #active = new Set();
  #staging = 0;
  #typedStaging = 0;
  #outputTransportBytes = 0;
  #inputTransportBytes = 0;
  #outputReservedBytes = 0;
  #counts = { accepted: 0, failed: 0, cancelled: 0, lateMessages: 0 };

  constructor({ validator, workerUrl = new URL("./worker.js", import.meta.url), limits = {} }) {
    if (typeof validator?.WebValidatedModule !== "function") {
      throw new WasmTaskError("validation", "initialize the shared Rust validator first");
    }
    this.#validator = validator;
    this.#workerUrl = sameOriginUrl(workerUrl);
    const values = { ...SCALAR_PROBE_LIMITS };
    for (const [key, value] of Object.entries(limits)) {
      if (!["active", "queued", "prepareQueued", "wallMs", "prepareMs"].includes(key) ||
          !Number.isSafeInteger(value) || value < 1 || value > values[key]) {
        throw new WasmTaskError("validation", "probe limits may only be tightened");
      }
      values[key] = value;
    }
    this.#limits = Object.freeze(values);
  }

  static async create({ validatorUrl = "./pkg/cell_blueprint_function_wasm.js", ...options } = {}) {
    const module = await import(sameOriginUrl(validatorUrl));
    await module.default();
    return new WasmTaskExecutor({ ...options, validator: module });
  }

  get limits() { return this.#limits; }
  get statistics() {
    return Object.freeze({ ...this.#counts, active: this.#active.size, queued: this.#taskQueue.length,
      preparing: this.#preparing.size, prepareQueued: this.#prepareQueue.length,
      cacheEntries: this.#cache.size, cacheBytes: this.#cacheBytes, stagingBytes: this.#staging, typedStagingBytes: this.#typedStaging, outputTransportBytes: this.#outputTransportBytes, inputTransportBytes: this.#inputTransportBytes, outputReservedBytes: this.#outputReservedBytes,
    });
  }

  isPrepared(handle) {
    const token = this.#handles.get(handle);
    return !this.#closed && !!token && this.#cache.get(token.digest)?.token === token.token;
  }

  prepare(moduleBytes, approvedDigest, { signal } = {}) {
    if (this.#closed) return Promise.reject(new WasmTaskError("unavailable", "executor is closed"));
    if (signal?.aborted) return Promise.reject(new WasmTaskError("cancelled", "preparation cancelled"));
    if (this.#preparing.size >= 1 && this.#prepareQueue.length >= this.#limits.prepareQueued) {
      return Promise.reject(new WasmTaskError("queue_full", "module preparation queue is full"));
    }
    let bytes, wrapper, descriptor;
    const validationStarted = clock();
    try {
      if (!digestPattern.test(approvedDigest)) throw new WasmTaskError("identity_mismatch", "approved SHA-256 is required");
      bytes = ownedBytes(moduleBytes, this.#limits.moduleBytes, "module", "validation");
      wrapper = new this.#validator.WebValidatedModule(bytes, approvedDigest);
      descriptor = freezeTree(JSON.parse(wrapper.descriptor_json()));
      if (descriptor.module_digest !== approvedDigest) throw new WasmTaskError("identity_mismatch", "validator digest mismatch");
    } catch (error) {
      wrapper?.free();
      return Promise.reject(bridgeError("validation", error));
    }
    const cached = this.#cache.get(approvedDigest);
    if (cached) {
      wrapper.free();
      this.#touch(cached);
      return Promise.resolve(this.#handle(cached, true));
    }
    return this.#admit("prepare", { bytes, wrapper, descriptor, digest: approvedDigest,
      bytesLength: bytes.length, validationMs: clock() - validationStarted }, signal);
  }

  invoke(handle, functionId, request, options = {}) {return this.#invokeData(handle,functionId,request,options,false);}
  invokeTyped(handle, functionId, request, options = {}) {return this.#invokeData(handle,functionId,request,options,true);}
  invokeHost(handle, functionId, request, options = {}) {return this.#invokeData(handle,functionId,request,options,false,true);}
  invokePublicNumber(handle,functionId,request,options={}){return this.#invokeData(handle,functionId,request,options,false,false,true);}
  invokeAnimator(handle,functionId,request,options={}){return this.#invokeData(handle,functionId,request,options,false,false,false,true);}
  #invokeData(handle, functionId, request, { signal, onStarted, hostContext } = {}, typed, host = false, number = false, animator = false) {
    if (this.#closed) return Promise.reject(new WasmTaskError("unavailable", "executor is closed"));
    if (signal?.aborted) return Promise.reject(new WasmTaskError("cancelled", "task cancelled"));
    if (this.#active.size >= this.#limits.active && this.#taskQueue.length >= this.#limits.queued) {
      return Promise.reject(new WasmTaskError("queue_full", "task queue is full"));
    }
    const token = this.#handles.get(handle);
    const entry = token && this.#cache.get(token.digest);
    if (!entry || entry.token !== token.token) {
      return Promise.reject(new WasmTaskError("unavailable", "module handle belongs to another executor or was evicted"));
    }
    let bytes, entryKey, hostSession, hostContextBytes, onProgress, numberSession, onNumberRequest, numberOp, animatorSession, onAnimatorRequest, animatorOp;
    const validationStarted = clock();
    try {
      if (entry.descriptor.section.profile !== (animator?ANIMATOR_TASK_PROFILE:number?PUBLIC_NUMBER_TASK_PROFILE:host ? HOST_TASK_PROFILE : typed ? "cell.typed.v1" : "cell.scalar.v1")) throw new WasmTaskError("input", "invocation profile differs from frozen module");
      bytes = requestBytes(request, typed ? TYPED_TASK_LIMITS.messageBytes : this.#limits.messageBytes);
      entryKey = animator?entry.wrapper.validate_animator_request(functionId,bytes):number?entry.wrapper.validate_number_request(functionId,bytes):host ? entry.wrapper.validate_host_request(functionId,bytes) : typed ? entry.wrapper.validate_typed_request(functionId, bytes) : entry.wrapper.validate_request(functionId, bytes);
      if(number){
        if(typeof hostContext?.onNumberRequest!=="function")throw new WasmTaskError("unavailable","trusted Number context required");
        hostContextBytes=ownedBytes(hostContext.token,32,"Number context");if(hostContextBytes.length!==32)throw new WasmTaskError("input","Number context must be 32 bytes");
        numberSession=entry.wrapper.number_session(functionId,hostContextBytes);onNumberRequest=hostContext.onNumberRequest;
        const spec=entry.descriptor.section.library.functions.find(spec=>spec.id===functionId);
        numberOp=spec.capabilities[0]==="ui.public_property.read"?2:3;
      }
      if(animator){
        if(typeof hostContext?.onAnimatorRequest!=="function")throw new WasmTaskError("unavailable","trusted Animator context required");
        hostContextBytes=ownedBytes(hostContext.token,32,"Animator context");if(hostContextBytes.length!==32)throw new WasmTaskError("input","Animator context must be 32 bytes");
        animatorSession=entry.wrapper.animator_session(functionId,hostContextBytes);onAnimatorRequest=hostContext.onAnimatorRequest;
        const spec=entry.descriptor.section.library.functions.find(spec=>spec.id===functionId);
        animatorOp=spec.capabilities[0]==="animator.get_phase"?4:5;
      }
      if (host) {
        if (typeof hostContext?.onProgress !== "function") throw new WasmTaskError("unavailable", "trusted progress context required");
        hostContextBytes = ownedBytes(hostContext.token, HOST_TASK_LIMITS.tokenBytes, "Host context");
        if (hostContextBytes.length !== HOST_TASK_LIMITS.tokenBytes) throw new WasmTaskError("input", "Host context must be 32 bytes");
        hostSession = entry.wrapper.host_session(functionId, hostContextBytes);
        onProgress = hostContext.onProgress;
      }
    } catch (error) { return Promise.reject(bridgeError("input", error)); }
    entry.users += 1; // queued calls also pin their exact contract/module
    this.#touch(entry);
    return this.#admit("invoke", { entry, functionId, entryKey, bytes, onStarted, typed,
      hostSession, hostContextBytes, onProgress, numberSession, onNumberRequest, numberOp, animatorSession, onAnimatorRequest, animatorOp,
      requestValidationMs: clock() - validationStarted }, signal);
  }

  invokeBuffer(handle, functionId, control, inputs, {signal, onStarted, outputCapacity} = {}) {
    if (this.#closed) return Promise.reject(new WasmTaskError("unavailable", "executor is closed"));
    if (signal?.aborted) return Promise.reject(new WasmTaskError("cancelled", "task cancelled"));
    if (this.#active.size >= this.#limits.active && this.#taskQueue.length >= this.#limits.queued)
      return Promise.reject(new WasmTaskError("queue_full", "task queue is full"));
    const token = this.#handles.get(handle), entry = token && this.#cache.get(token.digest);
    if (!entry || entry.token !== token.token) return Promise.reject(new WasmTaskError("unavailable", "foreign or evicted module"));
    let bytes, entryKey, buffers, inputReservation = 0, outputReservation = 0;
    const validationStarted = clock();
    try {
      if (outputCapacity !== undefined && (!Number.isSafeInteger(outputCapacity) || outputCapacity < 0 || outputCapacity > BUFFER_TASK_LIMITS.outputBytes))
        throw new WasmTaskError("input", "outputCapacity must be an integer from zero through the SDK output limit");
      if (typeof ArrayBuffer.prototype.transfer !== "function") throw new WasmTaskError("unavailable", "buffer profile requires explicit ArrayBuffer transfer disposal");
      if (entry.descriptor.section.profile !== "cell.buffer.v1") throw new WasmTaskError("input", "buffer profile required");
      if (typeof entry.wrapper.buffer_limits_json !== "function" ||
          !equivalent(JSON.parse(entry.wrapper.buffer_limits_json()), BUFFER_TASK_LIMITS))
        throw new WasmTaskError("validation", "Worker buffer limits differ from shared SDK limits");
      const spec = entry.descriptor.section.library.functions.find(spec => spec.id === functionId);
      if (!spec) throw new WasmTaskError("input", "function is absent from the frozen contract");
      const declaredCapacity = Math.min(BUFFER_TASK_LIMITS.outputBytes, spec.outputs.reduce((sum, field) =>
        sum + (field.value_type === "bytes" ? Math.min(BUFFER_TASK_LIMITS.blockBytes,
          field.constraints?.kind === "bytes" ? field.constraints.max_bytes : BUFFER_TASK_LIMITS.blockBytes) : 0), 0));
      outputCapacity = Math.min(declaredCapacity, outputCapacity ?? declaredCapacity);
      bytes = requestBytes(control);
      if (!Array.isArray(inputs) || inputs.length > BUFFER_TASK_LIMITS.slots) throw new WasmTaskError("input", "finite input table required");
      const used = new Set(), normalizedInputs = []; let total = 0;
      // Validate lengths before allocating transport copies.
      for (const input of inputs) {
        if (normalizedInputs.length >= BUFFER_TASK_LIMITS.slots || !exactKeys(input, ["slot", "bytes"]))
          throw new WasmTaskError("input", "finite exact input transport records required");
        const slot = input.slot, source = actualByteView(input.bytes);
        if (!Number.isInteger(slot) || slot < 1 || slot > 0x7fffffff || used.has(slot))
          throw new WasmTaskError("input", "invalid or duplicate input transport slot");
        used.add(slot); total += source.byteLength;
        if (source.byteLength > BUFFER_TASK_LIMITS.blockBytes || total > BUFFER_TASK_LIMITS.inputBytes)
          throw new WasmTaskError("budget", "input transport budget exceeded");
        normalizedInputs.push({slot, bytes: source});
      }
      // Rust borrows the caller buffers for preflight. Copies are made only
      // after whole request validation, and transferred once to its Worker.
      entryKey = entry.wrapper.validate_buffer_request(functionId, bytes, normalizedInputs);
      if (this.#inputTransportBytes + total > BUFFER_TRANSPORT_LIMITS.inputBytes ||
          this.#outputReservedBytes + this.#outputTransportBytes + outputCapacity > BUFFER_TRANSPORT_LIMITS.outputBytes)
        throw new WasmTaskError("budget", "aggregate buffer transport capacity is full");
      this.#inputTransportBytes += total; inputReservation = total;
      this.#outputReservedBytes += outputCapacity; outputReservation = outputCapacity;
      buffers = [];
      for (const input of normalizedInputs) buffers.push({slot: input.slot, bytes: new Uint8Array(input.bytes).buffer});
    } catch (error) {
      this.#inputTransportBytes -= inputReservation; this.#outputReservedBytes -= outputReservation;
      for (const buffer of buffers ?? []) if (buffer.bytes.byteLength) buffer.bytes.transfer(0);
      if (bytes?.buffer.byteLength) bytes.buffer.transfer(0);
      return Promise.reject(bridgeError("input", error));
    }
    entry.users += 1; this.#touch(entry);
    return this.#admit("invoke", {entry, functionId, entryKey, bytes, buffers, onStarted, outputCapacity, inputReservation, outputReservation,
      requestValidationMs: clock() - validationStarted}, signal);
  }

  close() {
    if (this.#closed) return;
    this.#closed = true;
    for (const job of [...this.#prepareQueue, ...this.#taskQueue, ...this.#preparing, ...this.#active]) {
      this.#finish(job, null, new WasmTaskError("cancelled", "executor/owner closed"));
    }
    for (const entry of this.#cache.values()) entry.wrapper.free();
    this.#cache.clear();
    this.#cacheBytes = 0;
  }

  #handle(entry, cached) {
    const handle = Object.freeze({ descriptor: entry.descriptor, cached,
      preparation: Object.freeze({ validation_ms: entry.validationMs, compile_ms: entry.compileMs }) });
    // Do not retain the compiled Module through an evicted external handle.
    this.#handles.set(handle, { digest: entry.digest, token: entry.token });
    return handle;
  }

  #touch(entry) {
    this.#cache.delete(entry.digest);
    this.#cache.set(entry.digest, entry);
  }

  #admit(type, values, signal) {
    return new Promise((resolve, reject) => {
      const job = { ...values, type, id: ++this.#sequence, resolve, reject, signal,
        queuedAt: clock(), done: false, worker: null, timer: null, started: null, executionIssuedAt: null };
      job.abort = () => this.#finish(job, null, new WasmTaskError("cancelled", `${type} cancelled`));
      signal?.addEventListener("abort", job.abort, { once: true });
      (type === "prepare" ? this.#prepareQueue : this.#taskQueue).push(job);
      if (type === "prepare" || job.hostSession || job.numberSession || job.animatorSession) {
        // Admission, queue wait, compile and acceptance share one preparation
        // deadline. Expired queued work releases its sealed Rust wrapper too.
        this.#arm(job, job.queuedAt + this.#limits.prepareMs, "module preparation deadline exceeded");
      }
      // Cover cancellation between initial admission and listener registration.
      if (signal?.aborted) job.abort();
      else this.#pump();
    });
  }

  #pump() {
    if (this.#closed) return;
    while (this.#preparing.size < 1 && this.#prepareQueue.length) this.#start(this.#prepareQueue.shift());
    while (this.#active.size < this.#limits.active && this.#taskQueue.length) this.#start(this.#taskQueue.shift());
  }

  #start(job) {
    if (job.done) return;
    if ((job.type === "prepare" || job.hostSession || job.numberSession || job.animatorSession) && clock() >= job.deadline) {
      this.#finish(job, null, new WasmTaskError("timeout", "queued module preparation expired"));
      return;
    }
    (job.type === "prepare" ? this.#preparing : this.#active).add(job);
    job.dispatchedAt = clock();
    // Preparation/instantiation is separate from the guest's execution budget.
    if (job.type === "invoke") {
      this.#arm(job, (job.hostSession||job.numberSession||job.animatorSession) ? job.queuedAt + this.#limits.prepareMs : job.dispatchedAt + this.#limits.prepareMs, "worker instantiation deadline exceeded");
    }
    try {
      job.worker = new Worker(this.#workerUrl, { type: "module", name: `cell-scalar-${job.type}-${job.id}` });
      job.worker.onmessage = ({ data }) => this.#message(job, data);
      job.worker.onerror = event => {
        event.preventDefault?.();
        this.#finish(job, null, new WasmTaskError("worker", event.message || "worker failed"));
      };
      job.worker.onmessageerror = () => this.#finish(job, null, new WasmTaskError("protocol", "worker message could not be cloned"));
      if (job.type === "prepare") {
        job.worker.postMessage({ type: "prepare", id: job.id, bytes: job.bytes.buffer }, [job.bytes.buffer]);
      } else {
        job.worker.postMessage({ type: "invoke", id: job.id, module: job.entry.module,
          entry_key: job.entryKey, request: job.bytes.buffer,
          ...(job.typed ? {profile: "cell.typed.v1"} : {}),
          ...(job.hostSession ? {profile:HOST_TASK_PROFILE,host_context:job.hostContextBytes.buffer} : {}),
          ...(job.numberSession ? {profile:PUBLIC_NUMBER_TASK_PROFILE,host_context:job.hostContextBytes.buffer,number_op:job.numberOp}:{}),
          ...(job.animatorSession?{profile:ANIMATOR_TASK_PROFILE,host_context:job.hostContextBytes.buffer,animator_op:job.animatorOp}:{}),
          ...(job.buffers ? {profile: "cell.buffer.v1", inputs: job.buffers, output_capacity: job.outputCapacity} : {}) },
          [job.bytes.buffer, ...(job.hostContextBytes ? [job.hostContextBytes.buffer] : []), ...(job.buffers ?? []).map(b => b.bytes)]);
        job.hostContextBytes = null;
        job.buffers = null;
      }
      job.bytes = null;
    } catch (error) { this.#finish(job, null, bridgeError("worker", error)); }
  }

  #arm(job, deadline, message) {
    clearTimeout(job.timer);
    job.deadline = deadline;
    job.timer = setTimeout(() => this.#finish(job, null, new WasmTaskError("timeout", message)),
      Math.max(0, deadline - clock()));
  }

  #message(job, data) {
    const disposeIncoming = () => {
      if (job.entry?.descriptor.section.profile !== "cell.buffer.v1" || !Array.isArray(data?.buffers)) return;
      for (const b of data.buffers) if (b?.bytes instanceof ArrayBuffer && b.bytes.byteLength) b.bytes.transfer(0);
    };
    if (job.done) { this.#counts.lateMessages += 1; disposeIncoming(); return; }
    if (data?.id !== job.id) {
      disposeIncoming();
      this.#finish(job, null, new WasmTaskError("protocol", "worker response identity mismatch"));
      return;
    }
    if (clock() >= job.deadline) {
      disposeIncoming();
      this.#finish(job, null, new WasmTaskError("timeout", "late worker response rejected"));
      return;
    }
    try {
      if (data.type === "host_error") {
        if (!exactKeys(data, ["type", "id", "kind", "message", "finished"]) ||
            !["protocol", "budget", "trap", "validation", "worker"].includes(data.kind) ||
            typeof data.message !== "string" || !Number.isFinite(data.finished)) {
          throw new WasmTaskError("protocol", "invalid host worker failure");
        }
        throw new WasmTaskError(data.kind, data.message);
      }
      if (job.type === "prepare") {
        if (!exactKeys(data, ["type", "id", "module", "compile_ms"]) || data.type !== "compiled" ||
            !(data.module instanceof WebAssembly.Module) || !Number.isFinite(data.compile_ms) || data.compile_ms < 0) {
          throw new WasmTaskError("protocol", "invalid module compilation result");
        }
        const handle = this.#install(job, data);
        this.#finish(job, handle);
      } else if (data.type === "ready") {
        const receivedAt = clock();
        if (!exactKeys(data, ["type", "id"]) || job.executionIssuedAt !== null || job.started !== null) {
          throw clockProtocolError("duplicate or unordered worker readiness", job, data, receivedAt, "ready");
        }
        // Own the deadline before permitting any guest export. Worker startup
        // and instantiation used the separate preparation window; delivery of
        // go, guest execution and result acceptance now share this fixed one.
        job.executionIssuedAt = receivedAt;
        this.#arm(job, (job.hostSession||job.numberSession||job.animatorSession) ? Math.min(job.queuedAt+this.#limits.prepareMs+this.#limits.wallMs, receivedAt+this.#limits.wallMs) : receivedAt + this.#limits.wallMs, "guest wall-clock deadline exceeded");
        job.worker.postMessage({ type: "go", id: job.id });
      } else if (data.type === "started") {
        const receivedAt = clock();
        if (!exactKeys(data, ["type", "id", "started"]) || job.executionIssuedAt === null || job.started !== null ||
            !Number.isFinite(data.started) || data.started < 0) {
          throw clockProtocolError("duplicate or invalid execution start", job, data, receivedAt, "started");
        }
        job.started = data.started;
        // Local Worker telemetry only. A delayed started message never re-arms
        // the Window's deadline and its timestamp is not subtracted from ours.
        job.onStarted?.(Object.freeze({ id: job.id, started: job.started,
          clock_domain: "worker.performance.now", host_go_ms: job.executionIssuedAt,
          module_digest: job.entry.digest }));
      } else if(data.type==="number_request"){
        if(!job.numberSession||job.executionIssuedAt===null||job.started===null||job.hostAwaiting||!exactKeys(data,["type","id","request"]))throw new WasmTaskError("protocol","unordered/foreign Number request");
        const bytes=actualByteView(data.request);if(bytes.byteLength!==56)throw new WasmTaskError("protocol","Number request length differs");
        const request=freezeTree(JSON.parse(job.numberSession.accept_request(bytes)));job.hostAwaiting=true;
        Promise.resolve().then(()=>job.done?undefined:job.onNumberRequest(request)).then(answer=>{
          if(job.done)return;if(clock()>=job.deadline)throw new WasmTaskError("timeout","late Number reply rejected");
          if(!exactKeys(answer,["status","value"])||!Number.isInteger(answer.status)||answer.status<0||answer.status>6||!Number.isFinite(answer.value))throw new WasmTaskError("protocol","typed Number parent reply required");
          const reply=job.numberSession.reply(answer.status,answer.value);
          const kind=numberFailure(answer.status);if(kind)job.parentNumberFailure=new WasmTaskError(kind,"parent public Number Host refusal");
          job.hostAwaiting=false;job.worker.postMessage({type:"host_reply",id:job.id,reply:reply.buffer},[reply.buffer]);
        }).catch(error=>{if(!job.done)this.#finish(job,null,bridgeError("protocol",error));});
      } else if(data.type==="animator_request"){
        if(!job.animatorSession||job.executionIssuedAt===null||job.started===null||job.hostAwaiting||!exactKeys(data,["type","id","request"]))throw new WasmTaskError("protocol","unordered/foreign Animator request");
        const bytes=actualByteView(data.request);if(bytes.byteLength!==56)throw new WasmTaskError("protocol","Animator request length differs");
        const request=freezeTree(JSON.parse(job.animatorSession.accept_request(bytes)));job.hostAwaiting=true;
        Promise.resolve().then(()=>job.done?undefined:job.onAnimatorRequest(request)).then(answer=>{
          if(job.done)return;if(clock()>=job.deadline)throw new WasmTaskError("timeout","late Animator reply rejected");
          if(!exactKeys(answer,["status","value"])||!Number.isInteger(answer.status)||answer.status<0||answer.status>6||!Number.isFinite(answer.value))throw new WasmTaskError("protocol","typed Animator parent reply required");
          const reply=job.animatorSession.reply(answer.status,answer.value);
          const kind=animatorFailure(answer.status);if(kind)job.parentAnimatorFailure=new WasmTaskError(kind,"parent public Animator Host refusal");
          job.hostAwaiting=false;job.worker.postMessage({type:"host_reply",id:job.id,reply:reply.buffer},[reply.buffer]);
        }).catch(error=>{if(!job.done)this.#finish(job,null,bridgeError("protocol",error));});
      } else if (data.type === "host_request") {
        if (!job.hostSession || job.executionIssuedAt === null || job.started === null || job.hostAwaiting ||
            !exactKeys(data,["type","id","request"])) throw new WasmTaskError("protocol","unordered or foreign Host request");
        const bytes = actualByteView(data.request);
        if (bytes.byteLength !== HOST_TASK_LIMITS.requestBytes) throw new WasmTaskError("protocol","Host request byte length differs");
        const progress = freezeTree(JSON.parse(job.hostSession.accept_request(bytes)));
        job.hostAwaiting = true;
        // The callback schedules/validates parent-owned work; no guest runs while
        // its Promise is outstanding, and the original deadline never renews.
        Promise.resolve().then(() => job.done ? undefined : job.onProgress(progress)).then(accepted => {
          if (job.done) return;
          if (clock() >= job.deadline) throw new WasmTaskError("timeout","late Host reply rejected");
          if (typeof accepted !== "boolean") throw new WasmTaskError("protocol","Host progress reply must explicitly accept or deny");
          const reply = job.hostSession.reply(accepted);
          if (!(reply instanceof Uint8Array) || reply.byteLength !== HOST_TASK_LIMITS.guestReplyBytes) throw new WasmTaskError("protocol","invalid trusted Host reply");
          job.hostAwaiting = false;
          job.worker.postMessage({type:"host_reply",id:job.id,reply:reply.buffer},[reply.buffer]);
        }).catch(error => { if (!job.done) this.#finish(job,null,bridgeError("protocol",error)); });
      } else {
        this.#completeInvocation(job, data);
      }
    } catch (error) { disposeIncoming(); this.#finish(job, null, bridgeError("protocol", error)); }
  }

  #install(job, data) {
    let entry = this.#cache.get(job.digest);
    if (entry) {
      job.wrapper.free();
      job.wrapper = null;
      this.#touch(entry);
      return this.#handle(entry, true);
    }
    while (this.#cache.size >= this.#limits.cacheEntries ||
           this.#cacheBytes + job.bytesLength > this.#limits.cacheBytes) {
      const victim = [...this.#cache.values()].find(candidate => candidate.users === 0);
      if (!victim) throw new WasmTaskError("budget", "all module cache entries are pinned by tasks");
      this.#cache.delete(victim.digest);
      this.#cacheBytes -= victim.bytesLength;
      victim.wrapper.free();
    }
    entry = { digest: job.digest, wrapper: job.wrapper, descriptor: job.descriptor,
      module: data.module, bytesLength: job.bytesLength, users: 0,
      token: Symbol("prepared-module"), validationMs: job.validationMs, compileMs: data.compile_ms };
    job.wrapper = null;
    this.#cache.set(entry.digest, entry);
    this.#cacheBytes += entry.bytesLength;
    return this.#handle(entry, false);
  }

  #completeInvocation(job, data) {
    const receivedAt = clock();
    const bufferProfile = job.entry.descriptor.section.profile === "cell.buffer.v1";
    if (!exactKeys(data, ["type", "id", "status", "response", "started", "finished", "metrics", ...(bufferProfile ? ["buffers"] : [])]) ||
        data.type !== "result" || job.hostAwaiting || job.executionIssuedAt === null || job.started === null || data.started !== job.started ||
        !Number.isFinite(data.finished) || data.finished < data.started ||
        ![0, 1].includes(data.status)) {
      throw clockProtocolError("invalid or unordered invocation response", job, data, receivedAt, "result");
    }
    if (clock() >= job.deadline) {
      throw new WasmTaskError("timeout", "guest result missed the wall-clock deadline");
    }
    const typed = job.typed === true;
    const view = actualByteView(data.response);
    const charge = typed ? TYPED_TASK_LIMITS.callStagingBytes : view.byteLength;
    if (view.byteLength > (typed ? TYPED_TASK_LIMITS.messageBytes : this.#limits.messageBytes) ||
        (typed ? this.#typedStaging + charge > TYPED_TASK_LIMITS.stagingBytes : this.#staging + charge > this.#limits.stagingBytes)) {
      throw new WasmTaskError("budget", "aggregate response staging is full");
    }
    if (typed) this.#typedStaging += charge; else this.#staging += charge;
    let bytes;
    let retained = false;
    try {
      bytes = ownedBytes(view, typed ? TYPED_TASK_LIMITS.messageBytes : this.#limits.messageBytes, "response staging", "protocol");
      const validationStarted = clock();
      let buffers;
      if (bufferProfile) {
        if (!Array.isArray(data.buffers) || data.buffers.length > BUFFER_TASK_LIMITS.slots) throw new WasmTaskError("protocol", "invalid output transports");
        let capacity = 0;
        for (const b of data.buffers) {
          if (!exactKeys(b, ["slot", "bytes", "length"]) || !(b.bytes instanceof ArrayBuffer) ||
              !Number.isInteger(b.length) || b.length < 0 || b.length > b.bytes.byteLength || b.bytes.byteLength > BUFFER_TASK_LIMITS.blockBytes)
            throw new WasmTaskError("protocol", "invalid output transport range");
          capacity += b.bytes.byteLength;
          if (capacity > job.outputCapacity) throw new WasmTaskError("budget", "output transport exceeds the admitted call capacity");
        }
        buffers = data.buffers;
      }
      if (bufferProfile || typed || job.hostSession || job.numberSession || job.animatorSession) {
        // The synchronous guest returned and its Worker is terminated before
        // acceptance/Promise completion. No input table or guest memory survives.
        job.worker.onmessage = null; job.worker.onerror = null; job.worker.onmessageerror = null;
        job.worker.terminate(); job.worker = null;
      }
      const validated = bufferProfile ? job.entry.wrapper.validate_buffer_response(job.functionId, data.status, bytes, buffers) :
        (job.animatorSession?job.entry.wrapper.validate_animator_response(job.functionId,data.status,bytes):job.numberSession?job.entry.wrapper.validate_number_response(job.functionId,data.status,bytes):job.hostSession ? job.entry.wrapper.validate_host_response(job.functionId,data.status,bytes) : typed ? job.entry.wrapper.validate_typed_response(job.functionId, data.status, bytes) : job.entry.wrapper.validate_response(job.functionId, data.status, bytes));
      const wire = freezeTree(JSON.parse(validated));
      if (clock() >= job.deadline) throw new WasmTaskError("timeout", "validated response arrived too late");
      const outputCapacity = (buffers ?? []).reduce((n,b) => n+b.bytes.byteLength,0);
      let disposed = false;
      const releaseBuffers = () => {
        if (disposed) return true;
        for (const buffer of buffers) if (buffer.bytes.byteLength) buffer.bytes.transfer(0);
        if (buffers.some(buffer => buffer.bytes.byteLength !== 0)) throw new WasmTaskError("protocol", "buffer transport disposal failed");
        disposed = true; this.#outputTransportBytes -= outputCapacity; this.#pump(); return true;
      };
      const result = freezeTree({ status: data.status === 0 ? "ok" : "business_error", wire,
        module_digest: job.entry.digest, function_id: job.functionId,
        ...(bufferProfile ? {buffers, releaseBuffers} : {}),
        metrics: { ...data.metrics, request_validation_ms: job.requestValidationMs,
          response_validation_ms: clock() - validationStarted,
          queue_ms: job.dispatchedAt - job.queuedAt,
          worker_setup_ms: job.executionIssuedAt - job.dispatchedAt,
          host_execution_ms: clock() - job.executionIssuedAt,
          admission_ms: clock() - receivedAt,
        },
      });
      this.#outputTransportBytes += outputCapacity;
      this.#finish(job, result); retained = true;
    } finally {
      if (typed) this.#typedStaging -= charge; else this.#staging -= charge;
      if (bufferProfile && !retained && Array.isArray(data.buffers)) {
        for (const buffer of data.buffers) if (buffer?.bytes instanceof ArrayBuffer && buffer.bytes.byteLength)
          buffer.bytes.transfer(0);
      }
    }
  }

  #finish(job, result, failure = null) {
    if (job.done) return;
    if(job.parentAnimatorFailure&&failure?.kind!=="cancelled"){failure=job.parentAnimatorFailure;result=null;}
    if(job.parentNumberFailure&&failure?.kind!=="cancelled"){failure=job.parentNumberFailure;result=null;}
    job.done = true; // seal before terminate, abort removal, Promise callbacks or queue drain
    clearTimeout(job.timer);
    job.signal?.removeEventListener("abort", job.abort);
    if (job.worker) {
      job.worker.onmessage = null;
      job.worker.onerror = null;
      job.worker.onmessageerror = null;
      job.worker.terminate();
    }
    this.#preparing.delete(job);
    this.#active.delete(job);
    for (const queue of [this.#prepareQueue, this.#taskQueue]) {
      const index = queue.indexOf(job);
      if (index >= 0) queue.splice(index, 1);
    }
    if (job.entry) job.entry.users -= 1;
    job.wrapper?.free();
    job.wrapper = null;
    job.animatorSession?.free();job.animatorSession=null;job.onAnimatorRequest=null;
    job.numberSession?.free();job.numberSession=null;job.onNumberRequest=null;
    job.hostSession?.free(); job.hostSession = null; job.hostContextBytes = null; job.onProgress = null;
    if (job.buffers && job.bytes?.buffer?.byteLength) job.bytes.buffer.transfer(0);
    job.bytes = null;
    for (const buffer of job.buffers ?? []) if (buffer.bytes.byteLength) buffer.bytes.transfer(0);
    job.buffers = null;
    this.#inputTransportBytes -= job.inputReservation ?? 0; job.inputReservation = 0;
    this.#outputReservedBytes -= job.outputReservation ?? 0; job.outputReservation = 0;
    if (failure) {
      this.#counts.failed += 1;
      if (failure.kind === "cancelled") this.#counts.cancelled += 1;
      job.reject(failure);
    } else {
      if (job.type === "invoke") this.#counts.accepted += 1;
      job.resolve(result);
    }
    this.#pump();
  }
}

async function fetchBounded(url, maximum) {
  const response = await fetch(sameOriginUrl(url), { credentials: "same-origin", cache: "no-store", redirect: "error" });
  if (!response.ok) throw new WasmTaskError("unavailable", `HTTP ${response.status}: ${url}`);
  const declared = Number(response.headers.get("content-length"));
  if (Number.isFinite(declared) && declared > maximum) {
    response.body?.cancel();
    throw new WasmTaskError("budget", "probe asset exceeds its byte budget");
  }
  if (!response.body) throw new WasmTaskError("unavailable", "streaming response is unavailable");
  const reader = response.body.getReader();
  const chunks = [];
  let size = 0;
  try {
    while (true) {
      const { value, done } = await reader.read();
      if (done) break;
      size += value.length;
      if (size > maximum) {
        await reader.cancel();
        throw new WasmTaskError("budget", "probe asset exceeded its streaming byte budget");
      }
      chunks.push(value);
    }
  } finally { reader.releaseLock(); }
  const bytes = new Uint8Array(size);
  let offset = 0;
  for (const chunk of chunks) { bytes.set(chunk, offset); offset += chunk.length; }
  return bytes;
}

function equivalent(actual, expected, tolerance = 0) {
  if (typeof actual === "number" && typeof expected === "number") {
    return Number.isFinite(actual) && Number.isFinite(expected) &&
      Math.abs(actual - expected) <= tolerance * Math.max(1, Math.abs(actual), Math.abs(expected));
  }
  if (actual === expected) return true;
  if (!actual || !expected || typeof actual !== "object" || typeof expected !== "object" ||
      Array.isArray(actual) !== Array.isArray(expected)) return false;
  const a = Object.keys(actual).sort(), b = Object.keys(expected).sort();
  return a.length === b.length && a.every((key, index) => key === b[index] &&
    equivalent(actual[key], expected[key], tolerance));
}

function matchesExpectedResult(result, test) {
  if (test.expect_host_kind) return false;
  // Direct Rust vectors include the complete business-error envelope. Prefer it
  // so matching only a code cannot conceal a changed message or field identity.
  if (Object.hasOwn(test, "expected_error_wire")) {
    return result.status === "business_error" && equivalent(result.wire, test.expected_error_wire);
  }
  if (typeof test.expected_error === "string") {
    return result.status === "business_error" && result.wire.error?.code === test.expected_error;
  }
  if (test.expected_error && typeof test.expected_error === "object" && !Array.isArray(test.expected_error)) {
    return result.status === "business_error" &&
      Object.entries(test.expected_error).every(([key, value]) => result.wire.error?.[key] === value);
  }
  return equivalent(result.wire, test.expected, test.tolerance ?? 0);
}

async function browserIdentity() {
  let highEntropy = null;
  try {
    highEntropy = await navigator.userAgentData?.getHighEntropyValues(["fullVersionList", "platformVersion", "architecture"]);
  } catch { /* unavailable on Safari/Firefox or restricted origins */ }
  return { user_agent: navigator.userAgent, platform: navigator.platform,
    high_entropy: highEntropy ?? null, origin: location.origin,
    cross_origin_isolated: globalThis.crossOriginIsolated,
  };
}

/** Shared-vector probe. Expected values are supplied by a direct Rust execution
 * report; this runner never substitutes host arithmetic for guest execution.
 * A case can use request_text to preserve intentionally malformed JSON bytes.
 */
export async function runProbe({ executor, plan, loadModule, onCase = () => {} }) {
  if (plan?.schema_version !== 1 || !Array.isArray(plan.cases) ||
      (plan.fault_cases !== undefined && !Array.isArray(plan.fault_cases)) ||
      plan.cases.length + (plan.fault_cases?.length ?? 0) > 256 ||
      plan.cases.length + (plan.fault_cases?.length ?? 0) === 0) {
    throw new WasmTaskError("validation", "expected bounded probe-vectors.json schema 1");
  }
  const report = { schema_version: 1, profile: plan.profile ?? "cell.scalar.v1", configuration: plan.profile === "cell.typed.v1" ? "typed-task-1" : "scalar-probe-1",
    source: plan.source ?? null, browser: await browserIdentity(), limits: plan.profile === "cell.typed.v1" ? {...executor.limits,...TYPED_TASK_LIMITS} : executor.limits,
    started_at: new Date().toISOString(), cases: [], lifecycle: [],
  };
  const prepared = new Map();
  async function getPrepared(test) {
    const path = test.module ?? plan.module;
    const digest = test.module_digest ?? plan.module_digest;
    const key = `${path}\0${digest}`;
    const current = prepared.get(key);
    if (current && executor.isPrepared(current)) return current;
    if (typeof path !== "string" || !path.endsWith(".wasm")) throw new WasmTaskError("validation", "case needs a .wasm asset");
    const handle = await executor.prepare(await loadModule(path), digest);
    if (prepared.size >= SCALAR_PROBE_LIMITS.cacheEntries) prepared.delete(prepared.keys().next().value);
    prepared.set(key, handle);
    return handle;
  }
  for (const test of [...plan.cases, ...(plan.fault_cases ?? [])]) {
    const started = clock();
    const controller = new AbortController();
    let cancelTimer = null, cancelRequested = null;
    const record = { name: test.name, function_id: test.function_id,
      module: test.module ?? plan.module, module_digest: test.module_digest ?? plan.module_digest };
    try {
      if ((test.tolerance !== undefined && (!Number.isFinite(test.tolerance) || test.tolerance < 0)) ||
          (test.cancel_after_ms !== undefined && (!Number.isFinite(test.cancel_after_ms) || test.cancel_after_ms < 0))) {
        throw new WasmTaskError("validation", "case tolerance/cancellation timing is invalid");
      }
      if (!Object.hasOwn(test, "expected") && !Object.hasOwn(test, "expected_error_wire") &&
          !test.expected_error && !test.expect_host_kind) {
        throw new WasmTaskError("validation", "case is missing an explicit expected result");
      }
      const module = await getPrepared(test);
      const onStarted = test.cancel_after_ms === undefined ? undefined : () => {
        cancelTimer = setTimeout(() => { cancelRequested = clock(); controller.abort(); }, test.cancel_after_ms);
      };
      const result = await (plan.profile === "cell.typed.v1" ? executor.invokeTyped.bind(executor) : executor.invoke.bind(executor))(module, test.function_id, test.request_text ?? test.request,
        { signal: controller.signal, onStarted });
      record.result = result;
      record.preparation = module.preparation;
      record.pass = matchesExpectedResult(result, test);
    } catch (error) {
      const host = bridgeError("worker", error);
      record.error = host.toJSON();
      record.pass = test.expect_host_kind === host.kind;
      if (cancelRequested !== null) record.cancel_latency_ms = clock() - cancelRequested;
    } finally { clearTimeout(cancelTimer); }
    record.elapsed_ms = clock() - started;
    report.cases.push(record);
    onCase(record);
  }

  if (plan.performance) {
    const iterations = plan.performance.iterations ?? 50;
    const vector = plan.cases.find(test => test.name === plan.performance.case);
    if (!vector || !Object.hasOwn(vector, "expected") || !Number.isSafeInteger(iterations) ||
        iterations < 1 || iterations > 100) {
      throw new WasmTaskError("validation", "performance requires a successful named case and 1–100 iterations");
    }
    const module = await getPrepared(vector);
    const samples = [];
    let pass = true;
    for (let index = 0; index < iterations; index += 1) {
      const started = clock();
      try {
        const result = await (plan.profile === "cell.typed.v1" ? executor.invokeTyped.bind(executor) : executor.invoke.bind(executor))(module, vector.function_id, vector.request_text ?? vector.request);
        const sample = { index, elapsed_ms: clock() - started, metrics: result.metrics,
          pass: equivalent(result.wire, vector.expected, vector.tolerance ?? 0) };
        pass &&= sample.pass;
        samples.push(sample);
      } catch (error) {
        pass = false;
        samples.push({ index, elapsed_ms: clock() - started, pass: false, error: bridgeError("worker", error).toJSON() });
      }
    }
    const ordered = samples.map(sample => sample.elapsed_ms).sort((a, b) => a - b);
    report.performance = { name: `warm-${vector.name}`, pass, iterations, samples,
      median_ms: ordered[Math.floor(ordered.length / 2)], p95_ms: ordered[Math.ceil(ordered.length * 0.95) - 1],
      min_ms: ordered[0], max_ms: ordered.at(-1),
      elapsed_ms: samples.reduce((total, sample) => total + sample.elapsed_ms, 0),
    };
    onCase(report.performance);
  }

  if (plan.lifecycle) {
    const loop = plan.lifecycle;
    const handle = await getPrepared(loop);
    const wire = loop.request_text ?? loop.request;
    const runLifecycle = async (name, run) => {
      const started = clock();
      let record;
      try { record = { name, ...(await run()) }; }
      catch (error) { record = { name, pass: false, error: bridgeError("worker", error).toJSON() }; }
      record.elapsed_ms = clock() - started;
      report.lifecycle.push(record);
      onCase(record);
    };
    await runLifecycle("guest-wall-timeout", async () => {
      try { await (plan.profile === "cell.typed.v1" ? executor.invokeTyped.bind(executor) : executor.invoke.bind(executor))(handle, loop.function_id, wire); return { pass: false }; }
      catch (error) { return { pass: error.kind === "timeout", error: bridgeError("worker", error).toJSON() }; }
    });
    await runLifecycle("running-cancel", async () => {
      const controller = new AbortController();
      let cancelled = null;
      const task = (plan.profile === "cell.typed.v1" ? executor.invokeTyped.bind(executor) : executor.invoke.bind(executor))(handle, loop.function_id, wire, { signal: controller.signal,
        onStarted: () => { cancelled = clock(); controller.abort(); },
      });
      try { await task; return { pass: false }; }
      catch (error) { return { pass: cancelled !== null && error.kind === "cancelled",
        cancel_latency_ms: cancelled === null ? null : clock() - cancelled,
        error: bridgeError("worker", error).toJSON() }; }
    });
    await runLifecycle("bounded-queue-and-queued-cancel", async () => {
      const before = executor.statistics;
      const controls = [], promises = [];
      for (let index = 0; index < executor.limits.active + executor.limits.queued; index += 1) {
        const controller = new AbortController();
        controls.push(controller);
        promises.push((plan.profile === "cell.typed.v1" ? executor.invokeTyped.bind(executor) : executor.invoke.bind(executor))(handle, loop.function_id, wire, { signal: controller.signal })
          .then(value => ({ value }), error => ({ error: bridgeError("worker", error).toJSON() })));
      }
      const full = executor.statistics;
      let overflow;
      try { await (plan.profile === "cell.typed.v1" ? executor.invokeTyped.bind(executor) : executor.invoke.bind(executor))(handle, loop.function_id, wire); }
      catch (error) { overflow = bridgeError("worker", error).toJSON(); }
      const cancelStarted = clock();
      // Cancel queued jobs first so releasing active slots cannot start them.
      for (const controller of controls.slice(executor.limits.active)) controller.abort();
      const queuedCancelled = executor.statistics;
      for (const controller of controls.slice(0, executor.limits.active)) controller.abort();
      const outcomes = await Promise.all(promises);
      const after = executor.statistics;
      return { pass: full.active === executor.limits.active && full.queued === executor.limits.queued &&
        overflow?.kind === "queue_full" && queuedCancelled.queued === 0 &&
        outcomes.every(outcome => outcome.error?.kind === "cancelled") &&
        after.active === 0 && after.queued === 0 && after.accepted === before.accepted,
        before, full, overflow, queued_cancelled: queuedCancelled, after,
        cancel_latency_ms: clock() - cancelStarted,
      };
    });
  }
  report.statistics = executor.statistics;
  report.finished_at = new Date().toISOString();
  report.pass = [...report.cases, ...report.lifecycle, ...(report.performance ? [report.performance] : [])]
    .every(record => record.pass);
  return report;
}

/** Explicit probe UI mount; the reusable executor above has no DOM dependency. */
export function mountProbePage(root = document) {
  const run = root.querySelector("#run");
  const cancel = root.querySelector("#cancel");
  const status = root.querySelector("#status");
  const reportView = root.querySelector("#report");
  const rows = root.querySelector("#results");
  let executor = null;
  const publish = report => {
    globalThis.cellWasmProbeReport = report;
    reportView.textContent = JSON.stringify(report, null, 2);
    root.dispatchEvent(new CustomEvent("cell-wasm-probe-complete", { detail: report }));
  };
  cancel.onclick = () => { executor?.close(); status.textContent = "正在取消并回收 Worker…"; };
  run.onclick = async () => {
    run.disabled = true;
    cancel.disabled = false;
    rows.replaceChildren();
    reportView.textContent = "";
    status.textContent = "加载共享 Rust 验证器与探针向量…";
    const uploaded = new Map([...root.querySelector("#files").files].map(file => [file.name, file]));
    try {
      const base = new URL(root.querySelector("#asset-base").value, location.href);
      const load = async (path, limit) => {
        const file = uploaded.get(path) ?? uploaded.get(path.split("/").at(-1));
        if (file) {
          if (file.size > limit) throw new WasmTaskError("budget", "selected file exceeds probe budget");
          return new Uint8Array(await file.arrayBuffer());
        }
        return fetchBounded(new URL(path, base).href, limit);
      };
      const plan = JSON.parse(decoder.decode(await load("probe-vectors.json", 1024 * 1024)));
      executor = await WasmTaskExecutor.create({
        validatorUrl: new URL(root.querySelector("#validator-url").value, location.href).href,
      });
      const report = await runProbe({ executor, plan,
        loadModule: path => load(path, SCALAR_PROBE_LIMITS.moduleBytes),
        onCase: record => {
          const row = root.createElement("tr");
          for (const text of [record.pass ? "PASS" : "FAIL", record.name,
            `${record.elapsed_ms.toFixed(2)} ms`, record.error?.code ?? record.result?.status ?? "lifecycle"]) {
            const cell = root.createElement("td"); cell.textContent = text; row.append(cell);
          }
          row.dataset.pass = String(record.pass);
          rows.append(row);
          status.textContent = `${record.pass ? "通过" : "失败"}：${record.name}`;
        },
      });
      publish(report);
      status.textContent = report.pass ? "全部已执行向量通过" : "存在失败，请检查原始报告";
    } catch (error) {
      const report = { schema_version: 1, pass: false, error: bridgeError("worker", error).toJSON(),
        statistics: executor?.statistics ?? null, finished_at: new Date().toISOString() };
      publish(report);
      status.textContent = `探针失败：${report.error.message}`;
    } finally {
      executor?.close(); executor = null;
      run.disabled = false; cancel.disabled = true;
    }
  };
  if (new URL(location.href).searchParams.get("autorun") === "1") run.click();
}

/** Actual buffer guest probe. Inputs are raw bounded assets; expected hashes
 * come from direct Rust/Native vectors, never a host gzip/gunzip replacement. */
export async function runBufferProbe({executor,plan,loadModule,loadInput,onCase=()=>{}}) {
  if(plan?.schema_version!==1 || plan.profile!=="cell.buffer.v1" || !Array.isArray(plan.cases) ||
      !plan.cases.length || plan.cases.length+(plan.fault_cases?.length??0)>256)
    throw new WasmTaskError("validation","bounded buffer probe schema required");
  const report={schema_version:1,profile:"cell.buffer.v1",browser:await browserIdentity(),
    module_digest:plan.module_digest,limits:BUFFER_TASK_LIMITS,cases:[],faults:[],lifecycle:[],started_at:new Date().toISOString()};
  const handles=new Map();
  async function prepared(test) {
    const path=test.module??plan.module,digest=test.module_digest??plan.module_digest,key=`${path}\0${digest}`;
    if(!handles.has(key) || !executor.isPrepared(handles.get(key))) handles.set(key,await executor.prepare(await loadModule(path),digest));
    return handles.get(key);
  }
  async function inputs(test) {
    if(!Array.isArray(test.inputs??[]))throw new WasmTaskError("validation","input assets required");
    const values=[];let total=0;
    for(const input of test.inputs??[]) {
      const bytes=await loadInput(input.path);
      total+=bytes.byteLength;
      if(bytes.byteLength>BUFFER_TASK_LIMITS.blockBytes||total>BUFFER_TASK_LIMITS.inputBytes)
        throw new WasmTaskError("budget","probe input asset budget");
      values.push({slot:input.slot,bytes});
    }
    return values;
  }
  const hash=async bytes=>`sha256:${Array.from(new Uint8Array(await crypto.subtle.digest("SHA-256",bytes))).map(n=>n.toString(16).padStart(2,"0")).join("")}`;
  for(const test of [...plan.cases,...(plan.fault_cases??[])]) {
    const started=clock(),record={name:test.name,function_id:test.function_id,module_digest:test.module_digest??plan.module_digest};
    let result;
    try {
      const handle=await prepared(test),rawInputs=await inputs(test);
      result=await executor.invokeBuffer(handle,test.function_id,test.request_text??test.request??test.control,rawInputs,
        {outputCapacity:test.output_capacity});
      record.wire=result.wire;record.status=result.status;record.metrics=result.metrics;
      record.output_sha256={};
      for(const [key,value]of Object.entries(result.wire.outputs??{}))if(value.kind==="bytes"){
        const buffer=result.buffers.find(b=>b.slot===value.slot);
        record.output_sha256[key]=await hash(new Uint8Array(buffer.bytes,0,buffer.length));
      }
      record.pass=matchesExpectedResult(result,test)&&
        (!test.output_sha256||equivalent(record.output_sha256,test.output_sha256));
    }catch(error){record.error=bridgeError("worker",error).toJSON();record.pass=record.error.kind===test.expect_host_kind ||
        (test.expected_request_rejection===true && record.error.kind==="input") ||
        (test.expected_protocol_failure===true && ["protocol","budget"].includes(record.error.kind));}
    finally{result?.releaseBuffers();}
    record.elapsed_ms=clock()-started;(plan.cases.includes(test)?report.cases:report.faults).push(record);onCase(record);
  }
  if(plan.lifecycle) {
    const loop=plan.lifecycle,handle=await prepared(loop),rawInputs=await inputs(loop),control=loop.request??loop.control;
    const run=async(name,operation)=>{const started=clock();let record;
      try{record={name,...await operation()};}catch(error){record={name,pass:false,error:bridgeError("worker",error).toJSON()};}
      record.elapsed_ms=clock()-started;report.lifecycle.push(record);onCase(record);};
    await run("real-buffer-guest-wall-timeout",async()=>{
      try{const result=await executor.invokeBuffer(handle,loop.function_id,control,rawInputs);result.releaseBuffers();return{pass:false};}
      catch(error){return{pass:error.kind==="timeout",error:error.toJSON()};}});
    await run("real-buffer-running-cancel",async()=>{
      const controller=new AbortController();let requested=false;
      try{const result=await executor.invokeBuffer(handle,loop.function_id,control,rawInputs,{signal:controller.signal,onStarted:()=>{requested=true;controller.abort();}});
        result.releaseBuffers();return{pass:false};}catch(error){return{pass:requested&&error.kind==="cancelled",error:error.toJSON()};}});
    await run("buffer-queue-bound-queued-cancel",async()=>{
      const controllers=[],jobs=[];
      for(let i=0;i<executor.limits.active+executor.limits.queued;i++){
        const controller=new AbortController();controllers.push(controller);
        jobs.push(executor.invokeBuffer(handle,loop.function_id,control,rawInputs,{signal:controller.signal})
          .then(result=>{result.releaseBuffers();return{unexpected:true};},error=>error.toJSON()));
      }
      const full=executor.statistics;let overflow;
      try{const result=await executor.invokeBuffer(handle,loop.function_id,control,rawInputs);result.releaseBuffers();}
      catch(error){overflow=error.toJSON();}
      for(const c of controllers.slice(executor.limits.active))c.abort();
      for(const c of controllers.slice(0,executor.limits.active))c.abort();
      const outcomes=await Promise.all(jobs),after=executor.statistics;
      return{pass:full.active===executor.limits.active&&full.queued===executor.limits.queued&&overflow?.kind==="queue_full"&&
        outcomes.every(v=>v.kind==="cancelled")&&after.active===0&&after.queued===0&&after.outputTransportBytes===0,full,overflow,after};
    });
  }
  if (plan.transport_lifecycle) {
    const resource = plan.transport_lifecycle;
    const heldHandle = await prepared(resource.held), heldInputs = await inputs(resource.held);
    const held = [];
    const started = clock(); let record;
    try {
      let starts = 0;
      const invokeHeld = () => executor.invokeBuffer(heldHandle, resource.held.function_id,
        resource.held.request ?? resource.held.control, heldInputs, {onStarted: () => {starts += 1;}});
      for (let i = 0; i < 4; i++) held.push(await invokeHeld());
      const full = executor.statistics; let refused;
      try {const unexpected = await invokeHeld(); unexpected.releaseBuffers();}
      catch (error) {refused = error.toJSON();}
      const startsAtRefusal = starts;
      held.shift().releaseBuffers();
      held.push(await invokeHeld());
      for (const result of held) result.releaseBuffers(); held.length = 0;
      const after = executor.statistics;
      record = {name: "actual-held-output-saturation-refund", pass: full.outputTransportBytes === BUFFER_TRANSPORT_LIMITS.outputBytes &&
        refused?.kind === "budget" && startsAtRefusal === 4 && starts === 5 && after.outputTransportBytes === 0 &&
        after.outputReservedBytes === 0 && after.inputTransportBytes === 0, full, refused, starts, after};
    } catch (error) {record = {name: "actual-held-output-saturation-refund", pass: false, error: bridgeError("worker",error).toJSON()};}
    finally {for (const result of held) result.releaseBuffers();}
    record.elapsed_ms = clock()-started; report.lifecycle.push(record); onCase(record);

    const queued = resource.queued, queuedHandle = await prepared(queued);
    const payload = new Uint8Array(BUFFER_TASK_LIMITS.blockBytes);
    const controllers = [], tasks = []; let queueRecord;
    const queueStarted = clock();
    try {
      for (let i=0;i<4;i++) {
        const controller = new AbortController(); controllers.push(controller);
        tasks.push(executor.invokeBuffer(queuedHandle,queued.function_id,queued.request,
          [{slot:1,bytes:payload}],{signal:controller.signal,outputCapacity:0}).then(result=>{
            result.releaseBuffers();return {unexpected:true};},error=>error.toJSON()));
      }
      const full=executor.statistics;let refused;
      try {const unexpected=await executor.invokeBuffer(queuedHandle,queued.function_id,queued.request,[{slot:1,bytes:payload}],{outputCapacity:0});unexpected.releaseBuffers();}
      catch(error){refused=error.toJSON();}
      for (const controller of controllers.slice(executor.limits.active)) controller.abort();
      for (const controller of controllers.slice(0,executor.limits.active)) controller.abort();
      const outcomes = await Promise.all(tasks), after = executor.statistics;
      queueRecord = {name: "actual-queued-input-aggregate-refund", pass: full.inputTransportBytes===BUFFER_TRANSPORT_LIMITS.inputBytes &&
        refused?.kind==="budget" && outcomes.every(outcome=>outcome.kind==="cancelled") && after.inputTransportBytes===0 &&
        after.outputReservedBytes===0 && after.outputTransportBytes===0, full, refused, after};
    } catch(error){queueRecord={name:"actual-queued-input-aggregate-refund",pass:false,error:bridgeError("worker",error).toJSON()};}
    finally {for(const controller of controllers)controller.abort();payload.buffer.transfer(0);}
    queueRecord.elapsed_ms=clock()-queueStarted;report.lifecycle.push(queueRecord);onCase(queueRecord);
  }
  report.statistics=executor.statistics;report.finished_at=new Date().toISOString();
  report.pass=[...report.cases,...report.faults,...report.lifecycle].every(v=>v.pass)&&
    ["active","queued","preparing","prepareQueued","stagingBytes","outputTransportBytes","inputTransportBytes","outputReservedBytes"].every(k=>report.statistics[k]===0);
  return report;
}

/** Explicit real-guest acceptance harness. The probe's trusted parent only ACKs
 * diagnostic progress; it has no Runtime or business Host authority. */
export async function runHostVectors(executor, moduleBytes, moduleDigest, vectors) {
  const handle = await executor.prepare(moduleBytes, moduleDigest);
  const results = [];
  const fromHex = text => {
    if (typeof text !== "string" || text.length > 2*SCALAR_PROBE_LIMITS.messageBytes ||
        text.length % 2 || !/^[0-9a-f]+$/.test(text)) throw new WasmTaskError("input","invalid bounded vector hex");
    return Uint8Array.from(text.match(/../g), n => parseInt(n,16));
  };
  if (!Array.isArray(vectors) || vectors.length > 64) throw new WasmTaskError("input","finite Host vector table required");
  for (const vector of vectors) {
    const progress = [];
    const token = crypto.getRandomValues(new Uint8Array(HOST_TASK_LIMITS.tokenBytes));
    const result = await executor.invokeHost(handle,vector.function_id ?? "sum",fromHex(vector.request_hex),{
      hostContext:{token,onProgress: value => {progress.push(value); return true;}}
    });
    const expected = JSON.parse(decoder.decode(fromHex(vector.expected_response_hex)));
    if (!equivalent(result.wire,expected) || progress.length < 1 || progress.length > HOST_TASK_LIMITS.requests ||
        progress.some(value => value.total !== String(vector.iterations))) throw new WasmTaskError("protocol","actual Host guest differs from direct Rust vector");
    results.push({iterations:vector.iterations,module_digest:moduleDigest,progress,result});
  }
  return Object.freeze(results);
}
