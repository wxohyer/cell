import {ANIMATOR_TASK_PROFILE,animatorRequest,validateAnimatorReply} from "./animator-task.js";
import {PUBLIC_NUMBER_TASK_PROFILE, numberRequest, validateNumberReply} from "./number-task.js";
// ABI host checks with controlled memory/function doubles. These do not replace
// the same-byte Rust WASM execution cases in the actual browser probe page.
import test from "node:test";
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import vm from "node:vm";
import {BUFFER_TASK_LIMITS} from "./runner.js";
import {HOST_TASK_PROFILE, HOST_TASK_LIMITS, progress, validateReply} from "./host-task.js";

const hostApiBindings={HOST_TASK_PROFILE,HOST_TASK_LIMITS,progress,validateReply,PUBLIC_NUMBER_TASK_PROFILE,numberRequest,validateNumberReply,ANIMATOR_TASK_PROFILE,animatorRequest,validateAnimatorReply};
const source = (await readFile(new URL("./worker.js", import.meta.url), "utf8")).replace(/^import .*\n/gm, "");
const module = new WebAssembly.Module(new Uint8Array([0, 97, 115, 109, 1, 0, 0, 0]));
const reply = new TextEncoder().encode('{"wire_version":1,"outputs":{}}');

async function run({ version = 1, allocation, invocation, grow = false, hostMemoryFailure = false, autoGo = true, profile } = {}) {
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
  const realm = vm.createContext({...hostApiBindings, self, performance, ArrayBuffer, Uint8Array, DataView, RangeError, ANIMATOR_TASK_PROFILE,animatorRequest,validateAnimatorReply, PUBLIC_NUMBER_TASK_PROFILE, numberRequest, validateNumberReply, HOST_TASK_PROFILE, HOST_TASK_LIMITS, progress, validateReply,
    WebAssembly: { ...WebAssembly, Module: WebAssembly.Module, Memory: WebAssembly.Memory,
      RuntimeError: WebAssembly.RuntimeError, CompileError: WebAssembly.CompileError,
      Instance: class { constructor() { this.exports = exports; } },
    },
  });
  vm.runInContext(source, realm, { filename: "worker.js" });
  await self.onmessage({ data: { id: 1, type: "invoke", module, entry_key: 0, profile,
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
  const realm = vm.createContext({...hostApiBindings, self, performance, ArrayBuffer, Uint8Array, DataView, RangeError, ANIMATOR_TASK_PROFILE,animatorRequest,validateAnimatorReply, PUBLIC_NUMBER_TASK_PROFILE, numberRequest, validateNumberReply, HOST_TASK_PROFILE, HOST_TASK_LIMITS, progress, validateReply, WebAssembly });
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

async function runBuffer(body, input = new Uint8Array([1,2,3]), outputCapacity=BUFFER_TASK_LIMITS.outputBytes) {
  const memory = new WebAssembly.Memory({initial:1, maximum:512});
  const messages = [];
  const self = {postMessage: message => messages.push(message)};
  const realm = vm.createContext({...hostApiBindings,self,performance,ArrayBuffer,Uint8Array,DataView,TextDecoder,RangeError,ANIMATOR_TASK_PROFILE,animatorRequest,validateAnimatorReply, PUBLIC_NUMBER_TASK_PROFILE, numberRequest, validateNumberReply, HOST_TASK_PROFILE,HOST_TASK_LIMITS,progress,validateReply,
    WebAssembly:{...WebAssembly,Module:WebAssembly.Module,Memory:WebAssembly.Memory,
      RuntimeError:WebAssembly.RuntimeError,CompileError:WebAssembly.CompileError,
      Instance:class {constructor(_module,imports) {this.exports={memory,cell_buffer_abi_version:()=>1,
        cell_buffer_invoke:()=>body(imports['cell.buffer.v1'],memory)};}}}});
  vm.runInContext(source,realm,{filename:'worker.js'});
  await self.onmessage({data:{id:1,type:'invoke',profile:'cell.buffer.v1',module,entry_key:0,
    request:new TextEncoder().encode('{"wire_version":1,"inputs":{"input":{"kind":"bytes","slot":1,"length":3}},"parameters":{}}').buffer,
    inputs:[{slot:1,bytes:input.buffer}],output_capacity:outputCapacity}});
  if(messages.at(-1)?.type==='ready') await self.onmessage({data:{type:'go',id:1}});
  return messages;
}
function completeBuffer(host,memory,value={kind:'bytes',slot:1,length:3}) {
  const response=new TextEncoder().encode(JSON.stringify({wire_version:1,outputs:{output:value}}));
  new Uint8Array(memory.buffer).set(response,1024);
  return host.complete(0,1024,response.length);
}
test('buffer imports refresh memory after growth and transfer a sealed owned output',async()=>{
  const messages=await runBuffer((host,memory)=>{
    assert.equal(host.input_len(1),3);
    memory.grow(1);
    assert.equal(host.input_read(1,0,128,3),3);
    const slot=host.output_create(8);
    assert.equal(host.output_write(slot,128,3),0);
    assert.equal(host.output_seal(slot),0);
    assert.equal(completeBuffer(host,memory),0);
    return 0;
  });
  assert.deepEqual(messages.map(m=>m.type),['ready','started','result']);
  const output=messages.at(-1).buffers[0];
  assert.equal(output.bytes.byteLength,8);assert.equal(output.length,3);
  assert.deepEqual(new Uint8Array(output.bytes).slice(0,3),new Uint8Array([1,2,3]));
});
test('input slot cannot become an output without owned creation and seal',async()=>{
  for(const mode of ['missing','unsealed','wrong_length']) {
    const messages=await runBuffer((host,memory)=>{
      if(mode!=='missing') {host.output_create(3);host.output_write(1,128,3);}
      if(mode==='wrong_length')host.output_seal(1);
      completeBuffer(host,memory,{kind:'bytes',slot:1,length:mode==='wrong_length'?2:3});return 0;
    });
    assert.equal(messages.at(-1).type,'host_error');
    assert.ok(messages.every(m=>m.type!=='result'));
  }
});
test('buffer pointer, call count, capacity, duplicate complete and postseal mutation reject atomically',async()=>{
  const bad=[
    (h)=>h.input_read(1,0,-1,1),
    (h)=>h.input_read(1,3,128,1),
    (h)=>h.output_create(8388609),
    (h)=>{h.output_create(1);h.output_seal(1);return h.output_write(1,128,1);},
    (h,m)=>{completeBuffer(h,m);return completeBuffer(h,m);},
    (h)=>{for(let i=0;i<4097;i++)h.input_len(1);},
    (h)=>h.input_read(1,0,128,65537),
  ];
  for(const fn of bad){const messages=await runBuffer((h,m)=>{fn(h,m);return 0;});
    assert.equal(messages.at(-1).type,'host_error');assert.ok(messages.every(m=>m.type!=='result'));}
});
test('empty buffer and zero-length IO accept with null pointer, while unknown slots reject',async()=>{
  const messages=await runBuffer((h,m)=>{
    const slot=h.output_create(0);assert.equal(h.output_write(slot,0,0),0);
    h.output_seal(slot);completeBuffer(h,m,{kind:'bytes',slot,length:0});return 0;
  });
  assert.equal(messages.at(-1).type,'result');assert.equal(messages.at(-1).buffers[0].length,0);
  const rejected=await runBuffer((h)=>{h.input_len(0);return 0;});
  assert.equal(rejected.at(-1).type,'host_error');
});

test('Worker buffer limits exactly match the SDK-checked supervisor limits',()=>{
  const realm=vm.createContext({...hostApiBindings,self:{},performance});vm.runInContext(source,realm);
  const limits=JSON.parse(vm.runInContext('JSON.stringify(BUFFER_LIMITS)',realm));
  assert.deepEqual(limits,BUFFER_TASK_LIMITS);
});

test('per-call output capacity accepts exact capacity and zero, rejects before overcapacity allocation',async()=>{
  const exact=await runBuffer((h,m)=>{const slot=h.output_create(3);h.input_read(1,0,128,3);
    h.output_write(slot,128,3);h.output_seal(slot);completeBuffer(h,m);return 0;},undefined,3);
  assert.equal(exact.at(-1).type,'result');assert.equal(exact.at(-1).metrics.output_capacity_bytes,3);
  const zero=await runBuffer((h,m)=>{const slot=h.output_create(0);h.output_seal(slot);
    completeBuffer(h,m,{kind:'bytes',slot,length:0});return 0;},undefined,0);
  assert.equal(zero.at(-1).type,'result');assert.equal(zero.at(-1).buffers[0].bytes.byteLength,0);
  for(const cap of [0,2]) {
    const refused=await runBuffer(h=>{assert.equal(h.output_create(3),-1);return 2;},undefined,cap);
    assert.equal(refused.at(-1).kind,'budget');assert.ok(refused.every(m=>m.type!=='result'));
  }
  const two=await runBuffer(h=>{assert.equal(h.output_create(8388608),1);
    assert.equal(h.output_create(8388608),-1);return 2;},undefined,8388608);
  assert.equal(two.at(-1).kind,'budget');assert.ok(two.every(m=>m.type!=='result'));
});

test("typed data Worker has explicit 1 MiB response ceiling and keeps scalar ceiling",async()=>{
 for(const [profile,length,accepted] of [["cell.typed.v1",70000,true],["cell.scalar.v1",70000,false],["cell.typed.v1",1048577,false]]){
  const {messages}=await run({profile,invocation:(memory,descriptor)=>{memory.grow(20);const view=new DataView(memory.buffer);view.setUint32(descriptor,1024,true);view.setUint32(descriptor+4,length,true);return 0;}});
  assert.equal(messages.at(-1).type,accepted?"result":"host_error");if(!accepted)assert.equal(messages.at(-1).kind,"budget");
 }
 const {messages}=await run({profile:"unknown"});assert.equal(messages.at(-1).type,"host_error");
});

async function hostWorker({badSequence=false,deny=false}={}){
 const memory=new WebAssembly.Memory({initial:1,maximum:512}),messages=[];let allocations=0,steps=0;
 const exports={memory,cell_abi_version:()=>1,cell_alloc:()=>[128,512,768][allocations++],
  cell_host_step:(_entry,_input,_len,_reply,_replyLen,desc)=>{
   steps++;const view=new DataView(memory.buffer);
   if(steps===1){view.setUint32(1024,badSequence?2:1,true);view.setUint32(1028,1,true);view.setBigUint64(1032,1n,true);view.setBigUint64(1040,1n,true);view.setUint32(desc,1024,true);view.setUint32(desc+4,24,true);return 2;}
   new Uint8Array(memory.buffer).set(reply,2048);view.setUint32(desc,2048,true);view.setUint32(desc+4,reply.byteLength,true);return 0;
  }};
 const self={postMessage:value=>messages.push(value)};
 const realm=vm.createContext({...hostApiBindings,self,performance,ArrayBuffer,Uint8Array,DataView,RangeError,ANIMATOR_TASK_PROFILE,animatorRequest,validateAnimatorReply, PUBLIC_NUMBER_TASK_PROFILE, numberRequest, validateNumberReply, HOST_TASK_PROFILE,HOST_TASK_LIMITS,progress,validateReply,
  WebAssembly:{...WebAssembly,Module:WebAssembly.Module,Memory:WebAssembly.Memory,RuntimeError:WebAssembly.RuntimeError,CompileError:WebAssembly.CompileError,Instance:class{constructor(){this.exports=exports;}}}});
 vm.runInContext(source,realm,{filename:"worker.js"});
 await self.onmessage({data:{type:"invoke",id:1,module,entry_key:0,profile:HOST_TASK_PROFILE,request:new TextEncoder().encode('{}').buffer,host_context:new Uint8Array(32).fill(8).buffer}});
 assert.equal(steps,0);await self.onmessage({data:{type:"go",id:1}});
 if(messages.at(-1)?.type==="host_request"){
  assert.equal(steps,1);const wire=new Uint8Array(16),view=new DataView(wire.buffer);view.setUint32(0,1,true);view.setUint32(4,deny?1:0,true);view.setBigUint64(8,1n,true);
  await self.onmessage({data:{type:"host_reply",id:1,reply:wire.buffer}});
 }
 return{messages,steps};
}
test("cooperative Host Worker yields without blocking and resumes the same real state only after ACK",async()=>{
 const{messages,steps}=await hostWorker();assert.deepEqual(messages.map(value=>value.type),["ready","started","host_request","result"]);assert.equal(steps,2);assert.equal(messages[2].request.byteLength,56);
});
test("Host Worker rejects counter sequence and denial before another guest step",async()=>{
 for(const options of[{badSequence:true},{deny:true}]){const{messages,steps}=await hostWorker(options);assert.equal(messages.at(-1).type,"host_error");assert.equal(steps,1);assert.ok(messages.every(value=>value.type!=="result"));}
});

async function numberWorker({op=2,repeat=false,status=0}={}){
 const memory=new WebAssembly.Memory({initial:1,maximum:512}),messages=[];let allocations=0,steps=0,observedStatus=null;
 const exports={memory,cell_abi_version:()=>1,cell_alloc:()=>[128,512,768][allocations++],cell_host_step:(_entry,_input,_len,replyPtr,_replyLen,desc)=>{
 steps++;const view=new DataView(memory.buffer);
 if(steps===1||repeat){view.setUint32(1024,1,true);view.setUint32(1028,op,true);view.setFloat64(1032,op===2?0:0.75,true);view.setBigUint64(1040,0n,true);view.setUint32(desc,1024,true);view.setUint32(desc+4,24,true);return 2;}
 observedStatus=view.getUint32(replyPtr+4,true);new Uint8Array(memory.buffer).set(reply,2048);view.setUint32(desc,2048,true);view.setUint32(desc+4,reply.byteLength,true);return 0;
 }};
 const self={postMessage:value=>messages.push(value)};
 const realm=vm.createContext({...hostApiBindings,self,performance,ArrayBuffer,Uint8Array,DataView,RangeError,ANIMATOR_TASK_PROFILE,animatorRequest,validateAnimatorReply, PUBLIC_NUMBER_TASK_PROFILE,numberRequest,validateNumberReply,HOST_TASK_PROFILE,HOST_TASK_LIMITS,progress,validateReply,WebAssembly:{...WebAssembly,Module:WebAssembly.Module,Memory:WebAssembly.Memory,RuntimeError:WebAssembly.RuntimeError,CompileError:WebAssembly.CompileError,Instance:class{constructor(){this.exports=exports;}}}});
 vm.runInContext(source,realm,{filename:"worker.js"});await self.onmessage({data:{type:"invoke",id:1,module,entry_key:0,profile:PUBLIC_NUMBER_TASK_PROFILE,number_op:2,request:new TextEncoder().encode('{}').buffer,host_context:new Uint8Array(32).fill(8).buffer}});await self.onmessage({data:{type:"go",id:1}});
 if(messages.at(-1)?.type==="number_request"){const bytes=new Uint8Array(16),view=new DataView(bytes.buffer);view.setUint32(0,1,true);view.setUint32(4,status,true);view.setFloat64(8,status===0?42.25:0,true);await self.onmessage({data:{type:"host_reply",id:1,reply:bytes.buffer}});}
 return{messages,steps,observedStatus};
}
test("Number Worker retains instance and passes typed failure to real SDK step before terminal",async()=>{for(const status of[0,1,2,3,4,5,6]){const{messages,steps,observedStatus}=await numberWorker({status});assert.deepEqual(messages.map(value=>value.type),["ready","started","number_request","result"]);assert.equal(steps,2);assert.equal(observedStatus,status);}});
test("Number Worker rejects a second operation and an operation outside its frozen spec",async()=>{for(const options of[{op:3},{repeat:true}]){const{messages}=await numberWorker(options);assert.equal(messages.at(-1).type,"host_error");assert.equal(messages.filter(value=>value.type==="number_request").length,options.repeat?1:0);}});

async function animatorWorker({op=4,repeat=false,status=0}={}){
 const memory=new WebAssembly.Memory({initial:1,maximum:512}),messages=[];let allocations=0,steps=0,observedStatus=null;
 const exports={memory,cell_abi_version:()=>1,cell_alloc:()=>[128,512,768][allocations++],cell_host_step:(_entry,_input,_len,replyPtr,_replyLen,desc)=>{
 steps++;const view=new DataView(memory.buffer);
 if(steps===1||repeat){view.setUint32(1024,1,true);view.setUint32(1028,op,true);view.setFloat64(1032,op===4?0:0.75,true);view.setBigUint64(1040,0n,true);view.setUint32(desc,1024,true);view.setUint32(desc+4,24,true);return 2;}
 observedStatus=view.getUint32(replyPtr+4,true);new Uint8Array(memory.buffer).set(reply,2048);view.setUint32(desc,2048,true);view.setUint32(desc+4,reply.byteLength,true);return 0;
 }};
 const self={postMessage:value=>messages.push(value)};
 const realm=vm.createContext({...hostApiBindings,self,performance,ArrayBuffer,Uint8Array,DataView,RangeError,ANIMATOR_TASK_PROFILE,animatorRequest,validateAnimatorReply, ANIMATOR_TASK_PROFILE,numberRequest,validateNumberReply,HOST_TASK_PROFILE,HOST_TASK_LIMITS,progress,validateReply,WebAssembly:{...WebAssembly,Module:WebAssembly.Module,Memory:WebAssembly.Memory,RuntimeError:WebAssembly.RuntimeError,CompileError:WebAssembly.CompileError,Instance:class{constructor(){this.exports=exports;}}}});
 vm.runInContext(source,realm,{filename:"worker.js"});await self.onmessage({data:{type:"invoke",id:1,module,entry_key:0,profile:ANIMATOR_TASK_PROFILE,animator_op:4,request:new TextEncoder().encode('{}').buffer,host_context:new Uint8Array(32).fill(8).buffer}});await self.onmessage({data:{type:"go",id:1}});
 if(messages.at(-1)?.type==="animator_request"){const bytes=new Uint8Array(16),view=new DataView(bytes.buffer);view.setUint32(0,1,true);view.setUint32(4,status,true);view.setFloat64(8,status===0?42.25:0,true);await self.onmessage({data:{type:"host_reply",id:1,reply:bytes.buffer}});}
 return{messages,steps,observedStatus};
}
test("Animator Worker retains instance and passes typed failure to real SDK step before terminal",async()=>{for(const status of[0,1,2,3,4,5,6]){const{messages,steps,observedStatus}=await animatorWorker({status});assert.deepEqual(messages.map(value=>value.type),["ready","started","animator_request","result"]);assert.equal(steps,2);assert.equal(observedStatus,status);}});
test("Animator Worker rejects a second operation and an operation outside its frozen spec",async()=>{for(const options of[{op:5},{repeat:true}]){const{messages}=await animatorWorker(options);assert.equal(messages.at(-1).type,"host_error");assert.equal(messages.filter(value=>value.type==="animator_request").length,options.repeat?1:0);}});
