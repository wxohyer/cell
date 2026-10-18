// App bridge lifecycle tests with a deterministic clock and controlled loading /
// executor. These do not replace actual browser, Rust validator or guest tests.
import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs/promises";

const source = await fs.readFile(new URL("../../../player/web/function-tasks.js", import.meta.url), "utf8");
assert.equal(source.split("import(url.href)").length, 2, "one controlled module-loading seam");
// Evaluate the production body with only its ESM loading/platform surfaces
// replaced. Each test gets an isolated environment; no real timers or globals.
const instantiate = new Function("load", "performance", "setTimeout", "clearTimeout", "document", "location",
  source.replace("import(url.href)", "load(url.href)").replace(/^export /gm, "") +
  "\nreturn {submitAnimatorFunctionTask,takeFunctionAnimatorRequest,replyFunctionAnimatorRequest,submitPublicNumberFunctionTask,takeFunctionNumberRequest,replyFunctionNumberRequest,submitHostFunctionTask,takeFunctionHostRequest,replyFunctionHostRequest,setFunctionTaskWake,createFunctionTasks,submitFunctionTask,takeFunctionTask,cancelFunctionTask,closeFunctionTasks,submitBufferFunctionTask,takeBufferFunctionTask,bufferFunctionResultMetadata,bufferFunctionResultView,disposeBufferFunctionResult,submitTypedFunctionTask,takeTypedFunctionTask,typedFunctionResultMetadata,disposeTypedFunctionResult};");
