// Trusted App bridge. Rust supplies the linked, initialized shared validator;
// no probe global or second validator WASM instance is consulted.
const MAX_TASKS = 8;
const MAX_WIRE = 65536;
const MAX_TYPED_WIRE=1024*1024;
const MAX_MODULE = 8 * 1024 * 1024;
const PREPARATION_MS = 10000;
const failure = (kind, message) => ({kind, code: `cell.wasm.${kind}`, message});
function normalized(error) {
  const allowed = new Set(["cancelled", "timeout", "trap", "budget", "queue_full", "unavailable", "permission", "input", "protocol", "validation", "identity_mismatch"]);
  const kind = allowed.has(error?.kind) ? error.kind : "protocol";
  const result = failure(kind, String(error?.message ?? error).slice(0, 4096));
  if (typeof error?.code === "string" && /^[a-z][a-z0-9_.-]{0,192}$/.test(error.code)) result.code = error.code;
  if (typeof error?.field === "string" && /^[a-z][a-z0-9_-]{0,63}$/.test(error.field)) result.field = error.field;
  return result;
}
function clearPreparationTimer(task) {
  if (task.timer !== null) clearTimeout(task.timer);
  task.timer = null;
}
// Notifications are hints only. In particular typed/buffer outcomes are not
// takeable until finally has retired execution and transferred resource leases.
function notifyTaskReady(task) {
  if(task.animatorHost?.pending&&!task.animatorHost.pending.notified&&typeof task.onReady==="function"){task.animatorHost.pending.notified=true;task.onReady();}
  if(task.numberHost?.pending&&!task.numberHost.pending.notified&&typeof task.onReady==="function"){task.numberHost.pending.notified=true;task.onReady();}
  if(task.hostProgress?.pending&&!task.hostProgress.pending.notified&&typeof task.onReady==="function"){task.hostProgress.pending.notified=true;task.onReady();}
  if (!task.terminal || task.running || task.readyNotified || typeof task.onReady !== "function") return;
  if (task.buffer && task.executionRelease) return;
  task.readyNotified = true;
  task.onReady();
}
export function setFunctionTaskWake(task, callback) {
  task.onReady = typeof callback === "function" ? callback : null;
  if (task.onReady) { task.readyNotified = false;if(task.hostProgress?.pending)task.hostProgress.pending.notified=false;if(task.numberHost?.pending)task.numberHost.pending.notified=false;if(task.animatorHost?.pending)task.animatorHost.pending.notified=false; notifyTaskReady(task); }
}
function finishTask(task, outcome) {
  if (task.terminal || task.host.closed) return;
  task.terminal = true;
  task.phase = "terminal";
  clearPreparationTimer(task);
  task.bytes = null; task.request = null;
  task.outcome = JSON.stringify(outcome);
  notifyTaskReady(task);
}
function failTask(task, error) {
  if(task.typed){finishTypedFailure(task,error);return;}
  if(task.buffer){finishBufferFailure(task,error);if(!task.running)settleBufferResources(task);return;}
  if (task.terminal || task.host.closed) return;
  finishTask(task, {error:normalized(error)});
  // Seal before abort: the executor's rejection cannot publish a second result.
  if(task.animatorHost?.pending){const pending=task.animatorHost.pending;task.animatorHost.pending=null;pending.resolve({status:3,value:0});}
  if(task.numberHost?.pending){const pending=task.numberHost.pending;task.numberHost.pending=null;pending.resolve({status:3,value:0});}
  if(task.hostProgress?.pending){const pending=task.hostProgress.pending;task.hostProgress.pending=null;pending.resolve(false);}
  task.controller.abort();
}
function failLoading(host, error) {
  if (host.closed || host.loadState !== "loading") return;
  host.loadState = "failed";
  host.loadError = normalized(error);
  host.factory = null;
  for (const task of host.tasks) {
    if (task.phase === "loading") failTask(task, host.loadError);
  }
}
function preparationTimeout(task) {
  if (task.terminal || task.host.closed) return;
  const error = failure("timeout", "function host loading and preparation exceeded the submission deadline");
  if (task.host.loadState === "loading") {
    // Retire this one load attempt for the whole Host. New calls get the same
    // terminal failure; a later import cannot recreate an executor/factory.
    failLoading(task.host, error);
  } else {
    failTask(task, error);
  }
}
function callOnce(task, key) {
  const callback=task[key];task[key]=null;
  if(callback)callback();
}
function detachView(value) {
  if(value?.buffer instanceof ArrayBuffer && value.buffer.byteLength)value.buffer.transfer(0);
}
function clearBufferInputs(task) {
  for(const input of task.inputs??[])if(input.bytes.byteLength)input.bytes.transfer(0);
  task.inputs=null;detachView(task.request);task.request=null;detachView(task.bytes);task.bytes=null;
}
function disposeBufferOutcome(outcome) {
  if(!outcome||outcome.disposed)return;
  if(!outcome.error){
    outcome.result.releaseBuffers();
    if(outcome.buffers.some(buffer=>buffer.bytes.byteLength!==0))throw new Error("output transport did not detach");
  }
  outcome.disposed=true;outcome.result=null;outcome.wire=null;outcome.buffers=[];
  const callback=outcome.release;outcome.release=null;if(callback)callback();
}
function settleBufferResources(task) {
  clearBufferInputs(task);callOnce(task,"executionRelease");
  if(task.outcome?.error&&task.outputRelease){
    task.outcome.release=task.outputRelease;task.outcome.disposed=false;task.outputRelease=null;
  }else if(!task.outcome)callOnce(task,"outputRelease");
  notifyTaskReady(task);
}
function finishBufferFailure(task,error) {
  if(task.terminal||task.host.closed)return;
  task.terminal=true;task.phase="terminal";clearPreparationTimer(task);
  task.outcome={error:normalized(error)};task.controller.abort();
}
function finishBufferResult(task,result) {
  if(task.terminal||task.host.closed){result.releaseBuffers();return;}
  if(result.module_digest!==task.digest||result.function_id!==task.functionId)throw failure("identity_mismatch","buffer result differs from frozen dispatch");
  const status=result.status==="ok"?0:result.status==="business_error"?1:-1;
  if(status<0)throw failure("protocol","unknown buffer status");
  const wire=JSON.stringify(result.wire);
  if(new TextEncoder().encode(wire).length>MAX_WIRE)throw failure("budget","buffer control exceeds reserved metadata");
  task.terminal=true;task.phase="terminal";clearPreparationTimer(task);
  task.outcome={status,wire,module_digest:task.digest,function_id:task.functionId,buffers:result.buffers,
    result,release:task.outputRelease,disposed:false};task.outputRelease=null;
}
function startTask(task) {
  const host = task.host;
  if (task.terminal || host.closed || task.phase !== "loading") return;
  if (performance.now() >= task.deadline) { preparationTimeout(task); return; }
  task.phase = "preparing";
  if(task.buffer||task.typed)task.running=true;
  const executor = host.executor;
  (async () => {
    try {
      const preparation = executor.prepare(task.bytes, task.digest, {signal:task.controller.signal});
      if(task.buffer)detachView(task.bytes);
      task.bytes = null;
      const handle = await preparation;
      if (task.terminal || host.closed) return;
      // The App deadline starts at submit, not after script loading. It remains
      // in force through preparation, independently of M2's own 10s ceiling.
      if (performance.now() >= task.deadline) { preparationTimeout(task); return; }
      clearPreparationTimer(task);
      task.phase = "invoking";
      const promise = task.animatorHost ? executor.invokeAnimator(handle,task.functionId,task.request,{signal:task.controller.signal,hostContext:{token:task.animatorHost.token,onAnimatorRequest:request=>new Promise(resolve=>{
        if(task.terminal||host.closed||task.animatorHost.pending){resolve({status:3,value:0});return;}
        task.animatorHost.pending={request:Object.freeze({...request}),resolve,taken:false,notified:false};notifyTaskReady(task);
      })}}) : task.numberHost ? executor.invokePublicNumber(handle,task.functionId,task.request,{signal:task.controller.signal,hostContext:{token:task.numberHost.token,onNumberRequest:request=>new Promise(resolve=>{
        if(task.terminal||host.closed||task.numberHost.pending){resolve({status:3,value:0});return;}
        task.numberHost.pending={request:Object.freeze({...request}),resolve,taken:false,notified:false};notifyTaskReady(task);
      })}}) : task.hostProgress ? executor.invokeHost(handle,task.functionId,task.request,{signal:task.controller.signal,hostContext:{token:task.hostProgress.token,onProgress:progress=>new Promise(resolve=>{
        if(task.terminal||host.closed||task.hostProgress.pending){resolve(false);return;}
        task.hostProgress.pending={progress:Object.freeze({...progress}),resolve,taken:false,notified:false};notifyTaskReady(task);
      })}}) : task.buffer ? executor.invokeBuffer(handle,task.functionId,task.request,task.inputs,
        {signal:task.controller.signal,outputCapacity:task.outputCapacity}) :
        (task.typed ? executor.invokeTyped(handle, task.functionId, task.request, {signal:task.controller.signal}) : executor.invoke(handle, task.functionId, task.request, {signal:task.controller.signal}));
      if(task.buffer)clearBufferInputs(task);
      task.request = null;
      const result = await promise;
      if(task.typed){finishTypedResult(task,result);return;}
      if(task.buffer){
        try{finishBufferResult(task,result);}catch(error){result.releaseBuffers();throw error;}
        return;
      }
      if (task.terminal || host.closed) return;
      if (result.module_digest !== task.digest || result.function_id !== task.functionId) throw failure("identity_mismatch", "result identity differs from frozen dispatch");
      const status = result.status === "ok" ? 0 : result.status === "business_error" ? 1 : -1;
      if (status < 0) throw failure("protocol", "unknown terminal status");
      const wire = JSON.stringify(result.wire);
      if (new TextEncoder().encode(wire).length > MAX_WIRE) throw failure("budget", "retained response exceeds Wire budget");
      finishTask(task, {status, wire});
    } catch (error) {
      failTask(task, error);
    } finally {
      if(task.buffer){task.running=false;settleBufferResources(task);}
      if(task.typed){task.running=false;if(task.cancelled||host.closed){disposeTypedOutcome(task.outcome);task.outcome=null;callOnce(task,"callRelease");}}
      task.bytes = null; task.request = null;
      notifyTaskReady(task);
    }
  })();
}
export function createFunctionTasks(factory) {
  const url = new URL("cell-function-wasm/runner.js", document.baseURI);
  if (url.origin !== location.origin || !["http:", "https:"].includes(url.protocol)) throw new Error("function host scripts require the current HTTP(S) origin");
  const host = {closed:false, tasks:new Set(), executor:null, factory, loading:null, loadState:"loading", loadError:null};
  // Exactly one import continuation per Host. Tasks waiting for loading live
  // only in the bounded Set, rather than attaching uncancellable Promise races
  // or one await closure per submission to an indefinitely pending import.
  // Browser module imports themselves cannot be preempted. Timeout/close reject
  // late acceptance and release App payloads; they do not claim network abort.
  host.loading = import(url.href).then(({WasmTaskExecutor}) => {
    if (host.closed || host.loadState !== "loading") return;
    for (const task of host.tasks) {
      if (!task.terminal && performance.now() >= task.deadline) {
        preparationTimeout(task);
        return;
      }
    }
    const validator = {WebValidatedModule: class {
      constructor(bytes, digest) { return host.factory(bytes, digest); }
    }};
    host.executor = new WasmTaskExecutor({validator});
    host.loadState = "ready";
    for (const task of host.tasks) startTask(task);
  }).catch(error => failLoading(host, error));
  return host;
}
export function submitFunctionTask(host, bytes, digest, functionId, request,hostToken=null,numberToken=null,animatorToken=null) {
  if (host.closed) throw new Error("function host is closed");
  if (host.tasks.size >= MAX_TASKS || bytes.length > MAX_MODULE || request.length > MAX_WIRE) throw new Error("function host admission budget exceeded");
  const task = {host, controller:new AbortController(), terminal:false, outcome:null, bytes, request,
    digest, functionId, animatorHost:animatorToken===null?null:{token:animatorToken,pending:null},numberHost:numberToken===null?null:{token:numberToken,pending:null}, hostProgress:hostToken===null?null:{token:hostToken,pending:null},phase:"loading", deadline:performance.now()+PREPARATION_MS, timer:null};
  host.tasks.add(task);
  if (host.loadState === "failed") {
    failTask(task, host.loadError);
  } else {
    task.timer = setTimeout(() => preparationTimeout(task), Math.max(0, task.deadline-performance.now()));
    if (host.loadState === "ready") startTask(task);
  }
  return task;
}
export function takeFunctionTask(task) {
  if (!task.terminal || task.outcome === null) return undefined;
  const outcome = task.outcome;
  task.outcome = null;
  // Retain the App slot until Rust takes the terminal outcome; a timeout never
  // permits an unbounded collection of completed-but-unconsumed JS results.
  task.host.tasks.delete(task);
  return outcome;
}
export function cancelFunctionTask(task) {
  if(task.animatorHost?.pending){const pending=task.animatorHost.pending;task.animatorHost.pending=null;pending.resolve({status:3,value:0});}
  if(task.numberHost?.pending){const pending=task.numberHost.pending;task.numberHost.pending=null;pending.resolve({status:3,value:0});}
  if(task.hostProgress?.pending){const pending=task.hostProgress.pending;task.hostProgress.pending=null;pending.resolve(false);}
  if(task.typed){task.cancelled=true;task.terminal=true;task.phase="terminal";clearPreparationTimer(task);task.controller.abort();task.bytes=null;task.request=null;if(!task.running){disposeTypedOutcome(task.outcome);task.outcome=null;callOnce(task,"callRelease");}task.host.tasks.delete(task);notifyTaskReady(task);return;}
  if(task.buffer){
    task.terminal=true;task.phase="terminal";clearPreparationTimer(task);
    task.controller.abort();
    if(task.outcome)disposeBufferOutcome(task.outcome);
    task.outcome=null;clearBufferInputs(task);
    if(!task.running)settleBufferResources(task);
    task.host.tasks.delete(task);notifyTaskReady(task);return;
  }
  task.terminal = true; task.phase = "terminal";
  clearPreparationTimer(task);
  task.outcome = null; task.bytes = null; task.request = null;
  task.controller.abort();
  task.host.tasks.delete(task);
  notifyTaskReady(task);
}
export function closeFunctionTasks(host) {
  if (host.closed) return;
  host.closed = true;
  for (const task of Array.from(host.tasks)) cancelFunctionTask(task);
  host.executor?.close();
  host.executor = null; host.factory = null;
}

