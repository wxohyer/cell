// Deterministic host lifecycle regressions. Browser/Rust/guest acceptance is
// separately performed by index.html with the real compiled shared validator.
import test from "node:test";
import assert from "node:assert/strict";
import { WasmTaskError, WasmTaskExecutor, runProbe, BUFFER_TASK_LIMITS } from "./runner.js";

const bytes = new Uint8Array([0, 97, 115, 109, 1, 0, 0, 0]);
const module = new WebAssembly.Module(bytes);
const digest = letter => `sha256:${letter.repeat(64)}`;
const now = () => performance.timeOrigin + performance.now();
const tick = () => new Promise(resolve => setTimeout(resolve, 0));
const request = { wire_version: 1, inputs: {}, parameters: {} };
const success = { wire_version: 1, outputs: { value: { kind: "integer", value: "9223372036854775807" } } };

class Validator {
  static instances = [];
  constructor(_bytes, expected) { this.digest = expected; this.freed = false; Validator.instances.push(this); }
  descriptor_json() { return JSON.stringify({ module_digest: this.digest, section: {profile: "cell.scalar.v1"} }); }
  validate_request(functionId, bytes) {
    assert.equal(this.freed, false);
    if (functionId === "invalid") throw "request failed the shared validator";
    if (functionId === "constrained") throw JSON.stringify({ code: "cell.sdk.invalid_input",
      message: "number is below the declared minimum", field: "amount", kind: "business" });
    assert.deepEqual(JSON.parse(new TextDecoder().decode(bytes)), request);
    return 7;
  }
  validate_response(_id, _status, bytes) {
    assert.equal(this.freed, false);
    const parsed = JSON.parse(new TextDecoder().decode(bytes));
    if (parsed.bad_number) throw JSON.stringify({ code: "cell.sdk.invalid_output",
      message: "output violates its declared range", field: "result", kind: "cancelled" });
    if (parsed.forged) throw "invalid response contract";
    return JSON.stringify(parsed);
  }
  free() { assert.equal(this.freed, false, "validator must be freed exactly once"); this.freed = true; }
}

class WorkerMock {
  static workers = [];
  static autoPrepare = true;
  constructor() { this.terminated = false; WorkerMock.workers.push(this); }
  postMessage(message) {
    if (message.type === "go") { this.go = message; return; }
    this.message = message;
    if (message.type === "prepare" && WorkerMock.autoPrepare) queueMicrotask(() => this.compile());
  }
  emit(data) { this.onmessage?.({ data: { id: this.message.id, ...data } }); }
  compile() { this.emit({ type: "compiled", module, compile_ms: 1 }); }
  ready() { this.emit({ type: "ready" }); }
  start(started = now()) {
    if (!this.go) this.ready();
    this.started = started;
    this.emit({ type: "started", started });
  }
  result(wire = success, finished = now()) {
    this.emit({ type: "result", status: 0,
      response: new TextEncoder().encode(JSON.stringify(wire)).buffer,
      started: this.started, finished, metrics: {},
    });
  }
  terminate() { this.terminated = true; }
}

function fixture(limits = {}) {
  WorkerMock.workers = [];
  WorkerMock.autoPrepare = true;
  Validator.instances = [];
  globalThis.Worker = WorkerMock;
  return new WasmTaskExecutor({ validator: { WebValidatedModule: Validator }, limits });
}
const invocations = () => WorkerMock.workers.filter(worker => worker.message?.type === "invoke");

function browserContext(t) {
  const originalLocation = Object.getOwnPropertyDescriptor(globalThis, "location");
  const originalNavigator = Object.getOwnPropertyDescriptor(globalThis, "navigator");
  Object.defineProperty(globalThis, "location", { configurable: true, value: { origin: "https://probe.test" } });
  Object.defineProperty(globalThis, "navigator", { configurable: true, value: { userAgent: "unit-test", platform: "unit-test" } });
  t.after(() => {
    if (originalLocation) Object.defineProperty(globalThis, "location", originalLocation);
    else delete globalThis.location;
    if (originalNavigator) Object.defineProperty(globalThis, "navigator", originalNavigator);
    else delete globalThis.navigator;
  });
}

test("validated complete output keeps exact i64 and rejects duplicate/late delivery", async () => {
  const executor = fixture();
  const handle = await executor.prepare(bytes, digest("a"));
  const pending = executor.invoke(handle, "f", request);
  const worker = invocations()[0];
  worker.start();
  const staleHandler = worker.onmessage;
  worker.result();
  const actual = await pending;
  assert.equal(actual.wire.outputs.value.value, "9223372036854775807");
  assert.equal(executor.statistics.accepted, 1);
  assert.equal(worker.terminated, true);
  staleHandler({ data: { type: "result", id: worker.message.id } });
  assert.equal(executor.statistics.accepted, 1);
  assert.equal(executor.statistics.lateMessages, 1);
  assert.equal(executor.statistics.stagingBytes, 0);
  executor.close();
});

test("task concurrency, queue bound and queued cancellation release exact pins", async () => {
  const executor = fixture({ active: 1, queued: 2 });
  const handle = await executor.prepare(bytes, digest("a"));
  const controllers = Array.from({ length: 3 }, () => new AbortController());
  const pending = controllers.map(controller => executor.invoke(handle, "f", request, { signal: controller.signal }).catch(error => error));
  assert.equal(executor.statistics.active, 1);
  assert.equal(executor.statistics.queued, 2);
  await assert.rejects(executor.invoke(handle, "f", request), { kind: "queue_full" });
  controllers[1].abort();
  assert.equal(executor.statistics.queued, 1);
  assert.equal(invocations().length, 1, "cancelled queued task never creates an instance Worker");
  controllers[0].abort();
  assert.equal(invocations().length, 2);
  controllers[2].abort();
  assert.ok((await Promise.all(pending)).every(error => error.kind === "cancelled"));
  assert.equal(executor.statistics.active, 0);
  assert.equal(executor.statistics.queued, 0);
  executor.close();
});

