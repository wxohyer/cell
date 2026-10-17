// Explicit public Number ABI; no target or Runtime handle is encoded here.
export const PUBLIC_NUMBER_TASK_PROFILE="cell.host.public_number.task.v1";
export function numberRequest(bytes,expectedOp){
 if(!(bytes instanceof Uint8Array)||bytes.byteLength!==24)throw new Error("Number request must be 24 bytes");
 const view=new DataView(bytes.buffer,bytes.byteOffset,24),seq=view.getUint32(0,true),op=view.getUint32(4,true),value=view.getFloat64(8,true);
 if(seq!==1||![2,3].includes(op)||op!==expectedOp||view.getBigUint64(16,true)!==0n||!Number.isFinite(value)||Object.is(value,-0)||op===2&&value!==0)throw new Error("Number request op/counter/value/reserved differs");
 return{seq,op,value};
}
export function validateNumberReply(bytes,request){
 if(!(bytes instanceof Uint8Array)||bytes.byteLength!==16)throw new Error("Number reply must be 16 bytes");
 const view=new DataView(bytes.buffer,bytes.byteOffset,16),seq=view.getUint32(0,true),status=view.getUint32(4,true),value=view.getFloat64(8,true);
 if(seq!==request.seq||status>6||!Number.isFinite(value)||Object.is(value,-0)||(status!==0||request.op===3)&&value!==0)throw new Error("Number reply type/value differs");
 return{seq,status,value};
}
export function numberFailure(status){
 return[null,"permission","budget","cancelled","unavailable","input","protocol"][status];
}
