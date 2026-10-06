// Fixed-address sampling. Four-dimensional direction numbers are mathematical data
// from Burley 2020 supplemental materials; index shuffle and nested scrambling
// follow the paper's base-two construction. No sample count, epoch or wall clock.
struct SampleKey { pixel:vec2<u32>, index:u32, seed:u32 }
const SAMPLE_BEAUTY:u32=0u;
const SAMPLE_PRIMARY_ALPHA:u32=1u;
const SAMPLE_SHADOW_ALPHA:u32=2u;
const SAMPLE_CONTINUATION_ALPHA:u32=3u;
const SAMPLE_RECEIVER:u32=4u;
const SAMPLE_RECEIVER_SHADOW:u32=5u;
const SAMPLE_DIRECTIONS:array<vec4<u32>,32> = array<vec4<u32>,32>(
    vec4<u32>(0x80000000u, 0x80000000u, 0x80000000u, 0x80000000u),
    vec4<u32>(0x40000000u, 0xc0000000u, 0xc0000000u, 0xc0000000u),
    vec4<u32>(0x20000000u, 0xa0000000u, 0x60000000u, 0x20000000u),
    vec4<u32>(0x10000000u, 0xf0000000u, 0x90000000u, 0x50000000u),
    vec4<u32>(0x08000000u, 0x88000000u, 0xe8000000u, 0xf8000000u),
    vec4<u32>(0x04000000u, 0xcc000000u, 0x5c000000u, 0x74000000u),
    vec4<u32>(0x02000000u, 0xaa000000u, 0x8e000000u, 0xa2000000u),
    vec4<u32>(0x01000000u, 0xff000000u, 0xc5000000u, 0x93000000u),
    vec4<u32>(0x00800000u, 0x80800000u, 0x68800000u, 0xd8800000u),
    vec4<u32>(0x00400000u, 0xc0c00000u, 0x9cc00000u, 0x25400000u),
    vec4<u32>(0x00200000u, 0xa0a00000u, 0xee600000u, 0x59e00000u),
    vec4<u32>(0x00100000u, 0xf0f00000u, 0x55900000u, 0xe6d00000u),
    vec4<u32>(0x00080000u, 0x88880000u, 0x80680000u, 0x78080000u),
    vec4<u32>(0x00040000u, 0xcccc0000u, 0xc09c0000u, 0xb40c0000u),
    vec4<u32>(0x00020000u, 0xaaaa0000u, 0x60ee0000u, 0x82020000u),
    vec4<u32>(0x00010000u, 0xffff0000u, 0x90550000u, 0xc3050000u),
    vec4<u32>(0x00008000u, 0x80008000u, 0xe8808000u, 0x208f8000u),
    vec4<u32>(0x00004000u, 0xc000c000u, 0x5cc0c000u, 0x51474000u),
    vec4<u32>(0x00002000u, 0xa000a000u, 0x8e606000u, 0xfbea2000u),
    vec4<u32>(0x00001000u, 0xf000f000u, 0xc5909000u, 0x75d93000u),
    vec4<u32>(0x00000800u, 0x88008800u, 0x6868e800u, 0xa0858800u),
    vec4<u32>(0x00000400u, 0xcc00cc00u, 0x9c9c5c00u, 0x914e5400u),
    vec4<u32>(0x00000200u, 0xaa00aa00u, 0xeeee8e00u, 0xdbe79e00u),
    vec4<u32>(0x00000100u, 0xff00ff00u, 0x5555c500u, 0x25db6d00u),
    vec4<u32>(0x00000080u, 0x80808080u, 0x8000e880u, 0x58800080u),
    vec4<u32>(0x00000040u, 0xc0c0c0c0u, 0xc0005cc0u, 0xe54000c0u),
    vec4<u32>(0x00000020u, 0xa0a0a0a0u, 0x60008e60u, 0x79e00020u),
    vec4<u32>(0x00000010u, 0xf0f0f0f0u, 0x9000c590u, 0xb6d00050u),
    vec4<u32>(0x00000008u, 0x88888888u, 0xe8006868u, 0x800800f8u),
    vec4<u32>(0x00000004u, 0xccccccccu, 0x5c009c9cu, 0xc00c0074u),
    vec4<u32>(0x00000002u, 0xaaaaaaaau, 0x8e00eeeeu, 0x200200a2u),
    vec4<u32>(0x00000001u, 0xffffffffu, 0xc5005555u, 0x50050093u),
);
fn sample_base(key:SampleKey,domain:u32)->u32 {
    var seed=hash(key.seed^0x51633e2du);
    seed=hash(seed^hash(key.pixel.x+0x68bc21ebu));
    seed=hash(seed^hash(key.pixel.y+0x02e5be93u));
    return hash(seed^hash(domain+0x967a889bu));
}
// Counter domain remains independent of the low-discrepancy profile. Used for
// variable-count alpha candidates, with instance/triangle identity added at hit.
fn sample_seed(key:SampleKey,domain:u32,dimension:u32)->u32 {
    return hash(sample_base(key,domain)^hash(key.index+0x9e3779b9u)^hash(dimension+0x7f4a7c15u));
}
fn sample_permute(value:u32,seed:u32)->u32 {
    var x=value+seed;
    x^=x*0x6c50b47cu; x^=x*0xb82f1e52u;
    x^=x*0xc7afe638u; x^=x*0x8d22f6e6u;
    return x;
}
fn sample_nested(value:u32,seed:u32)->u32 {
    return reverseBits(sample_permute(reverseBits(value),seed));
}
fn sample_combine(seed:u32,value:u32)->u32 {
    return seed^(value+(seed<<6u)+(seed>>2u));
}
fn sample_group_bits(key:SampleKey,domain:u32,group:u32,profile:u32)->vec4<u32> {
    if profile==0u {
        let d=group*4u;
        return vec4<u32>(sample_seed(key,domain,d),sample_seed(key,domain,d+1u),
            sample_seed(key,domain,d+2u),sample_seed(key,domain,d+3u));
    }
    // The same group seed shuffles the index for all four dimensions. Each
    // value then has a distinct nested scramble. Changing index never reseeds.
    let seed=hash(sample_base(key,domain)^hash(group+0x7f4a7c15u));
    var index=sample_nested(key.index,seed); var value=vec4<u32>(0u); var bit=0u;
    loop {
        if (index&1u)!=0u {value^=SAMPLE_DIRECTIONS[bit];}
        index>>=1u; bit++;
        if index==0u || bit==32u {break;}
    }
    return vec4<u32>(sample_nested(value.x,sample_combine(seed,0u)),
        sample_nested(value.y,sample_combine(seed,1u)),sample_nested(value.z,sample_combine(seed,2u)),
        sample_nested(value.w,sample_combine(seed,3u)));
}
fn sample_bits(key:SampleKey,domain:u32,dimension:u32,profile:u32)->u32 {
    return sample_group_bits(key,domain,dimension/4u,profile)[dimension%4u];
}
fn sample_group(key:SampleKey,domain:u32,group:u32,profile:u32)->vec4<f32> {
    return vec4<f32>(sample_group_bits(key,domain,group,profile)>>vec4<u32>(8u))*(1.0/16777216.0);
}
fn sample_1d(key:SampleKey,domain:u32,dimension:u32,profile:u32)->f32 {
    return f32(sample_bits(key,domain,dimension,profile)>>8u)*(1.0/16777216.0);
}