test("running cancellation seals terminal state before late worker output", async () => {
  const executor = fixture();
  const handle = await executor.prepare(bytes, digest("a"));
  const controller = new AbortController();
  const pending = executor.invoke(handle, "f", request, {
    signal: controller.signal, onStarted: () => controller.abort(),
  }).catch(error => error);
  const worker = invocations()[0], stale = worker.onmessage;
  worker.start();
  assert.equal((await pending).kind, "cancelled");
  stale({ data: { id: worker.message.id, type: "host_error", kind: "trap", message: "late", finished: now() } });
  assert.equal(executor.statistics.accepted, 0);
  assert.equal(executor.statistics.failed, 1);
  assert.equal(worker.terminated, true);
  executor.close();
});

test("delayed started notification does not reset the original guest deadline", async () => {
  const executor = fixture({ wallMs: 15 });
  const handle = await executor.prepare(bytes, digest("a"));
  const pending = executor.invoke(handle, "f", request).catch(error => error);
  const worker = invocations()[0], started = now();
  worker.ready(); // Main fixes its deadline before sending the execution permit.
  await new Promise(resolve => setTimeout(resolve, 25));
  worker.start(started);
  assert.equal((await pending).kind, "timeout");
  assert.equal(executor.statistics.accepted, 0);
  executor.close();
});

test("Window and Worker clock offsets never participate in the acceptance deadline", async t => {
  const originalPerformance = globalThis.performance;
  let time = 3_600_000;
  globalThis.performance = { timeOrigin: 1_700_000_000_000, now: () => time };
  t.after(() => { globalThis.performance = originalPerformance; });
  const executor = fixture();
  t.after(() => executor.close());
  const handle = await executor.prepare(bytes, digest("a"));
  for (const workerStart of [0, 0.1, 9_000_000, 1_700_000_000_001]) {
    const pending = executor.invoke(handle, "f", request);
    const worker = invocations().at(-1);
    assert.equal(worker.go, undefined, "no execution permit before ready");
    time += 100;
    worker.ready();
    assert.equal(worker.go.type, "go");
    worker.start(workerStart);
    time += 20;
    worker.result(success, workerStart + 0.1);
    const result = await pending;
    assert.equal(result.status, "ok");
    assert.equal(result.metrics.worker_setup_ms, 100);
    assert.equal(result.metrics.host_execution_ms, 20);
    assert.ok(result.metrics.admission_ms >= 0);
  }
});

test("started before go and duplicate ready are protocol failures without another permit", async () => {
  for (const premature of [true, false]) {
    const executor = fixture();
    const handle = await executor.prepare(bytes, digest("a"));
    const pending = executor.invoke(handle, "f", request).catch(error => error);
    const worker = invocations()[0];
    if (premature) worker.emit({ type: "started", started: 0 });
    else { worker.ready(); worker.ready(); }
    const error = await pending;
    assert.equal(error.kind, "protocol");
    assert.ok(error.message.includes("host timing diagnostics="));
    if (premature) assert.equal(worker.go, undefined);
    assert.equal(worker.terminated, true);
    executor.close();
  }
});

test("guest result is checked against deadline even when the timer has not run", async () => {
  const executor = fixture({ wallMs: 5 });
  const handle = await executor.prepare(bytes, digest("a"));
  const pending = executor.invoke(handle, "f", request).catch(error => error);
  const worker = invocations()[0];
  worker.start();
  const until = now() + 8;
  while (now() < until) { /* deliberately keep timer callback from running */ }
  worker.result();
  assert.equal((await pending).kind, "timeout");
  assert.equal(executor.statistics.accepted, 0);
  executor.close();
});

test("duplicate starts and forged host kind cannot become accepted results", async () => {
  for (const duplicateStart of [true, false]) {
    const executor = fixture();
    const handle = await executor.prepare(bytes, digest("a"));
    const pending = executor.invoke(handle, "f", request).catch(error => error);
    const worker = invocations()[0];
    worker.start();
    if (duplicateStart) worker.start();
    else worker.emit({ type: "host_error", kind: "success", message: "forged", finished: now() });
    assert.equal((await pending).kind, "protocol");
    assert.equal(executor.statistics.accepted, 0);
    executor.close();
  }
});

test("strict input failure never starts a guest and strict output failure publishes nothing", async () => {
  const executor = fixture();
  const handle = await executor.prepare(bytes, digest("a"));
  await assert.rejects(executor.invoke(handle, "invalid", request), { kind: "input" });
  assert.equal(invocations().length, 0);
  const pending = executor.invoke(handle, "f", request).catch(error => error);
  const worker = invocations()[0];
  worker.start();
  worker.result({ forged: true });
  assert.equal((await pending).kind, "protocol");
  assert.equal(executor.statistics.accepted, 0);
  assert.equal(executor.statistics.stagingBytes, 0);
  executor.close();
});

test("trusted Rust diagnostics preserve bounded field identity but never choose the host kind", async () => {
  const executor = fixture();
  const handle = await executor.prepare(bytes, digest("a"));
  const input = await executor.invoke(handle, "constrained", request).catch(error => error);
  assert.deepEqual(input.toJSON(), { kind: "input", code: "cell.sdk.invalid_input",
    message: "number is below the declared minimum", field: "amount" });
  assert.equal(invocations().length, 0);
  const pending = executor.invoke(handle, "f", request).catch(error => error);
  const worker = invocations()[0];
  worker.start();
  worker.result({ bad_number: true });
  const output = await pending;
  assert.deepEqual(output.toJSON(), { kind: "protocol", code: "cell.sdk.invalid_output",
    message: "output violates its declared range", field: "result" });
  const bounded = new WasmTaskError("input", "中文".repeat(4096), "a".repeat(194), "b".repeat(65));
  assert.equal(bounded.code, "cell.wasm.input");
  assert.equal(Object.hasOwn(bounded, "field"), false, "oversized identity is omitted, never truncated into a Pin");
  assert.ok(new TextEncoder().encode(bounded.code + bounded.message).length <= 4096);
  executor.close();
});