export function submitBufferFunctionTask(host,bytes,digest,functionId,request,inputs,outputCapacity,executionRelease,outputRelease) {
  if(host.closed)throw new Error("function host is closed");
  if(host.tasks.size>=MAX_TASKS||bytes.length>MAX_MODULE||request.length>MAX_WIRE||!Array.isArray(inputs)||inputs.length>256||
    !Number.isSafeInteger(outputCapacity)||outputCapacity<0||outputCapacity>16777216||typeof executionRelease!=="function"||typeof outputRelease!=="function")
    throw new Error("buffer App admission budget or resources invalid");
  const task={host,controller:new AbortController(),terminal:false,outcome:null,bytes,request,inputs,
    digest,functionId,outputCapacity,executionRelease,outputRelease,buffer:true,running:false,
    phase:"loading",deadline:performance.now()+PREPARATION_MS,timer:null};
  host.tasks.add(task);
  if(host.loadState==="failed")failTask(task,host.loadError);
  else{task.timer=setTimeout(()=>preparationTimeout(task),Math.max(0,task.deadline-performance.now()));
    if(host.loadState==="ready")startTask(task);}
  return task;
}
export function takeBufferFunctionTask(task) {
  if(!task.terminal||task.running||task.outcome===null)return undefined;
  const outcome=task.outcome;task.outcome=null;task.host.tasks.delete(task);return outcome;
}
export function bufferFunctionResultMetadata(outcome) {
  if(outcome.error)return JSON.stringify({error:outcome.error});
  return JSON.stringify({status:outcome.status,wire:outcome.wire,module_digest:outcome.module_digest,
    function_id:outcome.function_id,buffers:outcome.buffers.map(buffer=>({slot:buffer.slot,length:buffer.length,capacity:buffer.bytes.byteLength}))});
}
export function bufferFunctionResultView(outcome,slot) {
  if(outcome.disposed)throw new Error("buffer transport already disposed");
  const buffer=outcome.buffers.find(buffer=>buffer.slot===slot);
  if(!buffer)throw new Error("missing output buffer slot");
  return new Uint8Array(buffer.bytes,0,buffer.length);
}
export function disposeBufferFunctionResult(outcome) {disposeBufferOutcome(outcome);}
export function discardBufferSubmission(bytes,request,inputs) {
  detachView(bytes);detachView(request);
  for(const input of inputs)if(input.bytes.byteLength)input.bytes.transfer(0);
}