function deferred() {
  let resolve, reject;
  const promise = new Promise((a, b) => { resolve = a; reject = b; });
  return {promise, resolve, reject};
}
const flush = async () => { for (let i = 0; i < 8; i++) await Promise.resolve(); };
function harness() {
  let now = 0, timerId = 0;
  const timers = new Map();
  const metrics = {loads:0, continuations:0, constructors:0, factories:0, closed:0, preparations:[], invocations:[]};
  const loading = deferred();
  const controlled = (records, data, signal) => {
    const pending = deferred();
    const record = {...data, ...pending, aborted:false};
    records.push(record);
    signal.addEventListener("abort", () => {
      record.aborted = true;
      pending.reject({kind:"cancelled", message:"cancelled by controller"});
    }, {once:true});
    return pending.promise;
  };
  class Executor {
    constructor({validator}) { metrics.constructors++; this.validator = validator; }
    prepare(bytes, digest, {signal}) {
      new this.validator.WebValidatedModule(bytes, digest);
      return controlled(metrics.preparations, {digest}, signal);
    }
    invoke(handle, functionId, request, {signal}) {
      return controlled(metrics.invocations, {digest:handle.digest, functionId}, signal);
    }
    invokeHost(handle,functionId,request,{signal,hostContext}){return controlled(metrics.invocations,{digest:handle.digest,functionId,hostContext},signal);}
    invokePublicNumber(handle,functionId,request,{signal,hostContext}){return controlled(metrics.invocations,{digest:handle.digest,functionId,numberContext:hostContext},signal);}
    invokeAnimator(handle,functionId,request,{signal,hostContext}){return controlled(metrics.invocations,{digest:handle.digest,functionId,animatorContext:hostContext},signal);}
    invokeTyped(handle,functionId,request,{signal}) {return controlled(metrics.invocations,{digest:handle.digest,functionId,typed:true},signal);}
    invokeBuffer(handle,functionId,request,inputs,{signal,outputCapacity}) {
      const copied=inputs.map(input=>({slot:input.slot,bytes:input.bytes.slice(0)}));
      const promise=controlled(metrics.invocations,{digest:handle.digest,functionId,buffer:true,outputCapacity,copied},signal);
      return promise.finally(()=>{for(const input of copied)if(input.bytes.byteLength)input.bytes.transfer(0);});
    }
    close() { metrics.closed++; }
  }
  const bridge = instantiate(url => {
    metrics.loads++;
    assert.equal(url, "https://cell.example/app/cell-function-wasm/runner.js");
    return {then(callback) { metrics.continuations++; return loading.promise.then(callback); }};
  }, {now:() => now}, (fn, delay) => {
    const id = ++timerId;
    timers.set(id, {fn, at:now+delay});
    return id;
  }, id => timers.delete(id), {baseURI:"https://cell.example/app/"}, {origin:"https://cell.example"});
  const host = bridge.createFunctionTasks(() => { metrics.factories++; return {}; });
  const submit = () => bridge.submitFunctionTask(host, new Uint8Array([1]), "digest", "function", new Uint8Array([1]));
  const advance = (ms, runTimers = true) => {
    now += ms;
    if (!runTimers) return;
    for (;;) {
      const due = [...timers].filter(([, timer]) => timer.at <= now).sort((a,b) => a[1].at-b[1].at)[0];
      if (!due) break;
      timers.delete(due[0]); due[1].fn();
    }
  };
  const load = async () => { loading.resolve({WasmTaskExecutor:Executor}); await flush(); };
  const prepare = async (index=0) => { const p = metrics.preparations[index]; p.resolve({digest:p.digest}); await flush(); };
  const complete = async (index=0) => {
    const p = metrics.invocations[index];
    p.resolve({status:"ok", module_digest:p.digest, function_id:p.functionId,
      wire:{wire_version:1, outputs:{value:{kind:"integer",value:"9223372036854775807"}}}});
    await flush();
  };
  const take = task => { const value = bridge.takeFunctionTask(task); return value === undefined ? undefined : JSON.parse(value); };
  const timeout = task => { const result = take(task); assert.equal(result.error.kind,"timeout"); assert.equal(result.error.code,"cell.wasm.timeout"); assert.equal(take(task),undefined); };
  const resources={execution:0,output:0};
  const submitBuffer=(capacity=8)=>bridge.submitBufferFunctionTask(host,new Uint8Array([1]),"digest","function",new Uint8Array([1]),
    [{slot:1,bytes:new Uint8Array([1,2,3]).buffer}],capacity,()=>{resources.execution++;assert(metrics.invocations.every(i=>!i.buffer||i.copied.every(v=>v.bytes.byteLength===0)),"execution guard follows runner cleanup");},()=>resources.output++);
  const completeBuffer=async(index=0,identity={})=>{
    const p=metrics.invocations[index],bytes=new Uint8Array(8).buffer;
    const result={status:"ok",module_digest:p.digest,function_id:p.functionId,wire:{wire_version:1,outputs:{output:{kind:"bytes",slot:1,length:3}}},
      buffers:[{slot:1,bytes,length:3}],releaseBuffers(){if(bytes.byteLength)bytes.transfer(0);},...identity};
    p.resolve(result);await flush();return{result,bytes};};
  return {bridge, host, submit, submitBuffer,completeBuffer,resources,advance, load, prepare, complete, take, timeout, timers, metrics, loading};
}

test("eight cancelled loading tasks release slots, payloads and timers", async () => {
  const h = harness();
  const tasks = Array.from({length:8}, h.submit);
  assert.throws(h.submit, /admission budget/);
  for (const task of tasks) h.bridge.cancelFunctionTask(task);
  assert.equal(h.timers.size,0);
  assert.equal(h.host.tasks.size,0);
  assert(tasks.every(task => task.bytes === null && task.request === null && task.outcome === null));
  await h.load();
  assert.equal(h.metrics.factories,0);
  assert.equal(h.metrics.preparations.length,0);
  h.bridge.closeFunctionTasks(h.host);
});

test("a completed result retains its slot until one Rust take and preserves i64 text", async () => {
  const h = harness();
  const task = h.submit();
  await h.load(); await h.prepare(); await h.complete();
  assert.equal(h.timers.size,0);
  assert.equal(h.host.tasks.size,1);
  const result = h.take(task);
  assert.equal(result.status,0);
  assert.equal(JSON.parse(result.wire).outputs.value.value,"9223372036854775807");
  assert.equal(h.host.tasks.size,0);
  assert.equal(h.take(task),undefined);
  h.bridge.closeFunctionTasks(h.host);
});