test("cache eviction preserves pinned contracts and invalidates evicted handles", async () => {
  const executor = fixture();
  const handles = [];
  handles.push(await executor.prepare(bytes, digest("0")));
  const controller = new AbortController();
  const pending = executor.invoke(handles[0], "f", request, { signal: controller.signal }).catch(error => error);
  for (const value of "12345678") handles.push(await executor.prepare(bytes, digest(value)));
  assert.equal(executor.statistics.cacheEntries, 8);
  assert.equal(Validator.instances[0].freed, false, "active call keeps the exact validator alive");
  assert.equal(Validator.instances[1].freed, true);
  assert.equal(executor.isPrepared(handles[0]), true);
  assert.equal(executor.isPrepared(handles[1]), false);
  await assert.rejects(executor.invoke(handles[1], "f", request), { kind: "unavailable" });
  controller.abort();
  await pending;
  executor.close();
  assert.ok(Validator.instances.every(instance => instance.freed));
});

test("raw module cache byte budget evicts before the entry-count limit", async () => {
  const executor = fixture();
  const large = new Uint8Array(8 * 1024 * 1024);
  let first;
  for (const value of "01234") {
    const handle = await executor.prepare(large, digest(value));
    if (!first) first = handle;
  }
  assert.equal(executor.statistics.cacheBytes, 32 * 1024 * 1024);
  assert.equal(executor.statistics.cacheEntries, 4);
  assert.equal(executor.isPrepared(first), false);
  assert.equal(Validator.instances[0].freed, true);
  executor.close();
});

test("owner close cancels active and queued tasks before releasing their module", async () => {
  const executor = fixture({ active: 1, queued: 1 });
  const handle = await executor.prepare(bytes, digest("a"));
  const tasks = [0, 1].map(() => executor.invoke(handle, "f", request).catch(error => error));
  executor.close();
  assert.ok((await Promise.all(tasks)).every(error => error.kind === "cancelled"));
  assert.equal(executor.statistics.active, 0);
  assert.equal(executor.statistics.queued, 0);
  assert.equal(executor.statistics.cacheBytes, 0);
  assert.equal(Validator.instances[0].freed, true);
  assert.ok(invocations().every(worker => worker.terminated));
  await assert.rejects(executor.invoke(handle, "f", request), { kind: "unavailable" });
});

test("preparation is serial and bounded, close terminates all work exactly once", async () => {
  const executor = fixture();
  WorkerMock.autoPrepare = false;
  const pending = [];
  for (const value of "01234") pending.push(executor.prepare(bytes, digest(value)).catch(error => error));
  assert.equal(executor.statistics.preparing, 1);
  assert.equal(executor.statistics.prepareQueued, 4);
  assert.equal(WorkerMock.workers.length, 1);
  await assert.rejects(executor.prepare(bytes, digest("5")), { kind: "queue_full" });
  executor.close();
  assert.ok((await Promise.all(pending)).every(error => error.kind === "cancelled"));
  assert.ok(Validator.instances.every(instance => instance.freed));
  assert.ok(WorkerMock.workers.every(worker => worker.terminated));
  assert.equal(executor.statistics.prepareQueued, 0);
  assert.equal(executor.statistics.preparing, 0);
  await tick();
});

test("preparation queue wait consumes its original deadline without dispatch recharge", async t => {
  const originalPerformance = globalThis.performance;
  let time = 0;
  globalThis.performance = { timeOrigin: 0, now: () => time };
  t.after(() => { globalThis.performance = originalPerformance; });
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const executor = fixture({ prepareMs: 40 });
  t.after(() => executor.close());
  WorkerMock.autoPrepare = false;
  const first = executor.prepare(bytes, digest("a"));
  const second = executor.prepare(bytes, digest("b")).catch(error => error);
  time = 25;
  t.mock.timers.tick(25);
  WorkerMock.workers[0].compile();
  await first;
  assert.equal(WorkerMock.workers.length, 2);
  assert.equal(executor.statistics.preparing, 1);
  time = 41;
  t.mock.timers.tick(16);
  assert.equal(executor.statistics.preparing, 0, "second preparation expires at admission+40, not dispatch+40");
  assert.equal((await second).kind, "timeout");
  assert.equal(WorkerMock.workers[1].terminated, true);
  assert.equal(Validator.instances[1].freed, true);
});

test("expired queued preparation never starts another compiler Worker", async t => {
  const originalPerformance = globalThis.performance;
  let time = 0;
  globalThis.performance = { timeOrigin: 0, now: () => time };
  t.after(() => { globalThis.performance = originalPerformance; });
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const executor = fixture({ prepareMs: 40 });
  t.after(() => executor.close());
  WorkerMock.autoPrepare = false;
  const tasks = ["a", "b"].map(value => executor.prepare(bytes, digest(value)).catch(error => error));
  time = 41;
  t.mock.timers.tick(41);
  assert.ok((await Promise.all(tasks)).every(error => error.kind === "timeout"));
  assert.equal(WorkerMock.workers.length, 1);
  assert.equal(executor.statistics.prepareQueued, 0);
  assert.ok(Validator.instances.every(instance => instance.freed));
});

test("direct Rust business vectors compare the complete error envelope before code-only compatibility", async t => {
  browserContext(t);
  const expected = { wire_version: 1, error: { code: "org.fixture.fail", message: "实际业务失败", field: "message" } };
  const cases = [
    { name: "direct-rust-shape", expected_error: expected.error.code, expected_error_wire: expected },
    { name: "wrong-message", expected_error: expected.error.code, expected_error_wire: expected },
    { name: "wrong-field", expected_error: expected.error.code, expected_error_wire: expected },
    { name: "string-code", expected_error: expected.error.code },
    { name: "legacy-object-code", expected_error: { code: expected.error.code } },
  ].map(test => ({ ...test, function_id: test.name, request }));
  const fake = {
    limits: {}, statistics: {}, isPrepared: () => true,
    prepare: async () => ({ preparation: {} }),
    invoke: async (_module, functionId) => ({ status: "business_error", wire:
      functionId === "wrong-message" ? { ...expected, error: { ...expected.error, message: "different" } } :
      functionId === "wrong-field" ? { ...expected, error: { ...expected.error, field: "another" } } : expected,
    }),
  };
  const report = await runProbe({ executor: fake,
    plan: { schema_version: 1, module: "fixture.wasm", module_digest: digest("a"), cases },
    loadModule: async () => bytes,
  });
  assert.deepEqual(report.cases.map(record => record.pass), [true, false, false, true, true]);
  assert.equal(report.pass, false, "same business code cannot hide a full-envelope mismatch");
});

