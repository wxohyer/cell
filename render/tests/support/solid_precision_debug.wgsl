// Artifact-only diagnostic function; append to the captured helper source.
// Returns 16 vec4u per row, each stores two DS pairs (hi,lo,hi,lo).
fn solid_precision_debug_stages(wo:vec3<f32>,alpha:f32,counts:vec2<u32>)->array<vec4<u32>,16> {
 var out:array<vec4<u32>,16>;
 let a=solid_q(alpha);let wz=solid_q(wo.z);
 let xy2=solid_qadd(solid_qmul(solid_q(wo.x),solid_q(wo.x)),solid_qmul(solid_q(wo.y),solid_q(wo.y)));
 var axy=solid_q(0.0);
 if xy2.x>0.0 {axy=solid_qmul(a,solid_qsqrt(xy2));}
 out[0]=bitcast<vec4<u32>>(vec4<f32>(xy2,axy));
 let L=solid_qsqrt(solid_qadd(solid_qmul(axy,axy),solid_qmul(wz,wz)));
 let vz=solid_qdiv(wz,L);let vx=solid_qdiv(axy,L);
 out[1]=bitcast<vec4<u32>>(vec4<f32>(L,vz));
 let blend=solid_qmul(solid_q(0.5),solid_qadd(solid_q(1.0),vz));
 out[2]=bitcast<vec4<u32>>(vec4<f32>(vx,blend));
 let u=solid_q(f32(counts.x)*(1.0/16777216.0));
 let delta=solid_q(f32(16777216u-counts.x)*(1.0/16777216.0));
 out[3]=bitcast<vec4<u32>>(vec4<f32>(u,delta));
 let cs=solid_qcs(counts.y);
 out[4]=bitcast<vec4<u32>>(vec4<f32>(cs.c,cs.s));
 var rad=solid_q(0.0);
 if counts.x!=0u {rad=solid_qsqrt(u);}
 let b=solid_qmul(rad,cs.s);
 out[5]=bitcast<vec4<u32>>(vec4<f32>(rad,b));
 let B=solid_qsqrt(solid_qadd(delta,solid_qmul(b,b)));
 let positive=b.x>=0.0;let Q=solid_qadd(B,select(-b,b,positive));
 out[6]=bitcast<vec4<u32>>(vec4<f32>(B,Q));
 let small=solid_qdiv(delta,Q);let C=select(Q,small,positive);let E=select(small,Q,positive);
 out[7]=bitcast<vec4<u32>>(vec4<f32>(small,C));
 let one_minus=solid_qsub(solid_q(1.0),blend);
 out[8]=bitcast<vec4<u32>>(vec4<f32>(E,one_minus));
 let y=solid_qadd(solid_qmul(one_minus,B),solid_qmul(blend,b));
 let z2=solid_qmul(solid_qmul(blend,C),solid_qadd(solid_qmul(solid_qmul(solid_q(2.0),one_minus),B),solid_qmul(blend,E)));
 out[9]=bitcast<vec4<u32>>(vec4<f32>(y,z2));
 let diskz=solid_qsqrt(z2);
 let nhz=solid_qadd(solid_qmul(y,vx),solid_qmul(diskz,vz));
 out[10]=bitcast<vec4<u32>>(vec4<f32>(diskz,nhz));
 let a2=solid_qmul(a,a);
 let length=solid_qsqrt(solid_qadd(a2,solid_qmul(solid_qsub(solid_q(1.0),a2),solid_qmul(nhz,nhz))));
 out[11]=bitcast<vec4<u32>>(vec4<f32>(a2,length));
 let numerator=solid_qmul(L,diskz);
 let result_pair=solid_qdiv(numerator,length);
 out[12]=bitcast<vec4<u32>>(vec4<f32>(numerator,result_pair));
 // Expand final divide and expose every rounding-dependent term independently.
 let q=numerator.x/length.x;
 let product=solid_qmul(solid_q(q),length);
 out[13]=bitcast<vec4<u32>>(vec4<f32>(solid_q(q),product));
 let rem=solid_qsub(numerator,product);
 let correction=(rem.x+rem.y)/length.x;
 out[14]=bitcast<vec4<u32>>(vec4<f32>(rem,solid_q(correction)));
 let reproduced=solid_qadd(solid_q(q),solid_q(correction));
 let original=solid_q_visible_cosine(wo,alpha,counts);
 out[15]=bitcast<vec4<u32>>(vec4<f32>(reproduced,original));
 return out;
}

// Eight additional slots inspect dynamic Fresnel compensation independently.
fn solid_precision_debug_fresnel(eta:f32,qcos:vec2<f32>)->array<vec4<u32>,8> {
 var out:array<vec4<u32>,8>;
 let a=solid_q(eta);let eta2=solid_qmul(a,a);let c2=solid_qmul(qcos,qcos);
 out[0]=bitcast<vec4<u32>>(vec4<f32>(eta2,c2));
 let beta=solid_qadd(solid_qsub(eta2,solid_q(1.0)),c2);
 // Use only non-TIR probe rows when collecting this function.
 let root=solid_qsqrt(beta);
 out[1]=bitcast<vec4<u32>>(vec4<f32>(beta,root));
 let ct=solid_qdiv(root,a);let ep=solid_qmul(eta2,qcos);
 out[2]=bitcast<vec4<u32>>(vec4<f32>(ct,ep));
 let ds=solid_qadd(qcos,root);let dp=solid_qadd(ep,root);
 out[3]=bitcast<vec4<u32>>(vec4<f32>(ds,dp));
 let rs=solid_qdiv(solid_qsub(qcos,root),ds);let rp=solid_qdiv(solid_qsub(ep,root),dp);
 out[4]=bitcast<vec4<u32>>(vec4<f32>(rs,rp));
 let rs2=solid_qmul(rs,rs);let rp2=solid_qmul(rp,rp);
 out[5]=bitcast<vec4<u32>>(vec4<f32>(rs2,rp2));
 let R=solid_qmul(solid_q(0.5),solid_qadd(rs2,rp2));
 let T=solid_qmul(solid_q(2.0),solid_qadd(solid_qmul(solid_qdiv(qcos,ds),solid_qdiv(root,ds)),solid_qmul(solid_qdiv(ep,dp),solid_qdiv(root,dp))));
 out[6]=bitcast<vec4<u32>>(vec4<f32>(R,T));
 out[7]=bitcast<vec4<u32>>(vec4<f32>(qcos,solid_q(eta)));
 return out;
}