test("close before loading retires factory and timers before the late import", async () => {
  const h = harness();
  const task = h.submit();
  h.bridge.closeFunctionTasks(h.host);
  assert.equal(h.timers.size,0);
  assert.equal(h.host.factory,null);
  await h.load();
  assert.equal(h.metrics.constructors,0);
  assert.equal(h.metrics.factories,0);
  assert.equal(h.take(task),undefined);
});

test("hung loading times out all eight slots once; late import cannot start any guest", async () => {
  const h = harness();
  const tasks = Array.from({length:8}, h.submit);
  h.advance(9999);
  assert(tasks.every(task => h.take(task) === undefined));
  h.advance(1);
  assert.equal(h.host.loadState,"failed");
  assert.equal(h.host.factory,null);
  assert.equal(h.timers.size,0);
  // Keep retained outcomes bounded until Rust receives them, then reclaim slots.
  assert.equal(h.host.tasks.size,8);
  assert.throws(h.submit,/admission budget/);
  tasks.forEach(h.timeout);
  assert.equal(h.host.tasks.size,0);
  assert(tasks.every(task => task.bytes === null && task.request === null));
  await h.load();
  assert.equal(h.metrics.constructors,0);
  assert.equal(h.metrics.factories,0);
  assert.equal(h.metrics.invocations.length,0);
  const rejected = h.submit();
  h.timeout(rejected);
  assert.equal(h.metrics.loads,1,"failed host does not restart module loading");
  assert.equal(h.timers.size,0);
  h.bridge.closeFunctionTasks(h.host);
});

test("late import is rejected by monotonic deadline even if browser timer delivery is delayed", async () => {
  const h = harness();
  const task = h.submit();
  h.advance(10001,false);
  await h.load();
  h.timeout(task);
  assert.equal(h.timers.size,0);
  assert.equal(h.metrics.constructors,0);
  assert.equal(h.metrics.factories,0);
  h.bridge.closeFunctionTasks(h.host);
});

test("nine seconds of loading leave only one second for preparation", async () => {
  const h = harness();
  const task = h.submit();
  h.advance(9000);
  await h.load();
  assert.equal(h.metrics.preparations.length,1);
  h.advance(1000);
  h.timeout(task);
  assert.equal(h.metrics.preparations[0].aborted,true);
  await h.prepare();
  assert.equal(h.metrics.invocations.length,0);
  assert.equal(h.timers.size,0);
  assert.equal(h.host.tasks.size,0);
  h.bridge.closeFunctionTasks(h.host);
});

test("preparation acceptance checks the original deadline before guest submission", async () => {
  const h = harness();
  const task = h.submit();
  await h.load();
  h.advance(10001,false);
  await h.prepare();
  h.timeout(task);
  assert.equal(h.metrics.invocations.length,0);
  assert.equal(h.timers.size,0);
  h.bridge.closeFunctionTasks(h.host);
});

test("ready host uses each submission's own deadline and leaves guest deadlines to M2", async () => {
  const h = harness();
  await h.load();
  const first = h.submit();
  h.advance(5000);
  const second = h.submit();
  h.advance(5000);
  h.timeout(first);
  assert.equal(h.take(second),undefined);
  h.advance(4999);
  await h.prepare(1);
  assert.equal(h.timers.size,0);
  h.advance(5000);
  await h.complete();
  assert.equal(h.take(second).status,0);
  assert.equal(h.metrics.invocations.length,1);
  h.bridge.closeFunctionTasks(h.host);
});

test("repeated submit/cancel during one hung load adds no hidden per-task import continuations", async () => {
  const h = harness();
  for (let i = 0; i < 200; i++) {
    const task = h.submit();
    h.bridge.cancelFunctionTask(task);
  }
  assert.equal(h.metrics.loads,1);
  assert.equal(h.metrics.continuations,1);
  assert.equal(h.host.tasks.size,0);
  assert.equal(h.timers.size,0);
  h.bridge.closeFunctionTasks(h.host);
  await h.load();
  assert.equal(h.metrics.factories,0);
  assert.equal(h.metrics.constructors,0);
});

