// Dedicated E1 page only. Observe the unchanged trusted runner/worker; never reuse a Worker.
import { WasmTaskExecutor } from "./runner.js";
const now = () => performance.now();
const actualWorker = globalThis.Worker;
let observing = null;
const equal = (a,b) => a.length === b.length && a.every((value,index) => value === b[index]);
const sha = async bytes => "sha256:" + [...new Uint8Array(await crypto.subtle.digest("SHA-256",bytes))].map(v=>v.toString(16).padStart(2,"0")).join("");
function localUrl(path, base) {
  const url = new URL(path,base);
  if (url.origin !== location.origin || !["http:","https:"].includes(url.protocol)) throw Error("same-origin HTTP(S) assets required");
  return url;
}
async function read(path,base,limit) {
  const response = await fetch(localUrl(path,base),{cache:"no-store"});
  if (!response.ok || !response.body) throw Error(`asset HTTP ${response.status}: ${path}`);
  const reader=response.body.getReader(), chunks=[]; let length=0;
  try {
    while (true) {
      const {done,value}=await reader.read(); if(done) break;
      length+=value.byteLength;
      if(length>limit) throw Error("baseline asset budget exceeded");
      chunks.push(value);
    }
  } finally { await reader.cancel(); }
  const bytes=new Uint8Array(length); let offset=0;
  for(const chunk of chunks) {bytes.set(chunk,offset);offset+=chunk.length;}
  return bytes;
}
async function assets(list,base) {
  if(!Array.isArray(list)||list.length>256) throw Error("finite asset list required");
  const result=new Map();let total=0;
  for(const asset of list) {
    if(!Number.isInteger(asset.slot)||asset.slot<1||result.has(asset.slot)) throw Error("invalid/duplicate slot");
    const bytes=await read(asset.path,base,8388608);total+=bytes.length;
    if(total>16777216) throw Error("asset aggregate budget");
    result.set(asset.slot,bytes);
  }
  return result;
}
function summary(rows,key) {
  const values=rows.filter(r=>!r.warmup&&r.passed).map(r=>key.split(".").reduce((v,k)=>v?.[k],r)).filter(Number.isFinite).sort((a,b)=>a-b);
  if(!values.length)return null;
  const rank=p=>values[Math.ceil(values.length*p)-1];
  return {count:values.length,p50:rank(.5),p95:rank(.95),min:values[0],max:values.at(-1),unit:"ms",method:"nearest-rank; successful non-warmup only; failures retained"};
}
// Instrumentation is confined to this standalone page. Raw response comparison executes
// before the runner listener, while buffers still belong to the message. No payload clone.
// This adds comparison overhead to host receipt/acceptance, not worker-local ABI time.
class ObservedWorker extends actualWorker {
  constructor(...args) {
    const at=now();super(...args);
    const record=observing;
    this.e1=record;
    if(!record)return;
    record.workers.push(this);
    record.worker_constructor_ms=now()-at;
    record.worker_created_at=at;
    this.addEventListener("message",({data})=>{
      if(data.type==="ready") record.created_to_ready_ms=now()-at;
      if(data.type==="compiled") record.worker_compile_ms=data.compile_ms;
      if(data.type!=="result")return;
      record.created_to_raw_result_ms=now()-at;
      const compare=now(), wire=new Uint8Array(data.response);
      const buffers=data.buffers??[];
      record.raw_wire_bytes=wire.byteLength;
      record.raw_output_bytes=buffers.reduce((n,b)=>n+b.length,0);
      record.raw_matches=equal(wire,record.expectedWire)&&buffers.length===record.expected.size;
      const slots=new Set();
      for(const b of buffers) {
        const expected=record.expected.get(b.slot);
        record.raw_matches &&= !slots.has(b.slot)&&!!expected&&equal(new Uint8Array(b.bytes,0,b.length),expected);
        slots.add(b.slot);
      }
      record.full_byte_compare_ms=now()-compare;
    });
  }
  terminate() {
    const at=now();super.terminate();
    if(this.e1)this.e1.terminate_call_ms=(this.e1.terminate_call_ms??0)+now()-at;
  }
}
const report={schema_version:1,stage:"M6E1-candidate-not-qualified",passed:false,rows:[],user_agent:navigator.userAgent,
  cross_origin_isolated:crossOriginIsolated,clock:"window.performance.now; metrics supplied by Worker retain worker-local clock",
  memory_hard_cap:null,rss_bytes:null,actual_worker_reap_ms:null,
  note:"Worker terminate_call_ms measures synchronous terminate() call only, not actual exit/reap; buffer metrics.instantiate_ms includes ready/go/version delay; worker_setup_ms includes spawn/instantiate/permit; isolated transfer time unavailable"};