function disposeTypedOutcome(outcome){if(!outcome||outcome.disposed)return;outcome.disposed=true;outcome.wire=null;const release=outcome.release;outcome.release=null;if(release)release();}
function finishTypedFailure(task,error){
 if(task.terminal||task.host.closed)return;task.terminal=true;task.phase="terminal";clearPreparationTimer(task);
 task.outcome={error:normalized(error),release:task.callRelease,disposed:false};task.callRelease=null;task.controller.abort();task.bytes=null;task.request=null;notifyTaskReady(task);
}
function finishTypedResult(task,result){
 if(task.terminal||task.host.closed)return;
 if(result.module_digest!==task.digest||result.function_id!==task.functionId)throw failure("identity_mismatch","typed result differs from frozen dispatch");
 const status=result.status==="ok"?0:result.status==="business_error"?1:-1;if(status<0)throw failure("protocol","unknown typed status");
 const wire=JSON.stringify(result.wire);if(new TextEncoder().encode(wire).length>MAX_TYPED_WIRE)throw failure("budget","typed response exceeds reserved Wire");
 task.terminal=true;task.phase="terminal";clearPreparationTimer(task);task.outcome={status,wire,module_digest:task.digest,function_id:task.functionId,release:task.callRelease,disposed:false};task.callRelease=null;
}
export function submitTypedFunctionTask(host,bytes,digest,functionId,request,callRelease){
 if(host.closed||host.tasks.size>=MAX_TASKS||bytes.length>MAX_MODULE||request.length>MAX_TYPED_WIRE||typeof callRelease!=="function")throw new Error("typed App admission budget or lease invalid");
 const task={host,controller:new AbortController(),terminal:false,outcome:null,bytes,request,digest,functionId,callRelease,typed:true,running:false,cancelled:false,phase:"loading",deadline:performance.now()+PREPARATION_MS,timer:null};host.tasks.add(task);
 if(host.loadState==="failed")failTask(task,host.loadError);else{task.timer=setTimeout(()=>preparationTimeout(task),Math.max(0,task.deadline-performance.now()));if(host.loadState==="ready")startTask(task);}return task;
}
export function takeTypedFunctionTask(task){if(!task.terminal||task.running||task.outcome===null)return undefined;const outcome=task.outcome;task.outcome=null;task.host.tasks.delete(task);return outcome;}
export function typedFunctionResultMetadata(outcome){if(outcome.disposed)throw new Error("typed result disposed");return JSON.stringify(outcome.error?{error:outcome.error}:{status:outcome.status,wire:outcome.wire,module_digest:outcome.module_digest,function_id:outcome.function_id});}
export function disposeTypedFunctionResult(outcome){disposeTypedOutcome(outcome);}

