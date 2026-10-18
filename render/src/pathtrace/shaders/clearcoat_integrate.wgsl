// Specialized coated path uses the canonical layer helper. Original opaque integrate stays byte-stable.
fn integrate_coated(initial:Ray,key:SampleKey)->ThinPathSample {
    var ray=initial;var throughput=vec3<f32>(1.0);var radiance=vec3<f32>(0.0);var previous_pdf=0.0;var previous_delta=false;
    var diffuse_depth=0u;var glossy_depth=0u;
    var albedo=vec4<f32>(0.0);var normal=vec4<f32>(0.0);
    for(var depth=0u;depth<p.settings.y;depth++) {
        var maximum=FAR;if depth==0u {maximum=primary_maximum(ray.direction);}
        let hit=trace_scene(ray,maximum,depth>0u);
        if hit.kind==0u {
            // Display background only affects camera visibility; all secondary rays retain HDR lighting.
            if depth==0u && p.state.w!=0u {return ThinPathSample(vec4<f32>(0.0),albedo,normal,0u);}
            var weight=1.0;if depth>0u && !previous_delta {weight=power_heuristic(previous_pdf,environment_probability()*environment_pdf(ray.direction));}
            var visible_direction=ray.direction;
            if depth==0u {visible_direction=grounded_background_direction(ray.origin,ray.direction,p.grounded_dome,p.grounded_center);}
            let physical=thin_endpoint_physical(throughput,environment_radiance(visible_direction));
            if physical.failure_mask!=0u {return thin_failure_sample(albedo,normal,physical.failure_mask);}
            let added=thin_radiance_add(radiance,physical.value,weight);
            if added.failure_mask!=0u {return thin_failure_sample(albedo,normal,added.failure_mask);}
            radiance=added.value;break;
        }
        if hit.kind==2u {
            let light=load_light(hit.light);if dot(cross(light.p1.xyz,light.p2.xyz),-ray.direction)>0.0 {
                var weight=1.0;if depth>0u && !previous_delta {weight=power_heuristic(previous_pdf,emissive_pdf(hit,ray));}
                let physical=thin_endpoint_physical(throughput,light.emission.xyz);
                if physical.failure_mask!=0u {return thin_failure_sample(albedo,normal,physical.failure_mask);}
                let added=thin_radiance_add(radiance,physical.value,weight);
                if added.failure_mask!=0u {return thin_failure_sample(albedo,normal,added.failure_mask);}
                radiance=added.value;
            }break;
        }
        let s=surface(hit,ray);let wo=-ray.direction;
        // Identical accepted primary hit, jitter and alpha domain as beauty; no second trace.
        if depth==0u {
            albedo=vec4<f32>(clamp(s.base,vec3<f32>(0.0),vec3<f32>(1.0)),1.0);
            normal=vec4<f32>(s.normal,0.0);
        }
        if any(s.emission>vec3<f32>(0.0)) {var emission_weight=1.0;if depth>0u && !previous_delta {emission_weight=power_heuristic(previous_pdf,emissive_pdf(hit,ray));}let physical=thin_endpoint_physical(throughput,s.emission);
            if physical.failure_mask!=0u {return thin_failure_sample(albedo,normal,physical.failure_mask);}
            let added=thin_radiance_add(radiance,physical.value,emission_weight);
            if added.failure_mask!=0u {return thin_failure_sample(albedo,normal,added.failure_mask);}
            radiance=added.value;}
        let allow_diffuse=diffuse_depth<p.settings.z;let allow_glossy=glossy_depth<p.settings.w;
        if !allow_diffuse && !allow_glossy {break;}
        let material=load_material(load_instance(hit.instance).header.y);
        let bsdf_state=prepare_smooth_coat(s,wo,CoatScalar(material.coat_factors.x,material.coat_factors.y,material.coat_factors.z,material.coat_tint.xyz),allow_diffuse,allow_glossy);
        if bsdf_state.failure_mask!=0u {return ThinPathSample(vec4<f32>(0.0),albedo,normal,THIN_PATH_BSDF);}
        let group=2u+4u*depth;
        let direct=sample_light(s.position,sample_group(key,SAMPLE_BEAUTY,group,p.sampling.x));
        if direct.pdf>0.0 && any(direct.radiance>vec3<f32>(0.0)) {
            let evaluated=evaluate_smooth_coat(s,bsdf_state,wo,direct.direction);
            if evaluated.failure_mask!=0u {return ThinPathSample(vec4<f32>(0.0),albedo,normal,THIN_PATH_BSDF);}
            let b=evaluated.bsdf;
            var direct_cosine=dot(s.normal,direct.direction);
            if bsdf_state.enabled==2u || bsdf_state.enabled==3u {
                var layer=bsdf_state.rough_layer;
                if bsdf_state.enabled==3u {layer=bsdf_state.rough_pbr.coat;}
                let exact=rough_dot(layer.raw_normal,direct.direction);
                let length_i=sqrt(rough_pair_q46_float(rough_pair_norm_q46(direct.direction)));
                direct_cosine=exact.value/(layer.normal_length*length_i);
                if !exact.valid || (exact.sign>0 && (exact.underflow || direct_cosine<=0.0)) {
                    return thin_failure_sample(albedo,normal,THIN_PATH_NUMERIC);
                }
                direct_cosine=clamp(direct_cosine,0.0,1.0);
            }
            if b.pdf>0.0 && direct_cosine>0.0 {
                let epsilon=max(p.environment.w,max(max(abs(s.position.x),abs(s.position.y)),abs(s.position.z))*2e-6);
                let shadow=shadow_connection(s.position+s.geometric*epsilon,direct,sample_seed(key,SAMPLE_SHADOW_ALPHA,depth));
                if !shadow.valid {return thin_failure_sample(albedo,normal,THIN_PATH_INPUT);}
                let blocked=shadow_scene(shadow.ray,shadow.maximum);
                if !blocked {var weight=1.0;if direct.delta==0u && depth+1u<p.settings.y {weight=power_heuristic(direct.pdf,b.pdf);}let physical=thin_nee_physical(throughput,b.value,direct.radiance,vec3<f32>(1.0),direct_cosine,direct.pdf);
                    if physical.failure_mask!=0u {return thin_failure_sample(albedo,normal,physical.failure_mask);}
                    let added=thin_radiance_add(radiance,physical.value,weight);
                    if added.failure_mask!=0u {return thin_failure_sample(albedo,normal,added.failure_mask);}
                    radiance=added.value;}
            }
        }
        if depth+1u>=p.settings.y {break;}
        let bsdf_sample=sample_group(key,SAMPLE_BEAUTY,group+1u,p.sampling.x);
        let lobe=bsdf_sample.x;let u=bsdf_sample.yz;
        let sampled=sample_smooth_coat(s,bsdf_state,wo,u32(lobe*16777216.0),u);
        if sampled.failure_mask!=0u {return ThinPathSample(vec4<f32>(0.0),albedo,normal,THIN_PATH_BSDF);}
        let b=sampled.sample;let wi=b.direction;
        if b.pdf<=0.0 {break;}
        if b.glossy {glossy_depth++;} else {diffuse_depth++;}
        for(var c=0u;c<3u;c++) {
            let product=thin_bsdf_checked_product(throughput[c],b.weight[c]);
            if product.fault_mask!=0u {return thin_failure_sample(albedo,normal,THIN_PATH_NUMERIC);}
            throughput[c]=product.value;
        }
        previous_pdf=b.pdf;previous_delta=b.delta;
        if !all(throughput<vec3<f32>(1e25)) || !all(throughput>=vec3<f32>(0.0)) {return ThinPathSample(vec4<f32>(0.0),albedo,normal,THIN_PATH_NUMERIC);}
        // The first profile keeps RR inactive until this bounded path ends.
        if all(throughput==vec3<f32>(0.0)) {break;}
        let epsilon=max(p.environment.w,max(max(abs(s.position.x),abs(s.position.y)),abs(s.position.z))*2e-6);
        ray=point_ray(s.position+s.geometric*epsilon,safe_normalize(wi),sample_seed(key,SAMPLE_CONTINUATION_ALPHA,depth));
    }
    return ThinPathSample(vec4<f32>(radiance,1.0),albedo,normal,0u);
}