test("close during preparation aborts it and cannot reenter a dropped factory", async () => {
  const h = harness();
  const task = h.submit();
  await h.load();
  assert.equal(h.metrics.factories,1);
  h.bridge.closeFunctionTasks(h.host);
  assert.equal(h.timers.size,0);
  assert.equal(h.metrics.preparations[0].aborted,true);
  await h.prepare();
  assert.equal(h.take(task),undefined);
  assert.equal(h.metrics.invocations.length,0);
  assert.equal(h.metrics.factories,1);
  assert.equal(h.metrics.closed,1);
});

test("module loading rejection produces one bounded failure and releases all timers", async () => {
  const h = harness();
  const tasks = [h.submit(),h.submit()];
  h.loading.reject(new Error("module unavailable"));
  await flush();
  assert.equal(h.timers.size,0);
  for (const task of tasks) { assert.equal(h.take(task).error.kind,"protocol"); assert.equal(h.take(task),undefined); }
  assert.equal(h.host.tasks.size,0);
  assert.equal(h.host.factory,null);
  h.bridge.closeFunctionTasks(h.host);
});

test('buffer submit passes bounded credit only after preparation, one take preserves raw capacity until detach',async()=>{
  const h=harness(),task=h.submitBuffer(8);
  assert.equal(h.metrics.invocations.length,0);await h.load();assert.equal(h.metrics.invocations.length,0);
  await h.prepare();assert.equal(h.metrics.invocations[0].outputCapacity,8);
  assert.equal(task.inputs,null,'App source buffers detached after runner transfer copy');
  const {bytes}=await h.completeBuffer();assert.equal(h.resources.execution,1);assert.equal(h.resources.output,0);
  const outcome=h.bridge.takeBufferFunctionTask(task);assert.equal(h.bridge.takeBufferFunctionTask(task),undefined);
  const metadata=JSON.parse(h.bridge.bufferFunctionResultMetadata(outcome));
  assert.equal(metadata.buffers[0].capacity,8);assert.equal(metadata.buffers[0].length,3);
  assert.equal(h.bridge.bufferFunctionResultView(outcome,1).length,3);
  h.bridge.cancelFunctionTask(task);assert.equal(bytes.byteLength,8,'taken outcome owns the output guard');
  h.bridge.disposeBufferFunctionResult(outcome);assert.equal(bytes.byteLength,0);assert.equal(h.resources.output,1);
  h.bridge.disposeBufferFunctionResult(outcome);assert.equal(h.resources.output,1);h.bridge.closeFunctionTasks(h.host);
});
test('buffer cancellation waits for actual executor rejection before execution/output credits retire',async()=>{
  const h=harness(),task=h.submitBuffer();await h.load();await h.prepare();
  const late=h.metrics.invocations[0];h.bridge.cancelFunctionTask(task);
  assert.equal(h.resources.execution,0);assert.equal(h.resources.output,0,'logical cancel is not physical completion');
  assert.equal(h.bridge.takeBufferFunctionTask(task),undefined);await flush();
  assert.equal(h.resources.execution,1);assert.equal(h.resources.output,1);
  late.resolve({});await flush();assert.equal(h.resources.execution,1);assert.equal(h.host.tasks.size,0);h.bridge.closeFunctionTasks(h.host);
});
test('cancel during buffer loading detaches App source copies and prevents late guest creation',async()=>{
  const h=harness(),task=h.submitBuffer();const input=task.inputs[0].bytes;
  h.bridge.cancelFunctionTask(task);assert.equal(input.byteLength,0);
  assert.equal(h.resources.execution,1);assert.equal(h.resources.output,1);
  await h.load();assert.equal(h.metrics.invocations.length,0);assert.equal(h.metrics.preparations.length,0);h.bridge.closeFunctionTasks(h.host);
});
test('unconsumed successful buffer is explicitly detached on cancel and scope mismatch never publishes',async()=>{
  const h=harness(),first=h.submitBuffer();await h.load();await h.prepare();const output=await h.completeBuffer();
  h.bridge.cancelFunctionTask(first);assert.equal(output.bytes.byteLength,0);assert.equal(h.resources.output,1);
  const next=h.submitBuffer();await h.prepare(1);const bad=await h.completeBuffer(1,{module_digest:'foreign'});
  assert.equal(bad.bytes.byteLength,0);const receipt=h.bridge.takeBufferFunctionTask(next);
  assert.equal(receipt.error.kind,'identity_mismatch');assert.equal(h.resources.execution,2);assert.equal(h.resources.output,1,'terminal error metadata retains output credit');h.bridge.disposeBufferFunctionResult(receipt);assert.equal(h.resources.output,2);h.bridge.closeFunctionTasks(h.host);
});
test('buffer business errors keep code and field while transport disposal precedes output credit',async()=>{
  const h=harness(),task=h.submitBuffer();await h.load();await h.prepare();
  const p=h.metrics.invocations[0];let disposed=false;
  p.resolve({status:'business_error',module_digest:p.digest,function_id:p.functionId,
    wire:{wire_version:1,error:{code:'org.cell.buffer.codec',message:'invalid UTF-8',field:'input'}},buffers:[],releaseBuffers(){disposed=true;}});
  await flush();const outcome=h.bridge.takeBufferFunctionTask(task);
  const receipt=JSON.parse(h.bridge.bufferFunctionResultMetadata(outcome));
  assert.equal(receipt.status,1);assert.equal(JSON.parse(receipt.wire).error.field,'input');assert.equal(h.resources.output,0);
  h.bridge.disposeBufferFunctionResult(outcome);assert(disposed);assert.equal(h.resources.output,1);h.bridge.closeFunctionTasks(h.host);
});

