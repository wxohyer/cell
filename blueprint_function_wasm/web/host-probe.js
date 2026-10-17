import {WasmTaskExecutor,runHostVectors} from "./runner.js";
async function read(path,limit) {
  const response=await fetch(path,{cache:"no-store",redirect:"error"});
  if(!response.ok)throw new Error(`${path}: HTTP ${response.status}`);
  const reader=response.body.getReader(),chunks=[];let size=0;
  while(true){const{done,value}=await reader.read();if(done)break;if((size+=value.byteLength)>limit){await reader.cancel();throw new Error(`${path}: byte limit`);}chunks.push(value);}
  const bytes=new Uint8Array(size);let offset=0;for(const chunk of chunks){bytes.set(chunk,offset);offset+=chunk.byteLength;}return bytes;
}
const json=async path=>JSON.parse(new TextDecoder("utf-8",{fatal:true}).decode(await read(path,65536)));
export async function run() {
  const button=document.querySelector("#run"),display=document.querySelector("#report");button.disabled=true;
  let executor;
  const report={status:"running",user_agent:navigator.userAgent,started_at:new Date().toISOString(),results:[],faults:[]};
  try{
    const manifest=await json("./fixture/host-task-manifest.json");
    if(!/^sha256:[0-9a-f]{64}$/.test(manifest.module_digest))throw new Error("expected raw module digest required");
    executor=await WasmTaskExecutor.create();
    const vectors=await json("./fixture/host-task-vectors.json");
    report.results=await runHostVectors(executor,await read("./fixture/host-task.wasm",8*1024*1024),manifest.module_digest,vectors.vectors);
    const faults=await json("./fixture/host-faults/host-fault-vectors.json");
    if(!Array.isArray(faults.cases)||faults.cases.length>16)throw new Error("finite actual fault table required");
    for(const entry of faults.cases){
      if(!/^[a-z_]+\.wasm$/.test(entry.module))throw new Error("fixed local fault basename required");
      const handle=await executor.prepare(await read(`./fixture/host-faults/${entry.module}`,8*1024*1024),entry.module_digest);
      const bytes=Uint8Array.from(entry.request_hex.match(/../g),value=>parseInt(value,16));
      let accepted=false,error=null;
      try{const result=await executor.invokeHost(handle,entry.function_id,bytes,{hostContext:{token:crypto.getRandomValues(new Uint8Array(32)),onProgress:()=>true}});accepted=result.wire.outputs.result.value===0.5;}
      catch(failure){error={kind:failure.kind,message:failure.message};}
      if(accepted!==entry.expected_success)throw new Error(`actual fault ${entry.name} expectation differs`);
      report.faults.push({name:entry.name,accepted,error});
    }
    report.status="passed";
  }catch(error){report.status="failed";report.error={message:String(error.message??error),kind:error.kind};}
  finally{executor?.close();report.finished_at=new Date().toISOString();window.cellHostProbeReport=report;display.textContent=JSON.stringify(report,null,2);button.disabled=false;document.dispatchEvent(new CustomEvent("cell-host-probe-complete",{detail:report}));}
  return report;
}
document.querySelector("#run").addEventListener("click",run);
if(new URLSearchParams(location.search).get("autorun")==="1")run();
