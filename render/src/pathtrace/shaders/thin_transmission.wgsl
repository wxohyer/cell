// Independent T2a math only. Not included in the production opaque integrator.
// Scalar unpolarized convention: average interface s/p before the sheet series.
struct ThinScalarPair { reflection:f32, transmission:f32, valid:u32 }
struct ThinFourPmf { bins:vec4<u32>, valid:u32 }
const THIN_SELECTOR_BINS:u32=16777216u;
const THIN_NO_FAMILY:u32=0xffffffffu;

fn thin_finite(value:f32)->bool {
    return (bitcast<u32>(value)&0x7f800000u)!=0x7f800000u;
}
fn thin_positive_bits(value:f32)->bool {
    let bits=bitcast<u32>(value);
    return (bits&0x80000000u)==0u && (bits&0x7fffffffu)!=0u;
}
fn thin_scalar_fresnel(ior:f32,signed_cosine:f32)->ThinScalarPair {
    if !thin_finite(ior) || !thin_finite(signed_cosine)
        || !(ior==0.0 || (ior>=1.0 && ior<=4.0)) || abs(signed_cosine)>1.0 {
        return ThinScalarPair(0.0,0.0,0u);
    }
    // The existing IOR-zero marker means infinite-IOR reflection, not eta=1.
    if ior==0.0 {return ThinScalarPair(1.0,0.0,1u);}
    // Index matching must precede the grazing branch: eta=1,c=0 is no interface.
    if ior==1.0 {return ThinScalarPair(0.0,1.0,1u);}
    let c=abs(signed_cosine);
    if c==0.0 {return ThinScalarPair(1.0,0.0,1u);}
    let inverse=1.0/ior;
    let difference=(1.0-inverse)*(1.0+inverse);
    let ct=sqrt(difference+(c*inverse)*(c*inverse));
    let a_s=c*inverse;let b_s=ct;
    let a_p=c;let b_p=ct*inverse;
    let denominator_s=a_s+b_s;let denominator_p=a_p+b_p;
    if denominator_s<=0.0 || denominator_p<=0.0 {
        return ThinScalarPair(0.0,0.0,0u);
    }
    // Rationalize the near-equal amplitudes. At eta just above one, direct
    // a-b cancellation failed the frozen small-coefficient relative gate.
    var amplitude_s=(a_s-b_s)/denominator_s;
    if abs(a_s-b_s)<=0.5*denominator_s {
        amplitude_s=-difference/(denominator_s*denominator_s);
    }
    let inverse_squared=inverse*inverse;
    var amplitude_p=(a_p-b_p)/denominator_p;
    if abs(a_p-b_p)<=0.5*denominator_p {
        amplitude_p=difference*(c*c*(1.0+inverse_squared)-inverse_squared)
            /(denominator_p*denominator_p);
    }
    let r_s=amplitude_s*amplitude_s;let r_p=amplitude_p*amplitude_p;
    let reflection=0.5*(r_s+r_p);
    // Independent U retains positive grazing residuals when rounded F is one.
    var u_s=1.0-r_s;var u_p=1.0-r_p;
    // Complement is stable when U>=1/2; independent U is required only at
    // higher reflection, where subtracting rounded R could erase grazing T.
    if r_s>0.5 {u_s=4.0*(a_s/denominator_s)*(b_s/denominator_s);}
    if r_p>0.5 {u_p=4.0*(a_p/denominator_p)*(b_p/denominator_p);}
    let transmission=0.5*(u_s+u_p);
    if !thin_finite(reflection) || !thin_finite(transmission)
        || reflection<0.0 || reflection>1.0 || transmission<0.0 || transmission>1.0 {
        // Invalid candidates remain invalid. Preserve their actual values for
        // the standalone raw diagnostic rather than masking the failed range.
        return ThinScalarPair(reflection,transmission,0u);
    }
    // valid checks parameter domain and finite results; it is not an FTZ or
    // relative-error certificate for every representable grazing cosine.
    return ThinScalarPair(reflection,transmission,1u);
}

