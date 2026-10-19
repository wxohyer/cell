// Compose the production App bridge with the production executor. Only the
// linked Rust factory and Worker transport are controlled; unlike isolated
// lifecycle tests, this catches a missing API between those two JS layers.
import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs/promises";
import {WasmTaskExecutor} from "../../../blueprint_function_wasm/web/runner.js";

const source=await fs.readFile(new URL("../../../player/web/function-tasks.js",import.meta.url),"utf8");
const instantiate=new Function("load","document","location",source.replace("import(url.href)","load(url.href)").replace(/^export /gm,"")+"\nreturn {createFunctionTasks,submitHostFunctionTask,setFunctionTaskWake,takeFunctionHostRequest,replyFunctionHostRequest,takeFunctionTask,closeFunctionTasks};");
const digest=`sha256:${"a".repeat(64)}`,bytes=new Uint8Array([0,97,115,109,1,0,0,0]);
const request=new TextEncoder().encode(JSON.stringify({wire_version:1,inputs:{},parameters:{}}));
const flush=async()=>{for(let i=0;i<24;i++)await Promise.resolve();};
class Session {
 constructor(token){this.token=token.slice();this.pending=false;}
 accept_request(bytes){assert.deepEqual(bytes.slice(0,32),this.token);assert.equal(this.pending,false);this.pending=true;return JSON.stringify({seq:1,completed:"1",total:"1"});}
 reply(accepted){assert.equal(this.pending,true);assert.equal(accepted,true);this.pending=false;return new Uint8Array(16);}
 free(){this.freed=true;}
}
class LinkedModule {
 constructor(){this.sessions=[];}
 descriptor_json(){return JSON.stringify({module_digest:digest,section:{profile:"cell.host.task.v1"}});}
 validate_host_request(id){assert.equal(id,"sum");return 0;}
 host_session(id,token){assert.equal(id,"sum");const session=new Session(token);this.sessions.push(session);return session;}
 validate_host_response(_id,status,bytes){assert.equal(status,0);return new TextDecoder().decode(bytes);}
 free(){}
}
class Worker {
 static workers=[];
 constructor(){Worker.workers.push(this);}
 emit(data){this.onmessage({data:{id:this.id,...data}});}
 postMessage(message){this.id=message.id;this.message=message;if(message.type==="prepare")queueMicrotask(()=>this.emit({type:"compiled",module:new WebAssembly.Module(bytes),compile_ms:0}));}
 terminate(){this.terminated=true;}
}
function setup(t){
 const old=globalThis.Worker;globalThis.Worker=Worker;Worker.workers=[];t.after(()=>{globalThis.Worker=old;});
 const bridge=instantiate(async()=>({WasmTaskExecutor}),{baseURI:"https://cell.test/"},{origin:"https://cell.test"});
 const linked=new LinkedModule(),host=bridge.createFunctionTasks(()=>linked);t.after(()=>bridge.closeFunctionTasks(host));
 return {bridge,linked,host};
}
test("App linked-module factory alone supports Host progress and one original completion",async t=>{
 const {bridge,linked,host}=setup(t);let wakes=0;
 const task=bridge.submitHostFunctionTask(host,bytes,digest,"sum",request,new Uint8Array(32).fill(8));
 bridge.setFunctionTaskWake(task,()=>wakes++);await flush();
 assert.equal(task.terminal,false,task.outcome);assert.equal(linked.sessions.length,1);
 const worker=Worker.workers.at(-1);worker.started=performance.timeOrigin+performance.now();worker.emit({type:"ready"});worker.emit({type:"started",started:worker.started});
 const progress=new Uint8Array(56);progress.fill(8,0,32);worker.emit({type:"host_request",request:progress.buffer});await flush();
 assert.equal(wakes,1);assert.deepEqual(JSON.parse(bridge.takeFunctionHostRequest(task)),{seq:1,completed:"1",total:"1"});
 assert.equal(bridge.takeFunctionTask(task),undefined);bridge.replyFunctionHostRequest(task,1,true);await flush();
 assert.equal(worker.message.type,"host_reply");
 worker.emit({type:"result",status:0,response:new TextEncoder().encode('{"wire_version":1,"outputs":{}}').buffer,started:worker.started,finished:performance.timeOrigin+performance.now(),metrics:{}});await flush();
 assert.equal(wakes,2);const outcome=JSON.parse(bridge.takeFunctionTask(task));assert.equal(outcome.status,0,JSON.stringify(outcome));assert.equal(bridge.takeFunctionTask(task),undefined);
 assert.equal(worker.terminated,true);assert.equal(linked.sessions[0].freed,true);
});
test("App Host bridge rejects a foreign token before any parent progress callback",async t=>{
 const {bridge,host}=setup(t);let wakes=0;
 const task=bridge.submitHostFunctionTask(host,bytes,digest,"sum",request,new Uint8Array(32).fill(8));bridge.setFunctionTaskWake(task,()=>wakes++);await flush();
 assert.equal(task.terminal,false,task.outcome);
 const worker=Worker.workers.at(-1);worker.started=performance.timeOrigin+performance.now();worker.emit({type:"ready"});worker.emit({type:"started",started:worker.started});
 const progress=new Uint8Array(56);progress.fill(9,0,32);worker.emit({type:"host_request",request:progress.buffer});await flush();
 assert.equal(bridge.takeFunctionHostRequest(task),undefined);assert.equal(JSON.parse(bridge.takeFunctionTask(task)).error.kind,"protocol");assert.equal(wakes,1);assert.equal(worker.terminated,true);
});