test('close during buffer preparation leaves credits until the actual rejection continuation cleans copies',async()=>{
  const h=harness(),task=h.submitBuffer();await h.load();
  assert.equal(task.running,true);h.bridge.closeFunctionTasks(h.host);
  assert.equal(h.resources.execution,0);assert.equal(h.resources.output,0);
  assert.equal(h.bridge.takeBufferFunctionTask(task),undefined);await flush();
  assert.equal(h.resources.execution,1);assert.equal(h.resources.output,1);
  h.metrics.preparations[0].resolve({digest:'digest'});await flush();
  assert.equal(h.metrics.invocations.length,0);assert.equal(h.resources.execution,1);assert.equal(h.resources.output,1);
});
test('terminal buffer failure retains control credit until its single take is explicitly disposed',async()=>{
  const h=harness(),task=h.submitBuffer();await h.load();await h.prepare();
  h.metrics.invocations[0].reject({kind:'budget',code:'cell.wasm.budget',message:'capacity refused'});await flush();
  assert.equal(h.resources.execution,1);assert.equal(h.resources.output,0);
  const outcome=h.bridge.takeBufferFunctionTask(task);assert.equal(h.bridge.takeBufferFunctionTask(task),undefined);
  assert.equal(JSON.parse(h.bridge.bufferFunctionResultMetadata(outcome)).error.kind,'budget');
  h.bridge.disposeBufferFunctionResult(outcome);assert.equal(h.resources.output,1);
  h.bridge.disposeBufferFunctionResult(outcome);h.bridge.cancelFunctionTask(task);
  assert.equal(h.resources.output,1);h.bridge.closeFunctionTasks(h.host);
});

test("typed App retains peak lease until complete result disposal and guards receipt until retirement",async()=>{
 const h=harness();let releases=0;const task=h.bridge.submitTypedFunctionTask(h.host,new Uint8Array([1]),"digest","typed",new Uint8Array(70000),()=>releases++);await h.load();await h.prepare();assert.equal(h.metrics.invocations[0].typed,true);assert.equal(h.bridge.takeTypedFunctionTask(task),undefined);await h.complete();const outcome=h.bridge.takeTypedFunctionTask(task);assert.equal(JSON.parse(h.bridge.typedFunctionResultMetadata(outcome)).status,0);assert.equal(releases,0);h.bridge.disposeTypedFunctionResult(outcome);assert.equal(releases,1);h.bridge.disposeTypedFunctionResult(outcome);assert.equal(releases,1);
});
test("typed running cancel waits for invocation promise retirement before releasing peak lease",async()=>{
 const h=harness();let releases=0;const task=h.bridge.submitTypedFunctionTask(h.host,new Uint8Array([1]),"digest","typed",new Uint8Array([1]),()=>releases++);await h.load();await h.prepare();h.bridge.cancelFunctionTask(task);assert.equal(releases,0);await flush();assert.equal(releases,1);assert.equal(h.bridge.takeTypedFunctionTask(task),undefined);
});