// Exact common power-of-two proposal scaling. Caller supplies shift=127-maxExp
// in [-127,126]; the greatest normal weight maps to [1,2), sum stays below 8.
// Tiny derived proposal values can be zero here; ORIGINAL input bits continue
// to own positive support and a minimum selector bin in thin_four_pmf.
fn thin_scaled_weight(value:f32,shift:i32)->f32 {
    let bits=bitcast<u32>(value)&0x7fffffffu;
    if bits==0u {return 0.0;}
    let exponent=i32((bits>>23u)&0xffu);let mantissa=bits&0x7fffffu;
    if exponent>0 {
        let shifted_exponent=exponent+shift;
        if shifted_exponent<=0 {return 0.0;} // less than minNormal; far below half a u24 bin
        return bitcast<f32>((u32(shifted_exponent)<<23u)|mantissa);
    }
    let power=shift-149;
    // Even the largest subnormal mantissa here is <2^23. If power<-126,
    // scaled value <2^-104 and its expected u24 mass <2^-80. Keep support below.
    if power < -126 {return 0.0;}
    let scale=bitcast<f32>(u32(power+127)<<23u);
    return f32(mantissa)*scale;
}
fn thin_sheet_coefficients(ior:f32,signed_cosine:f32)->ThinScalarPair {
    let single=thin_scalar_fresnel(ior,signed_cosine);
    if single.valid==0u {return single;}
    let denominator=1.0+single.reflection;
    return ThinScalarPair(2.0*single.reflection/denominator,
        single.transmission/denominator,1u);
}

// Pure proposal masses. Physical coefficients are never replaced by these bins.
// Input nonzero bit support survives a scaled tiny weight rounding to zero.
// A multi-family all-subnormal maximum is explicitly unsupported, rather than pretending
// the possibly FTZ division produced a normalized distribution.
fn thin_four_pmf(weights:vec4<f32>)->ThinFourPmf {
    var remaining_families=0u;
    for(var i=0u;i<4u;i++) {
        let bits=bitcast<u32>(weights[i]);
        if !thin_finite(weights[i]) || ((bits&0x80000000u)!=0u && (bits&0x7fffffffu)!=0u) {
            return ThinFourPmf(vec4<u32>(0u),0u);
        }
        if thin_positive_bits(weights[i]) {remaining_families++;}
    }
    if remaining_families==0u {return ThinFourPmf(vec4<u32>(0u),1u);}
    var counts=vec4<u32>(0u);
    if remaining_families==1u {
        for(var i=0u;i<4u;i++) {
            if thin_positive_bits(weights[i]) {counts[i]=THIN_SELECTOR_BINS;}
        }
        return ThinFourPmf(counts,1u);
    }
    let weight_bits=bitcast<vec4<u32>>(weights)&vec4<u32>(0x7fffffffu);
    let maximum=max(max(weight_bits.x,weight_bits.y),max(weight_bits.z,weight_bits.w));
    let maximum_exponent=i32((maximum>>23u)&0xffu);
    if maximum_exponent==0 {
        return ThinFourPmf(vec4<u32>(0u),0u);
    }
    let shift=127-maximum_exponent;
    let scaled=vec4<f32>(thin_scaled_weight(weights.x,shift),thin_scaled_weight(weights.y,shift),
        thin_scaled_weight(weights.z,shift),thin_scaled_weight(weights.w,shift));
    let total=scaled.x+scaled.y+scaled.z+scaled.w;
    if !thin_finite(total) || total<=0.0 {return ThinFourPmf(vec4<u32>(0u),0u);}
    var remaining=THIN_SELECTOR_BINS;
    for(var i=0u;i<4u;i++) {
        if !thin_positive_bits(weights[i]) {continue;}
        remaining_families--;
        var count=remaining;
        if remaining_families>0u {
            let expected=u32(round((scaled[i]/total)*f32(THIN_SELECTOR_BINS)));
            count=clamp(expected,1u,remaining-remaining_families);
        }
        counts[i]=count;remaining-=count;
    }
    return ThinFourPmf(counts,1u);
}
fn thin_four_select(pmf:ThinFourPmf,selector:u32)->u32 {
    if pmf.valid==0u || selector>=THIN_SELECTOR_BINS {return THIN_NO_FAMILY;}
    var end=0u;
    for(var i=0u;i<4u;i++) {
        end+=pmf.bins[i];
        if selector<end {return i;}
    }
    return THIN_NO_FAMILY;
}