let executor;
try {
  const planUrl=localUrl(new URLSearchParams(location.search).get("plan")??"fixture/plan.json",location.href);
  const plan=JSON.parse(new TextDecoder("utf-8",{fatal:true}).decode(await read(planUrl.href,location.href,65536)));
  if(plan.schema_version!==1||!Number.isInteger(plan.samples)||plan.samples<1||plan.samples>100||!Number.isInteger(plan.warmup)||plan.warmup<0||plan.warmup>10||!Number.isInteger(plan.budget_ms)||plan.budget_ms<1000||plan.budget_ms>600000||!plan.reference_provenance||!Number.isSafeInteger(plan.work_units)||plan.work_units<1)throw Error("invalid bounded baseline plan");
  const module=await read(plan.module,planUrl,8388608), request=await read(plan.request_wire,planUrl,1048576);
  const packageBytes=await read(plan.package,planUrl,16777216+262144);
  const expectedWire=await read(plan.expected_wire,planUrl,1048576), inputs=await assets(plan.inputs,planUrl), expected=await assets(plan.expected_outputs,planUrl);
  Object.assign(report,{module_digest:await sha(module),package_digest:plan.package_digest,function_id:plan.function_id,
    package_archive_sha256:await sha(packageBytes),package_identity:"cross-check archive SHA and package digest against successful Native report; Web module validator does not validate package ZIP",
    work_units:plan.work_units,work_unit:plan.work_unit,reference_provenance:plan.reference_provenance,
    request_sha256:await sha(request),expected_wire_sha256:await sha(expectedWire),
    input_sha256:Object.fromEntries(await Promise.all([...inputs].map(async([slot,b])=>[slot,await sha(b)]))),
    expected_outputs_sha256:Object.fromEntries(await Promise.all([...expected].map(async([slot,b])=>[slot,await sha(b)])))});
  if(report.module_digest!==plan.module_digest)throw Error("module digest mismatch");
  globalThis.Worker=ObservedWorker;
  executor=await WasmTaskExecutor.create();
  const begin=now();observing={workers:[]};
  const handle=await executor.prepare(module,plan.module_digest);
  report.prepare={elapsed_ms:now()-begin,...handle.preparation,worker_compile_ms:observing.worker_compile_ms,worker_constructor_ms:observing.worker_constructor_ms};
  const profile=handle.descriptor.section.profile;report.profile=profile;
  if(profile!=="cell.buffer.v1"&&(inputs.size||expected.size))throw Error("payload assets require buffer profile");
  let failed=false;
  for(let index=0;index<plan.warmup+plan.samples;index++) {
    const record={workers:[],expectedWire,expected};observing=record;
    const row={index,warmup:index<plan.warmup,passed:false};report.rows.push(row);
    if(now()-begin>=plan.budget_ms){row.error="total admission budget exhausted";failed=true;break;}
    const at=now();let result;
    try {
      result=profile==="cell.buffer.v1"?await executor.invokeBuffer(handle,plan.function_id,request,[...inputs].map(([slot,bytes])=>({slot,bytes}))):
        profile==="cell.typed.v1"?await executor.invokeTyped(handle,plan.function_id,request):await executor.invoke(handle,plan.function_id,request);
      row.submit_to_receipt_ms=now()-at;
      row.metrics=result.metrics;
      row.passed=result.status==="ok"&&record.raw_matches===true&&record.workers.length===1;
      for(const key of ["worker_constructor_ms","created_to_ready_ms","created_to_raw_result_ms","terminate_call_ms","full_byte_compare_ms","raw_wire_bytes","raw_output_bytes"])row[key]=record[key]??null;
      row.pure_instantiate_ms=profile==="cell.buffer.v1"?null:result.metrics.instantiate_ms;
      row.isolated_transfer_ms=null;
    } catch(error){row.error=error.toJSON?.()??String(error);}
    finally{result?.releaseBuffers?.();observing=null;}
    if(!row.passed){failed=true;break;}
  }
  report.summary=Object.fromEntries(["submit_to_receipt_ms","worker_constructor_ms","created_to_ready_ms","terminate_call_ms","pure_instantiate_ms","metrics.worker_setup_ms","metrics.invoke_ms","metrics.abi_ms","metrics.response_validation_ms"].map(key=>[key,summary(report.rows,key)]));
  report.statistics_before_close=executor.statistics;
  report.passed=!failed&&report.rows.length===plan.warmup+plan.samples;
  report.elapsed_ms=now()-begin;
}catch(error){report.error=error.toJSON?.()??String(error);}
finally{
  executor?.close();observing=null;globalThis.Worker=actualWorker;
  if(executor)report.statistics_after_close=executor.statistics;
  const text=JSON.stringify(report,null,2);document.querySelector("#report").textContent=text;
  const link=document.querySelector("#download");link.href=URL.createObjectURL(new Blob([text+"\n"],{type:"application/json"}));link.download="m6e1-instance-baseline.json";link.hidden=false;
  globalThis.instanceBaselineReport=report;
}