export function submitHostFunctionTask(host,bytes,digest,functionId,request,token){
 if(!(token instanceof Uint8Array)||token.length!==32||token.every(b=>b===0))throw new Error("Host context requires parent token32");
 return submitFunctionTask(host,bytes,digest,functionId,request,token.slice());
}
export function takeFunctionHostRequest(task){
 const p=task.hostProgress?.pending;if(!p||p.taken||task.terminal||task.host.closed)return undefined;
 p.taken=true;return JSON.stringify(p.progress);
}
export function replyFunctionHostRequest(task,seq,accepted){
 const p=task.hostProgress?.pending;
 if(!p||!p.taken||p.progress.seq!==seq||typeof accepted!=="boolean"||task.terminal||task.host.closed)throw new Error("Host acknowledgement differs from current pending exchange");
 task.hostProgress.pending=null;p.resolve(accepted);
}

export function submitPublicNumberFunctionTask(host,bytes,digest,functionId,request,token){
 if(!(token instanceof Uint8Array)||token.length!==32||token.every(b=>b===0))throw new Error("public Number context requires parent token32");
 return submitFunctionTask(host,bytes,digest,functionId,request,null,token.slice());
}
export function takeFunctionNumberRequest(task){const p=task.numberHost?.pending;if(!p||p.taken||task.terminal||task.host.closed)return undefined;p.taken=true;return JSON.stringify(p.request);}
export function replyFunctionNumberRequest(task,seq,status,value){
 const p=task.numberHost?.pending;
 if(!p||!p.taken||p.request.seq!==seq||!Number.isInteger(status)||status<0||status>6||!Number.isFinite(value)||Object.is(value,-0)||(status!==0||p.request.op===3)&&value!==0||task.terminal||task.host.closed)throw new Error("public Number acknowledgement differs from pending request");
 task.numberHost.pending=null;p.resolve({status,value});
}

export function submitAnimatorFunctionTask(host,bytes,digest,functionId,request,token){
 if(!(token instanceof Uint8Array)||token.length!==32||token.every(b=>b===0))throw new Error("Animator context requires parent token32");
 return submitFunctionTask(host,bytes,digest,functionId,request,null,null,token.slice());
}
export function takeFunctionAnimatorRequest(task){const p=task.animatorHost?.pending;if(!p||p.taken||task.terminal||task.host.closed)return undefined;p.taken=true;return JSON.stringify(p.request);}
export function replyFunctionAnimatorRequest(task,seq,status,value){
 const p=task.animatorHost?.pending;
 if(!p||!p.taken||p.request.seq!==seq||!Number.isInteger(status)||status<0||status>6||!Number.isFinite(value)||Object.is(value,-0)||(status!==0||p.request.op===5)&&value!==0||task.terminal||task.host.closed)throw new Error("Animator acknowledgement differs from pending request");
 task.animatorHost.pending=null;p.resolve({status,value});
}