test("task wake is takeable only after retirement, supports late registration and callback removal", async()=>{
 for(const kind of ["scalar","buffer","typed"]) for(const late of [false,true]) {
  const h=harness();let releases=0,wakes=0;
  const task=kind==="scalar"?h.submit():kind==="buffer"?h.submitBuffer():h.bridge.submitTypedFunctionTask(h.host,new Uint8Array([1]),"digest","typed",new Uint8Array([1]),()=>releases++);
  let outcome;
  const wake=()=>{
   wakes++;assert(!task.running);h.bridge.setFunctionTaskWake(task,null);
   if(kind==="buffer"){assert.equal(h.resources.execution,1);assert.equal(h.resources.output,0);outcome=h.bridge.takeBufferFunctionTask(task);}
   else if(kind==="typed"){assert.equal(releases,0);outcome=h.bridge.takeTypedFunctionTask(task);}
   else outcome=h.bridge.takeFunctionTask(task);
   assert.notEqual(outcome,undefined);
  };
  if(!late)h.bridge.setFunctionTaskWake(task,wake);
  await h.load();await h.prepare();
  if(kind==="buffer")await h.completeBuffer();else await h.complete();
  if(late){assert.equal(wakes,0);h.bridge.setFunctionTaskWake(task,wake);}
  assert.equal(wakes,1);
  if(kind==="buffer"){h.bridge.disposeBufferFunctionResult(outcome);assert.equal(h.resources.output,1);}
  if(kind==="typed"){h.bridge.disposeTypedFunctionResult(outcome);assert.equal(releases,1);}
  h.bridge.cancelFunctionTask(task);await flush();assert.equal(wakes,1);
 }
});
test("running cancellation wake follows actual buffer and typed resource retirement",async()=>{
 for(const kind of ["buffer","typed"]){
  const h=harness();let releases=0,wakes=0;
  const task=kind==="buffer"?h.submitBuffer():h.bridge.submitTypedFunctionTask(h.host,new Uint8Array([1]),"digest","typed",new Uint8Array([1]),()=>releases++);
  await h.load();await h.prepare();
  h.bridge.setFunctionTaskWake(task,()=>{wakes++;assert.equal(task.running,false);assert.equal(kind==="buffer"?h.resources.execution:releases,1);});
  h.bridge.cancelFunctionTask(task);assert.equal(wakes,0);await flush();assert.equal(wakes,1);
  h.bridge.setFunctionTaskWake(task,null);h.bridge.closeFunctionTasks(h.host);await flush();assert.equal(wakes,1);
 }
});


test("external Host progress waits for one exact ACK and cancellation seals the callback",async()=>{
 const h=harness(),token=new Uint8Array(32);token[0]=1;
 const task=h.bridge.submitHostFunctionTask(h.host,new Uint8Array([1]),"digest","function",new Uint8Array([1]),token);
 let wakes=0;h.bridge.setFunctionTaskWake(task,()=>wakes++);
 await h.load();await h.prepare();
 let completed=false;
 const waiting=h.metrics.invocations[0].hostContext.onProgress({seq:1,completed:"0",total:"4096"}).then(accepted=>{completed=accepted;});
 await flush();assert.equal(completed,false);assert.equal(wakes,1);
 assert.deepEqual(JSON.parse(h.bridge.takeFunctionHostRequest(task)),{seq:1,completed:"0",total:"4096"});
 assert.equal(h.bridge.takeFunctionHostRequest(task),undefined);
 assert.throws(()=>h.bridge.replyFunctionHostRequest(task,2,true),/differs/);
 h.bridge.replyFunctionHostRequest(task,1,true);await waiting;assert.equal(completed,true);
 assert.throws(()=>h.bridge.replyFunctionHostRequest(task,1,true),/differs/);
 let denied=null;const pending=h.metrics.invocations[0].hostContext.onProgress({seq:2,completed:"132",total:"4096"}).then(a=>{denied=a;});
 await flush();h.bridge.cancelFunctionTask(task);await pending;assert.equal(denied,false);
 assert.equal(h.bridge.takeFunctionHostRequest(task),undefined);
 assert.throws(()=>h.bridge.replyFunctionHostRequest(task,2,true),/differs/);
 h.bridge.closeFunctionTasks(h.host);
});


