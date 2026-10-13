// Browser host for cell.scalar.v1. Importing this module does not start a guest.
export const SCALAR_PROBE_LIMITS = Object.freeze({
  active: 2, queued: 16, preparing: 1, prepareQueued: 4,
  wallMs: 2000, prepareMs: 10000,
  moduleBytes: 8 * 1024 * 1024, messageBytes: 64 * 1024,
  stringBytes: 32 * 1024, memoryBytes: 32 * 1024 * 1024,
  cacheEntries: 8, cacheBytes: 32 * 1024 * 1024,
  stagingBytes: 1024 * 1024,
});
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

function ownedBytes(value, maximum, label, kind = "input") {
  let bytes;
  if (value instanceof Uint8Array && value.buffer instanceof ArrayBuffer) {
    bytes = value;
  } else if (value instanceof ArrayBuffer) {
    bytes = new Uint8Array(value);
  } else {
    throw new WasmTaskError(kind, `${label} must be an unshared byte buffer`);
  }
  if (!bytes.byteLength || bytes.byteLength > maximum) {
    throw new WasmTaskError("budget", `${label} exceeds its nonempty ${maximum}-byte budget`);
  }
  return new Uint8Array(bytes); // also copies Buffer and offset views correctly
}

function requestBytes(value) {
  if (typeof value === "string") {
    if (value.length > SCALAR_PROBE_LIMITS.messageBytes) {
      throw new WasmTaskError("budget", "request text exceeds 64 KiB before UTF-8 encoding");
    }
    value = encoder.encode(value);
  }
  else if (!(value instanceof Uint8Array) && !(value instanceof ArrayBuffer)) {
    try {
      const json = JSON.stringify(value);
      if (typeof json !== "string" || json.length > SCALAR_PROBE_LIMITS.messageBytes) {
        throw new WasmTaskError("budget", "request JSON exceeds 64 KiB before UTF-8 encoding");
      }
      value = encoder.encode(json);
    }
    catch (error) { throw bridgeError("input", error); }
  }
  return ownedBytes(value, SCALAR_PROBE_LIMITS.messageBytes, "request");
}

const exactKeys = (value, keys) => value && typeof value === "object" &&
  !Array.isArray(value) && Object.keys(value).length === keys.length &&
  keys.every(key => Object.hasOwn(value, key));

function freezeTree(value) {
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
      cacheEntries: this.#cache.size, cacheBytes: this.#cacheBytes, stagingBytes: this.#staging,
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

  invoke(handle, functionId, request, { signal, onStarted } = {}) {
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
    let bytes, entryKey;
    const validationStarted = clock();
    try {
      bytes = requestBytes(request);
      entryKey = entry.wrapper.validate_request(functionId, bytes);
    } catch (error) { return Promise.reject(bridgeError("input", error)); }
    entry.users += 1; // queued calls also pin their exact contract/module
    this.#touch(entry);
    return this.#admit("invoke", { entry, functionId, entryKey, bytes, onStarted,
      requestValidationMs: clock() - validationStarted }, signal);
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
      if (type === "prepare") {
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
    if (job.type === "prepare" && clock() >= job.deadline) {
      this.#finish(job, null, new WasmTaskError("timeout", "queued module preparation expired"));
      return;
    }
    (job.type === "prepare" ? this.#preparing : this.#active).add(job);
    job.dispatchedAt = clock();
    // Preparation/instantiation is separate from the guest's execution budget.
    if (job.type === "invoke") {
      this.#arm(job, job.dispatchedAt + this.#limits.prepareMs, "worker instantiation deadline exceeded");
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
          entry_key: job.entryKey, request: job.bytes.buffer }, [job.bytes.buffer]);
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
    if (job.done) { this.#counts.lateMessages += 1; return; }
    if (data?.id !== job.id) {
      this.#finish(job, null, new WasmTaskError("protocol", "worker response identity mismatch"));
      return;
    }
    if (clock() >= job.deadline) {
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
        this.#arm(job, receivedAt + this.#limits.wallMs, "guest wall-clock deadline exceeded");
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
      } else {
        this.#completeInvocation(job, data);
      }
    } catch (error) { this.#finish(job, null, bridgeError("protocol", error)); }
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
    if (!exactKeys(data, ["type", "id", "status", "response", "started", "finished", "metrics"]) ||
        data.type !== "result" || job.executionIssuedAt === null || job.started === null || data.started !== job.started ||
        !Number.isFinite(data.finished) || data.finished < data.started ||
        ![0, 1].includes(data.status)) {
      throw clockProtocolError("invalid or unordered invocation response", job, data, receivedAt, "result");
    }
    if (clock() >= job.deadline) {
      throw new WasmTaskError("timeout", "guest result missed the wall-clock deadline");
    }
    const bytes = ownedBytes(data.response, this.#limits.messageBytes, "response staging", "protocol");
    if (this.#staging + bytes.length > this.#limits.stagingBytes) {
      throw new WasmTaskError("budget", "aggregate response staging is full");
    }
    this.#staging += bytes.length;
    try {
      const validationStarted = clock();
      const validated = job.entry.wrapper.validate_response(job.functionId, data.status, bytes);
      const wire = freezeTree(JSON.parse(validated));
      if (clock() >= job.deadline) throw new WasmTaskError("timeout", "validated response arrived too late");
      const result = freezeTree({ status: data.status === 0 ? "ok" : "business_error", wire,
        module_digest: job.entry.digest, function_id: job.functionId,
        metrics: { ...data.metrics, request_validation_ms: job.requestValidationMs,
          response_validation_ms: clock() - validationStarted,
          queue_ms: job.dispatchedAt - job.queuedAt,
          worker_setup_ms: job.executionIssuedAt - job.dispatchedAt,
          host_execution_ms: clock() - job.executionIssuedAt,
          admission_ms: clock() - receivedAt,
        },
      });
      this.#finish(job, result);
    } finally { this.#staging -= bytes.length; }
  }

  #finish(job, result, failure = null) {
    if (job.done) return;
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
    job.bytes = null;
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
  const report = { schema_version: 1, profile: "cell.scalar.v1", configuration: "scalar-probe-1",
    source: plan.source ?? null, browser: await browserIdentity(), limits: executor.limits,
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
      const result = await executor.invoke(module, test.function_id, test.request_text ?? test.request,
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
        const result = await executor.invoke(module, vector.function_id, vector.request_text ?? vector.request);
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
      try { await executor.invoke(handle, loop.function_id, wire); return { pass: false }; }
      catch (error) { return { pass: error.kind === "timeout", error: bridgeError("worker", error).toJSON() }; }
    });
    await runLifecycle("running-cancel", async () => {
      const controller = new AbortController();
      let cancelled = null;
      const task = executor.invoke(handle, loop.function_id, wire, { signal: controller.signal,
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
        promises.push(executor.invoke(handle, loop.function_id, wire, { signal: controller.signal })
          .then(value => ({ value }), error => ({ error: bridgeError("worker", error).toJSON() })));
      }
      const full = executor.statistics;
      let overflow;
      try { await executor.invoke(handle, loop.function_id, wire); }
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