test("replaced fault-module bytes cannot count as a successful profile rejection", async t => {
  browserContext(t);
  WorkerMock.workers = [];
  globalThis.Worker = WorkerMock;
  const executor = new WasmTaskExecutor({ workerUrl: "https://probe.test/worker.js", validator: { WebValidatedModule: class {
    constructor() {
      // Shape returned by Rust's raw-byte SHA-256 gate before profile parsing.
      throw JSON.stringify({ code: "cell.wasm.identity_mismatch", message: "raw module SHA-256 differs from the approved digest", kind: "validation" });
    }
  } } });
  t.after(() => executor.close());
  const report = await runProbe({ executor,
    plan: { schema_version: 1, module: "replaced.wasm", module_digest: digest("a"), cases: [
      { name: "must-not-pass-static-vector", function_id: "f", request, expect_host_kind: "validation" },
      { name: "explicit-digest-mismatch", function_id: "f", request, expect_host_kind: "identity_mismatch" },
    ] },
    loadModule: async () => bytes,
  });
  assert.deepEqual(report.cases.map(record => record.pass), [false, true]);
  assert.ok(report.cases.every(record => record.error.kind === "identity_mismatch"));
  assert.equal(report.pass, false);
  assert.equal(WorkerMock.workers.length, 0);
  await assert.rejects(executor.prepare(bytes, "not-an-approved-digest"), { kind: "identity_mismatch" });
});

class BufferValidator extends Validator {
  buffer_limits_json(){return JSON.stringify(BUFFER_TASK_LIMITS);}
  descriptor_json(){return JSON.stringify({module_digest:this.digest,section:{profile:'cell.buffer.v1',library:{functions:['gzip','bad','large','loop'].map(id=>({id,outputs:id==='large'||id==='loop'?[]:[{value_type:'bytes',constraints:{kind:'bytes',max_bytes:8388608}}]}))}}});}
  validate_buffer_request(id,control,inputs){if(id!=='large'&&id!=='loop')assert.equal(inputs[0].bytes.byteLength,3);return 0;}
  validate_buffer_response(id,_status,control,outputs){
    assert.equal(invocations().at(-1).terminated,true,'terminate guest before validating response');
    if(id==='bad')throw 'invalid tuple';
    assert.equal(outputs[0].length,3);return new TextDecoder().decode(control);
  }
}
function bufferFixture(limits={}) {
  fixture();return new WasmTaskExecutor({validator:{WebValidatedModule:BufferValidator},limits});
}
function bufferResult(worker,capacity=8,overrides={}){
  const bytes=new Uint8Array(capacity).buffer;
  worker.emit({type:'result',status:0,response:new TextEncoder().encode('{"wire_version":1,"outputs":{"output":{"kind":"bytes","slot":1,"length":3}}}').buffer,
    buffers:[{slot:1,bytes,length:3}],started:worker.started,finished:now(),metrics:{},...overrides});
  return bytes;
}
test('accepted buffer transport retains allocated capacity until explicit idempotent disposal',async()=>{
  const executor=bufferFixture(),handle=await executor.prepare(bytes,digest('a'));
  const pending=executor.invokeBuffer(handle,'gzip',request,[{slot:1,bytes:new Uint8Array([1,2,3])}]);
  const worker=invocations().at(-1);worker.start();const allocation=bufferResult(worker);
  const result=await pending;
  assert.equal(executor.statistics.outputTransportBytes,8);
  assert.equal(allocation.byteLength,8);assert.equal(result.buffers[0].length,3);
  assert.equal(result.releaseBuffers(),true);assert.equal(allocation.byteLength,0);
  assert.equal(result.releaseBuffers(),true);assert.equal(executor.statistics.outputTransportBytes,0);
  executor.close();
});
test('rejected buffer tuples and late cancelled transports are detached without acceptance',async()=>{
  const executor=bufferFixture(),handle=await executor.prepare(bytes,digest('a'));
  const pending=executor.invokeBuffer(handle,'bad',request,[{slot:1,bytes:new Uint8Array([1,2,3])}]);
  const worker=invocations().at(-1);worker.start();const allocation=bufferResult(worker);
  await assert.rejects(pending,{kind:'protocol'});assert.equal(allocation.byteLength,0);
  const controller=new AbortController();
  const cancelled=executor.invokeBuffer(handle,'gzip',request,[{slot:1,bytes:new Uint8Array([1,2,3])}],{signal:controller.signal});
  const next=invocations().at(-1);next.start();const lateHandler=next.onmessage;controller.abort();
  await assert.rejects(cancelled,{kind:'cancelled'});
  const late=new ArrayBuffer(8);lateHandler({data:{id:next.message.id,type:'result',buffers:[{slot:1,bytes:late,length:3}]}});
  assert.equal(late.byteLength,0);assert.equal(executor.statistics.accepted,0);
  assert.equal(executor.statistics.outputTransportBytes,0);executor.close();
});
test('invalid buffer request and unsupported disposal fail before Worker admission',async()=>{
  const executor=bufferFixture(),handle=await executor.prepare(bytes,digest('a'));
  await assert.rejects(executor.invokeBuffer(handle,'gzip',request,[{slot:0,bytes:new Uint8Array(3)}]),{kind:'input'});
  await assert.rejects(executor.invokeBuffer(handle,'gzip',request,[{slot:1,bytes:new Uint8Array(8388609)}]),{kind:'budget'});
  assert.equal(invocations().length,0);executor.close();
});

