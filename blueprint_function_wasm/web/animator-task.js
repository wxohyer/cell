// Explicit Scene Animator ABI; no target or Runtime handle is encoded here.
export const ANIMATOR_TASK_PROFILE="cell.host.animator.task.v1";
export function animatorRequest(bytes,expectedOp){
 if(!(bytes instanceof Uint8Array)||bytes.byteLength!==24)throw new Error("Animator request must be 24 bytes");
 const view=new DataView(bytes.buffer,bytes.byteOffset,24),seq=view.getUint32(0,true),op=view.getUint32(4,true),value=view.getFloat64(8,true);
 if(seq!==1||![4,5].includes(op)||op!==expectedOp||view.getBigUint64(16,true)!==0n||!Number.isFinite(value)||Object.is(value,-0)||op===4&&value!==0)throw new Error("Animator request op/counter/value/reserved differs");
 return{seq,op,value};
}
export function validateAnimatorReply(bytes,request){
 if(!(bytes instanceof Uint8Array)||bytes.byteLength!==16)throw new Error("Animator reply must be 16 bytes");
 const view=new DataView(bytes.buffer,bytes.byteOffset,16),seq=view.getUint32(0,true),status=view.getUint32(4,true),value=view.getFloat64(8,true);
 if(seq!==request.seq||status>6||!Number.isFinite(value)||Object.is(value,-0)||(status!==0||request.op===5)&&value!==0)throw new Error("Animator reply type/value differs");
 return{seq,status,value};
}
export function animatorFailure(status){
 return[null,"permission","budget","cancelled","unavailable","input","protocol"][status];
}
