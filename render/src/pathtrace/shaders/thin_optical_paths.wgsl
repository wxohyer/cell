// Internal Optical/MIS functions. Not included by the production integrator.
// Depends on the unique RayInterval query, real Surface/BSDF/light functions,
// and the separately tested ThinScalar + ThinBsdf modules. Caller qualification
// supplies the actual closed source, scene Blend restriction and flat geometry.
const THIN_PATH_INPUT:u32=1u;
const THIN_PATH_QUERY:u32=2u;
const THIN_PATH_COINCIDENT:u32=4u;
const THIN_PATH_LIMIT:u32=8u;
const THIN_PATH_NUMERIC:u32=16u;
const THIN_PATH_EVENT:u32=32u;
const THIN_PATH_BSDF:u32=64u;
const THIN_PATH_ACTIVE:u32=1u;
struct ThinMisAnchor {
    position:vec3<f32>,base_log2_pdf:f32,
    depth:u32,sheet_count:u32,log2_q_chain:f32,
    continuous:u32,failure_mask:u32
}
struct ThinOpticalShadow {
    transmittance:vec3<f32>,log2_q_chain:f32,
    sheet_count:u32,bsdf_reachable:u32,depth_truncated:u32,
    blocked:u32,q_support:u32,failure_mask:u32,minimum_cursor:f32
}
struct ThinLog {value:f32,valid:u32}
struct ThinMisPair {weights:vec2<f32>,failure_mask:u32}
fn thin_positive_log2(value:f32)->ThinLog {
    let bits=bitcast<u32>(value);let exponent=(bits>>23u)&255u;let fraction=bits&0x7fffffu;
    if (bits&0x80000000u)!=0u || exponent==255u || (exponent==0u && fraction==0u) {
        return ThinLog(0.0,0u);
    }
    // Integer mantissa survives FTZ; no reciprocal/subnormal float operation.
    if exponent==0u {return ThinLog(log2(f32(fraction))-149.0,1u);}
    return ThinLog(f32(i32(exponent)-127)+log2(1.0+f32(fraction)*(1.0/8388608.0)),1u);
}
fn thin_empty_anchor()->ThinMisAnchor {
    return ThinMisAnchor(vec3<f32>(0.0),0.0,0u,0u,0.0,0u,0u);
}
fn thin_anchor_after_sample(previous:ThinMisAnchor,position:vec3<f32>,depth:u32,
    event:ThinBsdfSample)->ThinMisAnchor {
    var next=thin_empty_anchor();next.failure_mask=previous.failure_mask;
    if event.fault_mask!=0u {next.failure_mask|=THIN_PATH_BSDF;return next;}
    if event.family==3u {
        next=previous;
        let q=thin_positive_log2(event.sample.pdf);
        if q.valid==0u || event.sample.pdf>1.0 || !event.sample.delta {
            next.failure_mask|=THIN_PATH_EVENT;return next;
        }
        if previous.continuous!=0u {
            if previous.sheet_count>=32u {next.failure_mask|=THIN_PATH_LIMIT;return next;}
            next.sheet_count++;next.log2_q_chain+=q.value;
            if !thin_finite(next.log2_q_chain) {next.failure_mask|=THIN_PATH_NUMERIC;}
        }
        return next;
    }
    if event.family>4u && event.family!=THIN_NO_FAMILY {
        next.failure_mask|=THIN_PATH_EVENT;return next;
    }
    // A real unsupported/absorbed sample ends the path without competition.
    if event.sample.pdf==0.0 {return next;}
    // Every real mirror clears continuous competition. All ordinary non-delta
    // events (including rough SS/MS), not merely diffuse, install the full PDF.
    if event.sample.delta {return next;}
    if event.family==THIN_NO_FAMILY && event.sample.pdf==0.0 {return next;}
    let pdf=thin_positive_log2(event.sample.pdf);
    if pdf.valid==0u || !all(vec3<bool>(thin_finite(position.x),thin_finite(position.y),thin_finite(position.z))) {
        next.failure_mask|=THIN_PATH_EVENT;return next;
    }
    next.position=position;next.depth=depth;next.base_log2_pdf=pdf.value;next.continuous=1u;
    return next;
}
fn thin_log_pair(log_nee:f32,log_bsdf:f32)->ThinMisPair {
    if !thin_finite(log_nee) || !thin_finite(log_bsdf) {return ThinMisPair(vec2<f32>(0.0),THIN_PATH_NUMERIC);}
    let delta=2.0*(log_bsdf-log_nee);
    if !thin_finite(delta) {return ThinMisPair(vec2<f32>(0.0),THIN_PATH_NUMERIC);}
    // Tail rounding concerns proposal heuristics only, never physical Tr.
    let tail=exp2(-abs(delta));let small=tail/(1.0+tail);
    if delta>=0.0 {return ThinMisPair(vec2<f32>(small,1.0-small),0u);}
    return ThinMisPair(vec2<f32>(1.0-small,small),0u);
}
fn thin_mis_weights(anchor:ThinMisAnchor,light_pdf:f32,direct_delta:u32,
    shadow:ThinOpticalShadow,max_bounces:u32)->ThinMisPair {
    if anchor.failure_mask!=0u || shadow.failure_mask!=0u {
        return ThinMisPair(vec2<f32>(0.0),anchor.failure_mask|shadow.failure_mask);
    }
    if max_bounces==0u || max_bounces>64u || anchor.depth>=max_bounces
        || anchor.sheet_count>32u || shadow.sheet_count>32u
        || !thin_finite(light_pdf) || thin_bsdf_negative(light_pdf) {
        return ThinMisPair(vec2<f32>(0.0),THIN_PATH_INPUT);
    }
    // Fresh NEE anchors carry zero prior sheets. Endpoint use also includes the
    // anchor's already-traversed chain; neither count nor q may be dropped.
    let sheets=anchor.sheet_count+shadow.sheet_count;
    if sheets>max_bounces-anchor.depth-1u || shadow.depth_truncated!=0u || shadow.blocked!=0u {
        return ThinMisPair(vec2<f32>(0.0),0u);
    }
    let reachable=anchor.depth+1u+sheets<max_bounces && shadow.bsdf_reachable!=0u;
    if direct_delta!=0u || anchor.continuous==0u || !reachable || shadow.q_support==0u {
        return ThinMisPair(vec2<f32>(1.0,0.0),0u);
    }
    if light_pdf==0.0 {return ThinMisPair(vec2<f32>(0.0,1.0),0u);}
    let pl=thin_positive_log2(light_pdf);
    if pl.valid==0u {return ThinMisPair(vec2<f32>(0.0),THIN_PATH_INPUT);}
    let pb=anchor.base_log2_pdf+anchor.log2_q_chain+shadow.log2_q_chain;
    return thin_log_pair(pl.value,pb);
}