test('per-call outputCapacity is normalized before admission and survives queued option mutation',async()=>{
  const executor=bufferFixture({active:1,queued:2}),handle=await executor.prepare(bytes,digest('a'));
  for(const outputCapacity of [-1,NaN,Infinity,16777217,1.5,'8',null])
    await assert.rejects(executor.invokeBuffer(handle,'gzip',request,[{slot:1,bytes:new Uint8Array(3)}],{outputCapacity}),{kind:'input'});
  assert.equal(invocations().length,0);
  const firstControl=new AbortController(),secondControl=new AbortController();
  const first=executor.invokeBuffer(handle,'gzip',request,[{slot:1,bytes:new Uint8Array(3)}],{signal:firstControl.signal,outputCapacity:0}).catch(e=>e);
  const options={signal:secondControl.signal,outputCapacity:8};
  const second=executor.invokeBuffer(handle,'gzip',request,[{slot:1,bytes:new Uint8Array(3)}],options);
  options.outputCapacity=16777216;
  assert.equal(invocations()[0].message.output_capacity,0);
  firstControl.abort();await first;
  const worker=invocations()[1];assert.equal(worker.message.output_capacity,8);
  worker.start();const allocation=bufferResult(worker,8);
  const result=await second;assert.equal(executor.statistics.outputTransportBytes,8);
  result.releaseBuffers();assert.equal(allocation.byteLength,0);executor.close();
});
test('output transports exceeding the admitted call capacity are rejected and detached',async()=>{
  const executor=bufferFixture(),handle=await executor.prepare(bytes,digest('a'));
  const pending=executor.invokeBuffer(handle,'gzip',request,[{slot:1,bytes:new Uint8Array(3)}],{outputCapacity:3});
  const worker=invocations()[0];worker.start();const allocation=bufferResult(worker,8);
  await assert.rejects(pending,{kind:'budget'});assert.equal(allocation.byteLength,0);
  assert.equal(executor.statistics.outputTransportBytes,0);assert.equal(executor.statistics.active,0);executor.close();
});

test('held accepted allocations saturate 32MiB and explicit release permits the next admission',async()=>{
  const executor=bufferFixture(),handle=await executor.prepare(bytes,digest('a')),held=[];
  for(let i=0;i<4;i++){
    const pending=executor.invokeBuffer(handle,'gzip',request,[{slot:1,bytes:new Uint8Array(3)}]);
    const worker=invocations().at(-1);worker.start();bufferResult(worker,8388608);held.push(await pending);
  }
  assert.equal(executor.statistics.outputTransportBytes,33554432);assert.equal(executor.statistics.outputReservedBytes,0);
  const count=invocations().length;
  await assert.rejects(executor.invokeBuffer(handle,'gzip',request,[{slot:1,bytes:new Uint8Array(3)}]),{kind:'budget'});
  assert.equal(invocations().length,count);
  held.shift().releaseBuffers();
  const pending=executor.invokeBuffer(handle,'gzip',request,[{slot:1,bytes:new Uint8Array(3)}]);
  const worker=invocations().at(-1);worker.start();bufferResult(worker,8388608);held.push(await pending);
  for(const result of held)result.releaseBuffers();
  assert.equal(executor.statistics.outputTransportBytes,0);assert.equal(executor.statistics.outputReservedBytes,0);
  assert.equal(executor.statistics.inputTransportBytes,0);executor.close();
});
test('queued input copies share a 32MiB admission budget and cancellation refunds each copy',async()=>{
  const executor=bufferFixture({active:1,queued:5}),handle=await executor.prepare(bytes,digest('a'));
  const input=new Uint8Array(8388608),controllers=[],pending=[];
  for(let i=0;i<4;i++){
    const controller=new AbortController();controllers.push(controller);
    pending.push(executor.invokeBuffer(handle,'large',request,[{slot:1,bytes:input}],{signal:controller.signal}).catch(e=>e));
  }
  assert.equal(executor.statistics.inputTransportBytes,33554432);assert.equal(executor.statistics.outputReservedBytes,0);
  await assert.rejects(executor.invokeBuffer(handle,'large',request,[{slot:1,bytes:input}]),{kind:'budget'});
  assert.equal(invocations().length,1,'aggregate budget refuses before another Worker');
  for(const controller of controllers.slice(1))controller.abort();controllers[0].abort();
  assert.ok((await Promise.all(pending)).every(e=>e.kind==='cancelled'));
  assert.equal(executor.statistics.inputTransportBytes,0);assert.equal(executor.statistics.outputReservedBytes,0);executor.close();
});
test('output reservations refund on cancellation and unused credit refunds after success',async()=>{
  const executor=bufferFixture(),handle=await executor.prepare(bytes,digest('a')),controller=new AbortController();
  const pending=executor.invokeBuffer(handle,'gzip',request,[{slot:1,bytes:new Uint8Array(3)}],{signal:controller.signal});
  assert.equal(executor.statistics.outputReservedBytes,8388608);controller.abort();
  await assert.rejects(pending,{kind:'cancelled'});assert.equal(executor.statistics.outputReservedBytes,0);
  const next=executor.invokeBuffer(handle,'gzip',request,[{slot:1,bytes:new Uint8Array(3)}],{outputCapacity:16777216});
  assert.equal(executor.statistics.outputReservedBytes,8388608,'requested credit clamps to frozen contract sum');
  const worker=invocations().at(-1);worker.start();bufferResult(worker,8);const result=await next;
  assert.equal(executor.statistics.outputReservedBytes,0);assert.equal(executor.statistics.outputTransportBytes,8);
  result.releaseBuffers();assert.equal(executor.statistics.outputTransportBytes,0);executor.close();
});

test('shadowed Uint8Array and ArrayBuffer length getters cannot underreport input or control allocation',async()=>{
  const executor=bufferFixture(),handle=await executor.prepare(bytes,digest('a'));
  class ReportedSmall extends Uint8Array {get byteLength(){return 3;}get length(){return 3;}get buffer(){return new ArrayBuffer(3);}}
  class ReportedBuffer extends ArrayBuffer {get byteLength(){return 3;}}
  await assert.rejects(executor.invokeBuffer(handle,'large',request,[{slot:1,bytes:new ReportedSmall(8388609)}]),{kind:'budget'});
  await assert.rejects(executor.invokeBuffer(handle,'large',request,[{slot:1,bytes:new ReportedBuffer(8388609)}]),{kind:'budget'});
  await assert.rejects(executor.invokeBuffer(handle,'gzip',new ReportedSmall(65537),[{slot:1,bytes:new Uint8Array(3)}]),{kind:'budget'});
  assert.equal(executor.statistics.inputTransportBytes,0);assert.equal(invocations().length,0);
  const controller=new AbortController(),data=new ReportedSmall(10);
  const pending=executor.invokeBuffer(handle,'large',request,[{slot:1,bytes:data}],{signal:controller.signal});
  assert.equal(executor.statistics.inputTransportBytes,10);
  assert.equal(invocations()[0].message.inputs[0].bytes.byteLength,10);
  controller.abort();await assert.rejects(pending,{kind:'cancelled'});
  assert.equal(executor.statistics.inputTransportBytes,0);executor.close();
});