test("public Number typed ACK remains pending until original parent reply and late/cancel cannot resume",async()=>{
 const h=harness(),token=new Uint8Array(32);token[0]=2;
 const task=h.bridge.submitPublicNumberFunctionTask(h.host,new Uint8Array([1]),"digest","function",new Uint8Array([1]),token);
 await h.load();await h.prepare();let resolved=null;
 const pending=h.metrics.invocations[0].numberContext.onNumberRequest({seq:1,op:3,value:42.5}).then(reply=>{resolved=reply;});
 await flush();assert.equal(resolved,null);
 assert.deepEqual(JSON.parse(h.bridge.takeFunctionNumberRequest(task)),{seq:1,op:3,value:42.5});assert.equal(h.bridge.takeFunctionNumberRequest(task),undefined);
 for(const[seq,status,value]of[[2,0,0],[1,7,0],[1,0,2],[1,1,2],[1,0,-0],[1,0,NaN]])assert.throws(()=>h.bridge.replyFunctionNumberRequest(task,seq,status,value),/differs/);
 h.bridge.replyFunctionNumberRequest(task,1,1,0);await pending;assert.deepEqual(resolved,{status:1,value:0});assert.throws(()=>h.bridge.replyFunctionNumberRequest(task,1,0,0),/differs/);
 const second=h.metrics.invocations[0].numberContext.onNumberRequest({seq:1,op:2,value:0});h.bridge.cancelFunctionTask(task);assert.deepEqual(await second,{status:3,value:0});assert.equal(h.bridge.takeFunctionNumberRequest(task),undefined);
 h.bridge.closeFunctionTasks(h.host);
});


test("Animator read/seek callback owns one exact reply and cancelled context cannot be restored",async()=>{
 const h=harness(),token=new Uint8Array(32);token[0]=4;
 const task=h.bridge.submitAnimatorFunctionTask(h.host,new Uint8Array([1]),"digest","function",new Uint8Array([1]),token);
 await h.load();await h.prepare();let ack=null;
 const pending=h.metrics.invocations[0].animatorContext.onAnimatorRequest({seq:1,op:5,value:0.75}).then(r=>{ack=r;});
 await flush();assert.equal(ack,null);assert.deepEqual(JSON.parse(h.bridge.takeFunctionAnimatorRequest(task)),{seq:1,op:5,value:0.75});assert.equal(h.bridge.takeFunctionAnimatorRequest(task),undefined);
 assert.throws(()=>h.bridge.replyFunctionAnimatorRequest(task,2,0,0),/differs/);assert.throws(()=>h.bridge.replyFunctionAnimatorRequest(task,1,0,0.75),/differs/);
 h.bridge.replyFunctionAnimatorRequest(task,1,0,0);await pending;assert.deepEqual(ack,{status:0,value:0});assert.throws(()=>h.bridge.replyFunctionAnimatorRequest(task,1,0,0),/differs/);
 const second=h.metrics.invocations[0].animatorContext.onAnimatorRequest({seq:1,op:4,value:0});h.bridge.cancelFunctionTask(task);assert.deepEqual(await second,{status:3,value:0});assert.equal(h.bridge.takeFunctionAnimatorRequest(task),undefined);h.bridge.closeFunctionTasks(h.host);
});