fn thin_active_material(m:Material)->bool {return (m.flags.y&THIN_PATH_ACTIVE)!=0u;}
fn thin_optical_shadow(ray:Ray,maximum:f32,anchor_depth:u32,max_bounces:u32)->ThinOpticalShadow {
    var out=ThinOpticalShadow(vec3<f32>(1.0),0.0,0u,0u,0u,0u,1u,0u,0.0);
    // anchor_depth here is the consumed transport depth at this query origin,
    // including any prior straight chain. Fresh NEE origin has no prior chain.
    if !thin_finite(maximum) || maximum<0.0 || max_bounces==0u || max_bounces>64u || anchor_depth>=max_bounces {
        out.failure_mask=THIN_PATH_INPUT;return out;
    }
    var previous=miss(maximum);var has_previous=false;var window=ray_interval_none();
    loop {
        let hit=trace_scene_interval(ray,maximum,true,window);
        if hit.kind==0u {
            out.bsdf_reachable=select(0u,1u,anchor_depth+1u+out.sheet_count<max_bounces);return out;
        }
        if hit.kind==2u {out.transmittance=vec3<f32>(0.0);out.blocked=1u;return out;}
        let inst=load_instance(hit.instance);let m=load_material(inst.header.y);
        if thin_active_material(m) && out.sheet_count>=max_bounces-anchor_depth-1u {
            out.transmittance=vec3<f32>(0.0);out.depth_truncated=1u;return out;
        }
        if has_previous {
            if hit.distance<previous.distance || (hit.instance==previous.instance && hit.triangle==previous.triangle && hit.distance==previous.distance) {
                out.failure_mask=THIN_PATH_QUERY;return out;
            }
            if hit.distance==previous.distance {out.failure_mask=THIN_PATH_COINCIDENT;return out;}
        }
        if !thin_active_material(m) {out.transmittance=vec3<f32>(0.0);out.blocked=1u;return out;}
        if out.sheet_count>=32u {out.failure_mask=THIN_PATH_LIMIT;return out;}
        let s=surface(hit,ray);
        let state=prepare_thin_bsdf(s,-ray.direction,m.extension_factors.x,m.specular_color.w,true,true);
        if state.fault_mask!=0u {out.failure_mask=THIN_PATH_BSDF;return out;}
        out.sheet_count++;
        if all(state.transmission==vec3<f32>(0.0)) {
            out.transmittance=vec3<f32>(0.0);out.blocked=1u;out.q_support=0u;return out;
        }
        let q=thin_positive_log2(state.probability.w);
        if q.valid==0u {out.failure_mask=THIN_PATH_NUMERIC;return out;}
        out.log2_q_chain+=q.value;
        if !thin_finite(out.log2_q_chain) {out.failure_mask=THIN_PATH_NUMERIC;return out;}
        for(var c=0u;c<3u;c++) {
            let product=thin_bsdf_checked_product(out.transmittance[c],state.transmission[c]);
            out.transmittance[c]=product.value;
            if product.fault_mask!=0u {out.failure_mask|=THIN_PATH_NUMERIC;}
        }
        if out.failure_mask!=0u {return out;}
        // Exact zero contribution needs no subsequent material/query work.
        // This is distinct from a positive product that underflowed above.
        if all(out.transmittance==vec3<f32>(0.0)) {out.blocked=1u;return out;}
        previous=hit;has_previous=true;out.minimum_cursor=hit.distance;
        window=RayInterval(hit.distance,hit.instance,hit.triangle,hit.distance);
    }
    // Validator requires a typed tail return; never turn an unexpected fallthrough clear.
    out.failure_mask|=THIN_PATH_QUERY;return out;
}
// Rebuild the old emissive PDF query at the continuous anchor. The endpoint's
// true position is supplied by its hit ray; no last-sheet distance enters PL.
fn thin_anchor_emissive_pdf(anchor:ThinMisAnchor,endpoint:Hit,endpoint_ray:Ray)->f32 {
    let position=endpoint_ray.origin+endpoint.distance*endpoint_ray.direction;
    let distance=dot(position-anchor.position,endpoint_ray.direction);
    if !thin_finite(distance) || distance<=0.0 {return 0.0;}
    // Preserve the connection's original direction/solid-angle measure, including
    // the first legacy surface offset approximation. Never renormalize delta.
    let ray=point_ray(anchor.position,endpoint_ray.direction,endpoint_ray.alpha_seed);
    var hit=endpoint;hit.distance=distance;return emissive_pdf(hit,ray);
}
struct ThinEndpointWeight {value:f32,failure_mask:u32}
fn thin_bsdf_endpoint_weight(anchor:ThinMisAnchor,light_pdf:f32,max_bounces:u32)->ThinEndpointWeight {
    if anchor.failure_mask!=0u {return ThinEndpointWeight(0.0,anchor.failure_mask);}
    if !thin_finite(light_pdf) || thin_bsdf_negative(light_pdf) {return ThinEndpointWeight(0.0,THIN_PATH_INPUT);}
    // A mirror/all-delta path has no NEE competition and retains full emission.
    // This endpoint contract differs from NEE-only pair.x on an empty anchor.
    if anchor.continuous==0u {return ThinEndpointWeight(1.0,0u);}
    if max_bounces==0u || max_bounces>64u || anchor.depth>=max_bounces || anchor.sheet_count>32u {
        return ThinEndpointWeight(0.0,THIN_PATH_INPUT);
    }
    if anchor.sheet_count>=max_bounces-anchor.depth-1u {return ThinEndpointWeight(0.0,0u);}
    let empty=ThinOpticalShadow(vec3<f32>(1.0),0.0,0u,1u,0u,0u,1u,0u,0.0);
    let pair=thin_mis_weights(anchor,light_pdf,0u,empty,max_bounces);
    return ThinEndpointWeight(pair.weights.y,pair.failure_mask);
}