class TypedValidator extends Validator {
 descriptor_json(){return JSON.stringify({module_digest:this.digest,section:{profile:"cell.typed.v1"}});}
 validate_typed_request(functionId,bytes){return super.validate_request(functionId,bytes);}
 validate_typed_response(id,status,bytes){assert.equal(invocations().at(-1).terminated,true,"actual Worker is terminated before typed acceptance");return super.validate_response(id,status,bytes);}
}
test("typed explicit profile uses shared lifecycle and terminates before strict acceptance",async()=>{
 fixture();const executor=new WasmTaskExecutor({validator:{WebValidatedModule:TypedValidator}});const handle=await executor.prepare(bytes,digest("a"));
 await assert.rejects(executor.invoke(handle,"f",request),error=>error.kind==="input");
 const pending=executor.invokeTyped(handle,"f",request);const worker=invocations()[0];assert.equal(worker.message.profile,"cell.typed.v1");worker.start();worker.result();const result=await pending;
 assert.equal(result.wire.outputs.value.value,"9223372036854775807");assert.equal(executor.statistics.typedStagingBytes,0);assert.equal(executor.statistics.active,0);executor.close();
});
test("typed cancellation retires queued and active jobs without accepting a late output",async()=>{
 fixture();const executor=new WasmTaskExecutor({validator:{WebValidatedModule:TypedValidator},limits:{active:1}});const handle=await executor.prepare(bytes,digest("a"));const controller=new AbortController();const first=executor.invokeTyped(handle,"f",request,{signal:controller.signal}).catch(error=>error);const queued=executor.invokeTyped(handle,"f",request).catch(error=>error);const worker=invocations()[0];worker.start();const stale=worker.onmessage;controller.abort();assert.equal((await first).kind,"cancelled");executor.close();assert.equal((await queued).kind,"cancelled");stale({data:{type:"result",id:worker.message.id}});assert.equal(executor.statistics.accepted,0);assert.equal(executor.statistics.typedStagingBytes,0);
});

class HostValidator extends Validator {
  descriptor_json(){return JSON.stringify({module_digest:this.digest,section:{profile:"cell.host.task.v1"}});}
  validate_host_request(id,bytes){return this.validate_request(id,bytes);}
  validate_host_response(id,status,bytes){return this.validate_response(id,status,bytes);}
  host_session(id,token){assert.equal(id,"f");return new HostSessionMock(token);}
}
class HostSessionMock {
  constructor(token){this.token=new Uint8Array(token);this.sequence=0;this.pending=null;this.freed=false;}
  accept_request(bytes){
    assert.equal(this.freed,false);assert.equal(bytes.byteLength,56);
    assert.deepEqual(bytes.slice(0,32),this.token);
    const view=new DataView(bytes.buffer,bytes.byteOffset+32,24),seq=view.getUint32(0,true),completed=view.getBigUint64(8,true),total=view.getBigUint64(16,true);
    assert.equal(this.pending,null);assert.equal(seq,++this.sequence);assert.equal(view.getUint32(4,true),1);assert.ok(completed<=total&&total>0n);
    this.pending={seq,completed,total};return JSON.stringify({seq,completed:String(completed),total:String(total)});
  }
  reply(accepted){assert.ok(this.pending);const bytes=new Uint8Array(16),view=new DataView(bytes.buffer);view.setUint32(0,this.pending.seq,true);view.setUint32(4,accepted?0:1,true);view.setBigUint64(8,this.pending.completed,true);this.pending=null;return bytes;}
  free(){assert.equal(this.freed,false);this.freed=true;}
}
function hostFixture(limits={}){WorkerMock.workers=[];WorkerMock.autoPrepare=true;globalThis.Worker=WorkerMock;return new WasmTaskExecutor({validator:{WebValidatedModule:HostValidator},limits});}
function progressBytes({token=8,seq=1,completed=1n,total=1n}={}){const bytes=new Uint8Array(56);bytes.fill(token,0,32);const view=new DataView(bytes.buffer,32);view.setUint32(0,seq,true);view.setUint32(4,1,true);view.setBigUint64(8,completed,true);view.setBigUint64(16,total,true);return bytes.buffer;}
test("Host Task yields once, awaits actual parent acceptance and resumes same Worker without resetting deadline",async()=>{
 const executor=hostFixture(),handle=await executor.prepare(bytes,digest("a"));let reply;const answer=new Promise(resolve=>{reply=resolve;});let calls=0;
 const task=executor.invokeHost(handle,"f",request,{hostContext:{token:new Uint8Array(32).fill(8),onProgress:p=>{calls++;assert.deepEqual(p,{seq:1,completed:"1",total:"1"});return answer;}}});
 const worker=invocations()[0];worker.start();worker.emit({type:"host_request",request:progressBytes()});await tick();assert.equal(calls,1);assert.notEqual(worker.message.type,"host_reply");assert.equal(executor.statistics.accepted,0);
 reply(true);await tick();assert.equal(worker.message.type,"host_reply");assert.equal(new DataView(worker.message.reply).getUint32(4,true),0);worker.result();await task;assert.equal(worker.terminated,true);assert.equal(calls,1);executor.close();
});
test("Host Task cancellation drops delayed parent reply and never resumes retired Worker",async()=>{
 const executor=hostFixture(),handle=await executor.prepare(bytes,digest("a")),controller=new AbortController();let reply;const answer=new Promise(resolve=>{reply=resolve;});
 const task=executor.invokeHost(handle,"f",request,{signal:controller.signal,hostContext:{token:new Uint8Array(32).fill(8),onProgress:()=>answer}}).catch(error=>error);
 const worker=invocations()[0];worker.start();worker.emit({type:"host_request",request:progressBytes()});await tick();controller.abort();reply(true);await tick();assert.equal((await task).kind,"cancelled");assert.equal(worker.terminated,true);assert.notEqual(worker.message.type,"host_reply");assert.equal(executor.statistics.accepted,0);executor.close();
});
test("Host Task rejects wrong context, duplicate request and missing reply within original deadline",async()=>{
 for(const mode of["token","duplicate","missing"]){
  const executor=hostFixture({wallMs:20}),handle=await executor.prepare(bytes,digest("a"));
  const task=executor.invokeHost(handle,"f",request,{hostContext:{token:new Uint8Array(32).fill(8),onProgress:()=>new Promise(()=>{})}}).catch(error=>error);
  const worker=invocations()[0];worker.start();worker.emit({type:"host_request",request:progressBytes({token:mode==="token"?9:8})});if(mode==="duplicate")worker.emit({type:"host_request",request:progressBytes()});
  const failure=await task;assert.equal(failure.kind,mode==="missing"?"timeout":"protocol");assert.equal(worker.terminated,true);assert.equal(executor.statistics.accepted,0);executor.close();
 }
});

