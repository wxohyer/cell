// Compensated scalar VNDF/Fresnel arithmetic for internal interfaces.
// The scalar identity preserves the same full-VNDF law; directions remain f32.
// All q scalar arithmetic represents a hi/lo f32 expansion. No f64 GPU needed.
// Per-invocation integer atomic round trip makes the rounded hi bits observable.
// Each lane owns its slot; no cross-lane communication or floating atomic exists.
var<workgroup> solid_rounding_slots:array<atomic<u32>,64>;
var<private> solid_lane_index:u32;
fn solid_round_observed(x:f32)->f32 {
 atomicStore(&solid_rounding_slots[solid_lane_index],bitcast<u32>(x));
 return bitcast<f32>(atomicLoad(&solid_rounding_slots[solid_lane_index]));
}
fn solid_q(x:f32)->vec2<f32> {return vec2<f32>(x,0.0);}
fn solid_qadd(a:vec2<f32>,b:vec2<f32>)->vec2<f32> {
 var big=a;var small=b;if abs(b.x)>abs(a.x) {big=b;small=a;}
 let sum=solid_round_observed(big.x+small.x);
 let z=solid_round_observed(sum-big.x);
 let tail=solid_round_observed(small.x-z);
 let low_sum=solid_round_observed(big.y+small.y);
 let residual=solid_round_observed(tail+low_sum);
 let hi=solid_round_observed(sum+residual);
 let raised=solid_round_observed(hi-sum);
 let lo=solid_round_observed(residual-raised);
 return vec2<f32>(hi,lo);
}
fn solid_qsub(a:vec2<f32>,b:vec2<f32>)->vec2<f32> {
 // Equal rounded hi parts make the residual a subtraction of stored lows.
 // Test raw integer identity before a backend can rewrite (a/b)*b to a.
 if bitcast<u32>(a.x)==bitcast<u32>(b.x) {return vec2<f32>(a.y-b.y,0.0);}
 return solid_qadd(a,-b);
}
fn solid_qmul(a:vec2<f32>,b:vec2<f32>)->vec2<f32> {
 let p=solid_round_observed(a.x*b.x);
 let e=((fma(a.x,b.x,-p)+a.x*b.y)+a.y*b.x)+a.y*b.y;
 let h=solid_round_observed(p+e);let raise=solid_round_observed(h-p);return vec2<f32>(h,solid_round_observed(e-raise));
}
fn solid_qdiv(a:vec2<f32>,b:vec2<f32>)->vec2<f32> {
 let q=solid_round_observed(a.x/b.x);let rem=solid_qsub(a,solid_qmul(solid_q(q),b));
 let correction=(rem.x+rem.y)/b.x;
 return solid_qadd(solid_q(q),solid_q(correction));
}
fn solid_qsqrt(a:vec2<f32>)->vec2<f32> {
 let h=solid_round_observed(sqrt(a.x));let rem=solid_qsub(a,solid_qmul(solid_q(h),solid_q(h)));
 let correction=(rem.x+rem.y)/(2.0*h);
 return solid_qadd(solid_q(h),solid_q(correction));
}
struct SolidQCS { c:vec2<f32>,s:vec2<f32> }
fn solid_qcs(count:u32)->SolidQCS {
 let quadrant=count>>22u;let fraction=count&4194303u;let mirror=fraction>2097152u;
 let distance=select(fraction,4194304u-fraction,mirror);
 let theta=solid_qmul(solid_q(f32(distance)*(1.0/4194304.0)),vec2<f32>(bitcast<f32>(0x3fc90fdbu),bitcast<f32>(0xb33bbd2eu)));
 let x2=solid_qmul(theta,theta);
 var sine=vec2<f32>(bitcast<f32>(0x1eb8dc78u),bitcast<f32>(0x921230a9u));var cosine=vec2<f32>(bitcast<f32>(0x20f2a15du),bitcast<f32>(0x13804045u));
 sine=solid_qadd(solid_qmul(sine,x2),vec2<f32>(bitcast<f32>(0xa317a4dau),bitcast<f32>(0x9650282bu)));
 cosine=solid_qadd(solid_qmul(cosine,x2),vec2<f32>(bitcast<f32>(0xa53413c3u),bitcast<f32>(0x97ee5f66u)));
 sine=solid_qadd(solid_qmul(sine,x2),vec2<f32>(bitcast<f32>(0x274a963cu),bitcast<f32>(0x9afcf52bu)));
 cosine=solid_qadd(solid_qmul(cosine,x2),vec2<f32>(bitcast<f32>(0x29573f9fu),bitcast<f32>(0x1c667704u)));
 sine=solid_qadd(solid_qmul(sine,x2),vec2<f32>(bitcast<f32>(0xab573f9fu),bitcast<f32>(0x9e667704u)));
 cosine=solid_qadd(solid_qmul(cosine,x2),vec2<f32>(bitcast<f32>(0xad49cba5u),bitcast<f32>(0xa08c07cau)));
 sine=solid_qadd(solid_qmul(sine,x2),vec2<f32>(bitcast<f32>(0x2f309231u),bitcast<f32>(0xa2c5792fu)));
 cosine=solid_qadd(solid_qmul(cosine,x2),vec2<f32>(bitcast<f32>(0x310f76c7u),bitcast<f32>(0x24ff8d8au)));
 sine=solid_qadd(solid_qmul(sine,x2),vec2<f32>(bitcast<f32>(0xb2d7322bu),bitcast<f32>(0xa5fea89cu)));
 cosine=solid_qadd(solid_qmul(cosine,x2),vec2<f32>(bitcast<f32>(0xb493f27eu),bitcast<f32>(0x2808760au)));
 sine=solid_qadd(solid_qmul(sine,x2),vec2<f32>(bitcast<f32>(0x3638ef1du),bitcast<f32>(0x292ad8e6u)));
 cosine=solid_qadd(solid_qmul(cosine,x2),vec2<f32>(bitcast<f32>(0x37d00d01u),bitcast<f32>(0xaabfcbfdu)));
 sine=solid_qadd(solid_qmul(sine,x2),vec2<f32>(bitcast<f32>(0xb9500d01u),bitcast<f32>(0x2c3fcbfdu)));
 cosine=solid_qadd(solid_qmul(cosine,x2),vec2<f32>(bitcast<f32>(0xbab60b61u),bitcast<f32>(0x2e13e93fu)));
 sine=solid_qadd(solid_qmul(sine,x2),vec2<f32>(bitcast<f32>(0x3c088889u),bitcast<f32>(0xafeeeeefu)));
 cosine=solid_qadd(solid_qmul(cosine,x2),vec2<f32>(bitcast<f32>(0x3d2aaaabu),bitcast<f32>(0xb0aaaaabu)));
 sine=solid_qadd(solid_qmul(sine,x2),vec2<f32>(bitcast<f32>(0xbe2aaaabu),bitcast<f32>(0x31aaaaabu)));
 cosine=solid_qadd(solid_qmul(cosine,x2),vec2<f32>(bitcast<f32>(0xbf000000u),bitcast<f32>(0x00000000u)));
 sine=solid_qadd(solid_qmul(sine,x2),vec2<f32>(bitcast<f32>(0x3f800000u),bitcast<f32>(0x00000000u)));
 cosine=solid_qadd(solid_qmul(cosine,x2),vec2<f32>(bitcast<f32>(0x3f800000u),bitcast<f32>(0x00000000u)));
 sine=solid_qmul(sine,theta);
 if mirror {let old=sine;sine=cosine;cosine=old;}
 if quadrant==1u {let old=sine;sine=cosine;cosine=-old;}
 else if quadrant==2u {sine=-sine;cosine=-cosine;}
 else if quadrant==3u {let old=sine;sine=-cosine;cosine=old;}
 return SolidQCS(cosine,sine);
}
fn solid_q_visible_cosine(wo:vec3<f32>,alpha:f32,counts:vec2<u32>)->vec2<f32> {
 let a=solid_q(alpha);let wz=solid_q(wo.z);
 let xy2=solid_qadd(solid_qmul(solid_q(wo.x),solid_q(wo.x)),solid_qmul(solid_q(wo.y),solid_q(wo.y)));
 var axy=solid_q(0.0);
 if xy2.x>0.0 {axy=solid_qmul(a,solid_qsqrt(xy2));}
 let L=solid_qsqrt(solid_qadd(solid_qmul(axy,axy),solid_qmul(wz,wz)));
 let vz=solid_qdiv(wz,L);let vx=solid_qdiv(axy,L);
 let blend=solid_qmul(solid_q(0.5),solid_qadd(solid_q(1.0),vz));
 let u=solid_q(f32(counts.x)*(1.0/16777216.0));
 let delta=solid_q(f32(16777216u-counts.x)*(1.0/16777216.0));
 let cs=solid_qcs(counts.y);var rad=solid_q(0.0);
 if counts.x!=0u {rad=solid_qsqrt(u);}
 let b=solid_qmul(rad,cs.s);let B=solid_qsqrt(solid_qadd(delta,solid_qmul(b,b)));
 let positive=b.x>=0.0;let Q=solid_qadd(B,select(-b,b,positive));
 let small=solid_qdiv(delta,Q);let C=select(Q,small,positive);let E=select(small,Q,positive);
 let one_minus=solid_qsub(solid_q(1.0),blend);
 let y=solid_qadd(solid_qmul(one_minus,B),solid_qmul(blend,b));
 let z2=solid_qmul(solid_qmul(blend,C),solid_qadd(solid_qmul(solid_qmul(solid_q(2.0),one_minus),B),solid_qmul(blend,E)));
 let diskz=solid_qsqrt(z2);
 let nhz=solid_qadd(solid_qmul(y,vx),solid_qmul(diskz,vz));let a2=solid_qmul(a,a);
 let length=solid_qsqrt(solid_qadd(a2,solid_qmul(solid_qsub(solid_q(1.0),a2),solid_qmul(nhz,nhz))));
 return solid_qdiv(solid_qmul(L,diskz),length);
}
// Output shares production SolidFresnel struct. qcos retains cosine low part.
fn solid_q_fresnel(eta:f32,qcos:vec2<f32>)->SolidFresnel {
 if eta==1.0 {return SolidFresnel(0.0,1.0,qcos.x,false);}
 let a=solid_q(eta);
 let beta=solid_qadd(solid_qsub(solid_qmul(a,a),solid_q(1.0)),solid_qmul(qcos,qcos));
 if beta.x<=0.0 {return SolidFresnel(1.0,0.0,0.0,true);}
 let root=solid_qsqrt(beta);let ct=solid_qdiv(root,a);
 let ep=solid_qmul(solid_qmul(a,a),qcos);
 let ds=solid_qadd(qcos,root);let dp=solid_qadd(ep,root);
 let rs=solid_qdiv(solid_qsub(qcos,root),ds);let rp=solid_qdiv(solid_qsub(ep,root),dp);
 let R=solid_qmul(solid_q(0.5),solid_qadd(solid_qmul(rs,rs),solid_qmul(rp,rp)));
 let T=solid_qmul(solid_q(2.0),solid_qadd(solid_qmul(solid_qdiv(qcos,ds),solid_qdiv(root,ds)),solid_qmul(solid_qdiv(ep,dp),solid_qdiv(root,dp))));
 return SolidFresnel(clamp(R.x,0.0,1.0),clamp(T.x,0.0,1.0),ct.x,false);
}
