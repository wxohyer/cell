// Candidate compensated bisector. Near-unit inputs are checked below.
// Q46 norm difference is taken before float conversion; no local/world Z admission.
// Numeric and world-frame qualification remain separate from production capability.
struct RoughPairQ64 { lo:u32, hi:u32 }
struct RoughPairSignedQ64 { magnitude:RoughPairQ64, negative:u32 }
struct RoughPairHalfDebug {
    h:vec3<f32>, sum:vec3<f32>, qa:RoughPairQ64, qb:RoughPairQ64,
    difference:RoughPairSignedQ64, qaf:f32, qbf:f32, df:f32,
    sa:f32, sb:f32, k:f32, fault:u32
}
fn rough_pair_qadd(a:RoughPairQ64,b:RoughPairQ64)->RoughPairQ64 {
    let lo=a.lo+b.lo;
    return RoughPairQ64(lo,a.hi+b.hi+select(0u,1u,lo<a.lo));
}
fn rough_pair_qless(a:RoughPairQ64,b:RoughPairQ64)->bool {
    return (a.hi<b.hi)||((a.hi==b.hi)&&(a.lo<b.lo));
}
fn rough_pair_qsub(a:RoughPairQ64,b:RoughPairQ64)->RoughPairQ64 {
    // Precondition a>=b. Modular lo and explicit borrow implement exact subtraction.
    return RoughPairQ64(a.lo-b.lo,a.hi-b.hi-select(0u,1u,a.lo<b.lo));
}
fn rough_pair_qshr(a:RoughPairQ64,n:u32)->RoughPairQ64 {
    // Guard every shift width; WGSL shift-count modulo is not intended here.
    if n==0u {return a;}
    if n<32u {return RoughPairQ64((a.lo>>n)|(a.hi<<(32u-n)),a.hi>>n);}
    if n==32u {return RoughPairQ64(a.hi,0u);}
    if n<64u {return RoughPairQ64(a.hi>>(n-32u),0u);}
    return RoughPairQ64(0u,0u);
}
fn rough_pair_square24(m:u32)->RoughPairQ64 {
    let l=m&65535u; let h=m>>16u;
    // l*l fits u32; middle <= 2*65535*255 < 2^25.
    let p0=l*l; let middle=(l*h)*2u;
    let lo=p0+(middle<<16u);
    let hi=h*h+(middle>>16u)+select(0u,1u,lo<p0);
    return RoughPairQ64(lo,hi);
}
fn rough_pair_square_q46_raw(raw:u32)->RoughPairQ64 {
    let mag=raw&0x7fffffffu; let exponent=mag>>23u;
    var m=mag&0x7fffffu;
    // Precondition finite abs <= 1+2^-18: exponent<=127.
    if exponent!=0u {m|=0x800000u;}
    var shift=252u; // subnormal exact x=m*2^-149 -> square*2^46=m²*2^-252
    if exponent!=0u {shift=254u-2u*exponent;}
    return rough_pair_qshr(rough_pair_square24(m),shift);
}
fn rough_pair_norm_q46(v:vec3<f32>)->RoughPairQ64 {
    // Scalar bitcasts avoid vector packed-storage conversion issues.
    let x=rough_pair_square_q46_raw(bitcast<u32>(v.x));
    let y=rough_pair_square_q46_raw(bitcast<u32>(v.y));
    let z=rough_pair_square_q46_raw(bitcast<u32>(v.z));
    return rough_pair_qadd(rough_pair_qadd(x,y),z);
}
fn rough_pair_unit_valid(v:vec3<f32>)->bool {
 let raw=bitcast<vec3<u32>>(v)&vec3<u32>(0x7fffffffu);
 if any(raw>vec3<u32>(0x3f800020u)) {return false;}
 let q=rough_pair_norm_q46(v);
 return !rough_pair_qless(q,RoughPairQ64(0xe0000000u,0x3fffu))
  && !rough_pair_qless(RoughPairQ64(0x20000000u,0x4000u),rough_pair_qadd(q,RoughPairQ64(3u,0u)));
}
fn rough_pair_q46_float(a:RoughPairQ64)->f32 {
    // Exact powers of two. Convert only AFTER integer subtraction for differences.
    return f32(a.hi)*0x1p-14f+f32(a.lo)*0x1p-46f;
}
fn rough_pair_signed_difference(b:RoughPairQ64,a:RoughPairQ64)->RoughPairSignedQ64 {
    if rough_pair_qless(b,a) {return RoughPairSignedQ64(rough_pair_qsub(a,b),1u);}
    return RoughPairSignedQ64(rough_pair_qsub(b,a),0u);
}
fn rough_pair_q46_halfvector(a:vec3<f32>,b:vec3<f32>)->RoughPairHalfDebug {
    var out:RoughPairHalfDebug;
    out.fault=1u;
    let ar=vec3<u32>(bitcast<u32>(a.x),bitcast<u32>(a.y),bitcast<u32>(a.z))&vec3<u32>(0x7fffffffu);
    let br=vec3<u32>(bitcast<u32>(b.x),bitcast<u32>(b.y),bitcast<u32>(b.z))&vec3<u32>(0x7fffffffu);
    // Near-unit raw vectors; world-axis independent. No positive cosine cutoff.
    if any(ar>vec3<u32>(0x3f800020u))||any(br>vec3<u32>(0x3f800020u)) {return out;}
    let qa=rough_pair_norm_q46(a); let qb=rough_pair_norm_q46(b);
    // exact norm enclosure [Q/2^46,(Q+3)/2^46], envelope 1±2^-17.
    let lower=RoughPairQ64(0xe0000000u,0x3fffu);
    let upper=RoughPairQ64(0x20000000u,0x4000u);
    if rough_pair_qless(qa,lower)||rough_pair_qless(qb,lower) {return out;}
    if rough_pair_qless(upper,rough_pair_qadd(qa,RoughPairQ64(3u,0u)))||rough_pair_qless(upper,rough_pair_qadd(qb,RoughPairQ64(3u,0u))) {return out;}
    let difference=rough_pair_signed_difference(qb,qa);
    let qaf=rough_pair_q46_float(qa); let qbf=rough_pair_q46_float(qb);
    let df=select(rough_pair_q46_float(difference.magnitude),-rough_pair_q46_float(difference.magnitude),difference.negative!=0u);
    let sa=sqrt(qaf); let sb=sqrt(qbf); let d=sa+sb;
    let k=df/(d*d);
    let sum=(a+b)+k*(a-b);
    // Reuses canonical scale-first implementation. No duplicate normalize.
    out=RoughPairHalfDebug(safe_normalize(sum),sum,qa,qb,difference,qaf,qbf,df,sa,sb,k,0u);
    return out;
}