class NumberValidator extends Validator{
 descriptor_json(){return JSON.stringify({module_digest:this.digest,section:{profile:"cell.host.public_number.task.v1",library:{functions:[{id:"f",capabilities:["ui.public_property.read"]}]}}});}
 validate_number_request(id,bytes){return this.validate_request(id,bytes);}
 validate_number_response(id,status,bytes){assert.equal(WorkerMock.workers.at(-1).terminated,true);return this.validate_response(id,status,bytes);}
 number_session(_id,token){return new NumberSessionMock(token,2);}
}
class NumberSessionMock{
 constructor(token,op){this.token=new Uint8Array(token);this.op=op;this.seen=false;this.pending=null;this.freed=false;}
 accept_request(bytes){assert.equal(this.freed,false);assert.equal(bytes.byteLength,56);assert.deepEqual(bytes.slice(0,32),this.token);assert.equal(this.seen,false);const view=new DataView(bytes.buffer,bytes.byteOffset+32,24),seq=view.getUint32(0,true),op=view.getUint32(4,true),value=view.getFloat64(8,true);assert.equal(seq,1);assert.equal(op,this.op);assert.equal(view.getBigUint64(16,true),0n);assert.ok(Number.isFinite(value)&&!Object.is(value,-0));assert.equal(value,0);this.seen=true;this.pending={seq,op,value};return JSON.stringify(this.pending);}
 reply(status,value){assert.ok(this.pending);assert.ok(status>=0&&status<=6&&Number.isInteger(status));assert.ok(Number.isFinite(value)&&!Object.is(value,-0));if(status!==0)assert.equal(value,0);const bytes=new Uint8Array(16),view=new DataView(bytes.buffer);view.setUint32(0,1,true);view.setUint32(4,status,true);view.setFloat64(8,value,true);this.pending=null;return bytes;}
 free(){assert.equal(this.freed,false);this.freed=true;}
}
function numberFixture(limits={}){WorkerMock.workers=[];WorkerMock.autoPrepare=true;globalThis.Worker=WorkerMock;return new WasmTaskExecutor({validator:{WebValidatedModule:NumberValidator},limits});}
function numberBytes(op=2,value=0){const bytes=new Uint8Array(56);bytes.fill(8,0,32);const view=new DataView(bytes.buffer,32);view.setUint32(0,1,true);view.setUint32(4,op,true);view.setFloat64(8,value,true);return bytes.buffer;}
test("public Number Host resumes one Worker with the real typed parent value",async()=>{
 const executor=numberFixture(),handle=await executor.prepare(bytes,digest("a"));let calls=0;
 const task=executor.invokePublicNumber(handle,"f",request,{hostContext:{token:new Uint8Array(32).fill(8),onNumberRequest:r=>{calls++;assert.deepEqual(r,{seq:1,op:2,value:0});return{status:0,value:42.25};}}});
 const worker=invocations()[0];worker.start();worker.emit({type:"number_request",request:numberBytes()});await tick();assert.equal(new DataView(worker.message.reply).getFloat64(8,true),42.25);worker.result({wire_version:1,outputs:{value:{kind:"number",value:42.25}}});assert.equal((await task).wire.outputs.value.value,42.25);assert.equal(calls,1);executor.close();
});
test("typed Number parent refusal cannot be replaced by malicious guest success",async()=>{
 for(const[status,kind]of[[1,"permission"],[2,"budget"],[3,"cancelled"],[4,"unavailable"],[5,"input"],[6,"protocol"]]){
  const executor=numberFixture(),handle=await executor.prepare(bytes,digest("a"));
  const task=executor.invokePublicNumber(handle,"f",request,{hostContext:{token:new Uint8Array(32).fill(8),onNumberRequest:()=>({status,value:0})}}).catch(error=>error);
  const worker=invocations()[0];worker.start();worker.emit({type:"number_request",request:numberBytes()});await tick();assert.equal(new DataView(worker.message.reply).getUint32(4,true),status);worker.result();assert.equal((await task).kind,kind);assert.equal(worker.terminated,true);assert.equal(executor.statistics.accepted,0);executor.close();
 }
});
test("Number wrong operation and repeated request never invoke parent twice",async()=>{
 for(const mode of["wrong_op","repeat"]){const executor=numberFixture(),handle=await executor.prepare(bytes,digest("a"));let calls=0;
 const task=executor.invokePublicNumber(handle,"f",request,{hostContext:{token:new Uint8Array(32).fill(8),onNumberRequest:()=>{calls++;return{status:0,value:0.5};}}}).catch(error=>error);
 const worker=invocations()[0];worker.start();worker.emit({type:"number_request",request:numberBytes(mode==="wrong_op"?3:2,mode==="wrong_op"?0.75:0)});
 if(mode==="repeat"){await tick();worker.emit({type:"number_request",request:numberBytes()});}
 assert.equal((await task).kind,"protocol");assert.equal(calls,mode==="repeat"?1:0);executor.close();}
});
test("cancelled Number Task cannot resume with late target acknowledgement",async()=>{
 const executor=numberFixture(),handle=await executor.prepare(bytes,digest("a")),controller=new AbortController();let complete;
 const task=executor.invokePublicNumber(handle,"f",request,{signal:controller.signal,hostContext:{token:new Uint8Array(32).fill(8),onNumberRequest:()=>new Promise(resolve=>{complete=resolve;})}}).catch(error=>error);
 const worker=invocations()[0];worker.start();worker.emit({type:"number_request",request:numberBytes()});await tick();controller.abort();complete({status:0,value:0.5});await tick();assert.equal((await task).kind,"cancelled");assert.equal(worker.terminated,true);assert.notEqual(worker.message.type,"host_reply");executor.close();
});

class AnimatorValidator extends Validator{
 descriptor_json(){return JSON.stringify({module_digest:this.digest,section:{profile:"cell.host.animator.task.v1",library:{functions:[{id:"f",capabilities:["animator.get_phase"]}]}}});}
 validate_animator_request(id,bytes){return this.validate_request(id,bytes);}
 validate_animator_response(id,status,bytes){assert.equal(WorkerMock.workers.at(-1).terminated,true);return this.validate_response(id,status,bytes);}
 animator_session(_id,token){return new AnimatorSessionMock(token,4);}
}
class AnimatorSessionMock{
 constructor(token,op){this.token=new Uint8Array(token);this.op=op;this.seen=false;this.pending=null;this.freed=false;}
 accept_request(bytes){assert.equal(this.freed,false);assert.equal(bytes.byteLength,56);assert.deepEqual(bytes.slice(0,32),this.token);assert.equal(this.seen,false);const view=new DataView(bytes.buffer,bytes.byteOffset+32,24),seq=view.getUint32(0,true),op=view.getUint32(4,true),value=view.getFloat64(8,true);assert.equal(seq,1);assert.equal(op,this.op);assert.equal(view.getBigUint64(16,true),0n);assert.ok(Number.isFinite(value)&&!Object.is(value,-0));assert.equal(value,0);this.seen=true;this.pending={seq,op,value};return JSON.stringify(this.pending);}
 reply(status,value){assert.ok(this.pending);assert.ok(status>=0&&status<=6&&Number.isInteger(status));assert.ok(Number.isFinite(value)&&!Object.is(value,-0));if(status!==0)assert.equal(value,0);const bytes=new Uint8Array(16),view=new DataView(bytes.buffer);view.setUint32(0,1,true);view.setUint32(4,status,true);view.setFloat64(8,value,true);this.pending=null;return bytes;}
 free(){assert.equal(this.freed,false);this.freed=true;}
}
function animatorFixture(limits={}){WorkerMock.workers=[];WorkerMock.autoPrepare=true;globalThis.Worker=WorkerMock;return new WasmTaskExecutor({validator:{WebValidatedModule:AnimatorValidator},limits});}
function animatorBytes(op=4,value=0){const bytes=new Uint8Array(56);bytes.fill(8,0,32);const view=new DataView(bytes.buffer,32);view.setUint32(0,1,true);view.setUint32(4,op,true);view.setFloat64(8,value,true);return bytes.buffer;}
test("public Animator Host resumes one Worker with the real typed parent value",async()=>{
 const executor=animatorFixture(),handle=await executor.prepare(bytes,digest("a"));let calls=0;
 const task=executor.invokeAnimator(handle,"f",request,{hostContext:{token:new Uint8Array(32).fill(8),onAnimatorRequest:r=>{calls++;assert.deepEqual(r,{seq:1,op:4,value:0});return{status:0,value:42.25};}}});
 const worker=invocations()[0];worker.start();worker.emit({type:"animator_request",request:animatorBytes()});await tick();assert.equal(new DataView(worker.message.reply).getFloat64(8,true),42.25);worker.result({wire_version:1,outputs:{seconds:{kind:"number",value:42.25}}});assert.equal((await task).wire.outputs.seconds.value,42.25);assert.equal(calls,1);executor.close();
});
test("typed Animator parent refusal cannot be replaced by malicious guest success",async()=>{
 for(const[status,kind]of[[1,"permission"],[2,"budget"],[3,"cancelled"],[4,"unavailable"],[5,"input"],[6,"protocol"]]){
  const executor=animatorFixture(),handle=await executor.prepare(bytes,digest("a"));
  const task=executor.invokeAnimator(handle,"f",request,{hostContext:{token:new Uint8Array(32).fill(8),onAnimatorRequest:()=>({status,value:0})}}).catch(error=>error);
  const worker=invocations()[0];worker.start();worker.emit({type:"animator_request",request:animatorBytes()});await tick();assert.equal(new DataView(worker.message.reply).getUint32(4,true),status);worker.result();assert.equal((await task).kind,kind);assert.equal(worker.terminated,true);assert.equal(executor.statistics.accepted,0);executor.close();
 }
});
test("Animator wrong operation and repeated request never invoke parent twice",async()=>{
 for(const mode of["wrong_op","repeat"]){const executor=animatorFixture(),handle=await executor.prepare(bytes,digest("a"));let calls=0;
 const task=executor.invokeAnimator(handle,"f",request,{hostContext:{token:new Uint8Array(32).fill(8),onAnimatorRequest:()=>{calls++;return{status:0,value:0.5};}}}).catch(error=>error);
 const worker=invocations()[0];worker.start();worker.emit({type:"animator_request",request:animatorBytes(mode==="wrong_op"?5:4,mode==="wrong_op"?0.75:0)});
 if(mode==="repeat"){await tick();worker.emit({type:"animator_request",request:animatorBytes()});}
 assert.equal((await task).kind,"protocol");assert.equal(calls,mode==="repeat"?1:0);executor.close();}
});
test("cancelled Animator Task cannot resume with late target acknowledgement",async()=>{
 const executor=animatorFixture(),handle=await executor.prepare(bytes,digest("a")),controller=new AbortController();let complete;
 const task=executor.invokeAnimator(handle,"f",request,{signal:controller.signal,hostContext:{token:new Uint8Array(32).fill(8),onAnimatorRequest:()=>new Promise(resolve=>{complete=resolve;})}}).catch(error=>error);
 const worker=invocations()[0];worker.start();worker.emit({type:"animator_request",request:animatorBytes()});await tick();controller.abort();complete({status:0,value:0.5});await tick();assert.equal((await task).kind,"cancelled");assert.equal(worker.terminated,true);assert.notEqual(worker.message.type,"host_reply");executor.close();
});
