// Linear material factors and vertex colors; sRGB base texture sampling performs decoding.
struct TextureCoordinates { offset_scale: vec4<f32>, rotation_uv: vec4<f32> }
struct Material {
    color: vec4<f32>,
    params: vec4<f32>,
    factors: vec4<f32>,
    emission: vec4<f32>,
    map_flags: vec4<u32>,
    coordinates: array<TextureCoordinates, 7>,
    extension_factors:vec4<f32>, specular_f0:vec4<f32>, specular_map_flags:vec4<u32>,
    coat_factors:vec4<f32>, coat_tint:vec4<f32>, transmission:vec4<f32>, volume:vec4<f32>,volume_log:vec4<f32>,
}
@group(1) @binding(0) var<uniform> material: Material;
@group(1) @binding(1) var base_texture: texture_2d<f32>;
@group(1) @binding(2) var base_sampler: sampler;
@group(1) @binding(3) var mr_texture: texture_2d<f32>;
@group(1) @binding(4) var mr_sampler: sampler;
@group(1) @binding(5) var normal_texture: texture_2d<f32>;
@group(1) @binding(6) var normal_sampler: sampler;
@group(1) @binding(7) var ao_texture: texture_2d<f32>;
@group(1) @binding(8) var ao_sampler: sampler;
@group(1) @binding(9) var emissive_texture: texture_2d<f32>;
@group(1) @binding(10) var emissive_sampler: sampler;
@group(1) @binding(11) var specular_weight_texture:texture_2d<f32>;
@group(1) @binding(12) var specular_weight_sampler:sampler;
@group(1) @binding(13) var specular_color_texture:texture_2d<f32>;
@group(1) @binding(14) var specular_color_sampler:sampler;
struct RasterDielectricSpecular { f0:vec3<f32>,f90:f32 }
fn raster_fresnel(f0:vec3<f32>,f90:vec3<f32>,cosine:f32)->vec3<f32> {
    return f0+(f90-f0)*pow(1.0-clamp(cosine,0.0,1.0),5.0);
}
fn raster_coat_fresnel(cosine:f32)->f32 {
    return material.coat_factors.z+(material.coat_factors.w-material.coat_factors.z)*pow(1.0-clamp(cosine,0.0,1.0),5.0);
}
fn raster_coat_base_scale(nc:vec3<f32>,v:vec3<f32>,l:vec3<f32>)->vec3<f32> {
    let tint=material.coat_tint.rgb;
    return vec3<f32>(1.0-material.coat_factors.x)+material.coat_factors.x*tint*tint
        *(1.0-raster_coat_fresnel(abs(dot(nc,v))))*(1.0-raster_coat_fresnel(abs(dot(nc,l))));
}
fn raster_coat_outgoing_scale(nc:vec3<f32>,v:vec3<f32>)->vec3<f32> {
    let tint=material.coat_tint.rgb;
    return vec3<f32>(1.0-material.coat_factors.x)+material.coat_factors.x*tint*tint*(1.0-raster_coat_fresnel(abs(dot(nc,v))));
}
struct SkinPalette { matrices: array<mat4x4<f32>, 256> }
@group(2) @binding(0) var<uniform> skin_palette: SkinPalette;
struct VertexInput {
    @location(0) position: vec3<f32>,
    @location(1) color: vec4<f32>,
    @location(2) uv0: vec2<f32>,
    @location(3) uv1: vec2<f32>,
    @location(4) uv2: vec2<f32>,
    @location(5) uv3: vec2<f32>,
    @location(6) world0: vec4<f32>,
    @location(7) world1: vec4<f32>,
    @location(8) world2: vec4<f32>,
    @location(9) world3: vec4<f32>,
    @location(10) normal: vec3<f32>,
    @location(11) tangent: vec4<f32>,
    @location(12) normal0: vec4<f32>,
    @location(13) normal1: vec4<f32>,
    @location(14) normal2: vec4<f32>,
    @location(15) influences: vec4<u32>,
}
struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) color: vec4<f32>,
    @location(1) uv01: vec4<f32>,
    @location(2) uv23: vec4<f32>,
    @location(3) world: vec3<f32>,
    @location(4) normal: vec3<f32>,
    @location(5) tangent: vec4<f32>,
    @location(6) @interpolate(flat) receive_shadow:f32,
    @location(7) section_distance: f32,
}
// Rigid pages reuse the skin binding as a flat array of seven vec4 columns per
// Instance. Ordinary skinning only accepts joint indices below 256.
fn rigid_column(i: u32) -> vec4<f32> {
    return skin_palette.matrices[i / 4u][i % 4u];
}
@vertex fn vs_main(vertex: VertexInput) -> VertexOutput {
    var input = vertex;
    var output: VertexOutput;
    var skin: mat4x4<f32>;
    if input.influences.x == 0xffffffffu {
        let first = input.influences.y * 7u;
        input.world0 = rigid_column(first);
        input.world1 = rigid_column(first + 1u);
        input.world2 = rigid_column(first + 2u);
        input.world3 = rigid_column(first + 3u);
        input.normal0 = rigid_column(first + 4u);
        input.normal1 = rigid_column(first + 5u);
        input.normal2 = rigid_column(first + 6u);
        skin = mat4x4<f32>(1.,0.,0.,0., 0.,1.,0.,0., 0.,0.,1.,0., 0.,0.,0.,1.);
    } else {
        let joints = input.influences & vec4<u32>(65535u);
        let weights = vec4<f32>(input.influences >> vec4<u32>(16u)) / 65535.0;
        skin = skin_palette.matrices[joints.x] * weights.x
            + skin_palette.matrices[joints.y] * weights.y
            + skin_palette.matrices[joints.z] * weights.z
            + skin_palette.matrices[joints.w] * weights.w;
    }
    let world = mat4x4<f32>(vec4<f32>(input.world0.xyz, 0.0), vec4<f32>(input.world1.xyz, 0.0),
        vec4<f32>(input.world2.xyz, 0.0), vec4<f32>(input.world3.xyz, 1.0));
    let local_position = skin * vec4<f32>(input.position, 1.0);
    let local_normal = mat3x3<f32>(skin[0].xyz, skin[1].xyz, skin[2].xyz) * input.normal;
    var authored_tangent=input.tangent;
    if material.coat_tint.w>0.0 && dot(authored_tangent.xyz,authored_tangent.xyz)<1e-16 {
        authored_tangent=vec4<f32>(1.0,0.0,0.0,1.0);
    }
    let local_tangent = mat3x3<f32>(skin[0].xyz, skin[1].xyz, skin[2].xyz) * authored_tangent.xyz;
    output.position = camera.view_projection * world * local_position;
    output.world = (world * local_position).xyz;
    output.section_distance = dot(vec4<f32>(output.world, 1.0),
        vec4<f32>(input.world0.w, input.world1.w, input.world2.w, input.world3.w));
    output.normal = mat3x3<f32>(input.normal0.xyz,input.normal1.xyz,input.normal2.xyz) * local_normal;
    output.tangent = vec4<f32>((world * vec4<f32>(local_tangent,0.0)).xyz, authored_tangent.w * input.normal0.w);
    output.color = input.color;
    output.receive_shadow=input.normal1.w;
    output.uv01 = vec4<f32>(input.uv0, input.uv1);
    output.uv23 = vec4<f32>(input.uv2, input.uv3);
    return output;
}
fn unit(v: vec3<f32>, fallback: vec3<f32>) -> vec3<f32> {
    let d = dot(v,v); if d > 1e-20 { return v * inverseSqrt(d); } return fallback;
}
// Normalized full-sphere wrapped cosine: integral is PI*(1+w)^2.
// The authored length maps to w in [0,1]; real thickness is not inferred.
fn raster_subsurface_cosine(nl:f32)->vec3<f32> {
 let path=material.volume.xyz*(1.0-material.volume_log.w);
 let wrap=path/(path+vec3<f32>(1.0));
 return max(vec3<f32>(nl)+wrap,vec3<f32>(0.0))/((vec3<f32>(1.0)+wrap)*(vec3<f32>(1.0)+wrap));
}
fn brdf(n: vec3<f32>, nc:vec3<f32>, v: vec3<f32>, l: vec3<f32>, base: vec3<f32>, metallic: f32, roughness: f32, dielectric:RasterDielectricSpecular,tangent:vec4<f32>) -> vec3<f32> {
    let nl = max(dot(n,l),0.0); let nv = max(dot(n,v),0.0001);
    let h=unit(v+l,n); let nh=max(dot(n,h),0.0); let vh=max(dot(v,h),0.0);
    let alpha=max(roughness*roughness,0.0001);let a2=alpha*alpha;
    var d=a2/max(3.14159265359*pow(nh*nh*(a2-1.0)+1.0,2.0),1e-12);
    var visibility=0.5/max(nl*sqrt(nv*nv*(1.0-a2)+a2)+nv*sqrt(nl*nl*(1.0-a2)+a2),1e-7);
    if material.coat_tint.w>0.0 {
        let frame=anisotropic_frame(n,tangent,material.params.y);let local=transpose(frame);
        let axes=anisotropic_axes(roughness,material.coat_tint.w);
        d=anisotropic_d(local*h,axes);
        let lv=local*v;let ll=local*l;
        let vv=axes*lv.xy;let vl=axes*ll.xy;
        // Height-correlated visibility preserves raster's existing isotropic limit.
        visibility=0.5/max(nl*sqrt(nv*nv+dot(vv,vv))+nv*sqrt(nl*nl+dot(vl,vl)),1e-7);
    }
    let f0=mix(dielectric.f0,base,metallic);
    let f90=mix(vec3<f32>(dielectric.f90),vec3<f32>(1.0),metallic);
    let f=raster_fresnel(f0,f90,vh);
    let max_f=max(max(f.x,f.y),f.z);
    var diffuse=vec3<f32>(1.0-max_f)*(1.0-metallic)*base/3.14159265359;
    if material.specular_f0.w>0.0 {diffuse=(vec3<f32>(1.0)-f)*(1.0-metallic)*base/3.14159265359;}
    if material.transmission.x>0.0 {diffuse*=1.0-material.transmission.x;}
    var result=(diffuse+f*d*visibility)*nl;
    if material.specular_map_flags.z==2u {
        let wrapped=raster_subsurface_cosine(dot(n,l));
        // One convex replacement of the diffuse irradiance, retaining the
        // original bounded dielectric share; never add an extra diffuse lobe.
        result=diffuse*mix(vec3<f32>(nl),wrapped,material.volume.w)+f*d*visibility*nl;
    }
    if material.coat_factors.x>0.0 {
        result*=raster_coat_base_scale(nc,v,l);
        let cl=max(dot(nc,l),0.0);let cv=max(dot(nc,v),0.0001);
        if cl>0.0 {
            let ch=max(dot(nc,h),0.0);let ca=max(material.coat_factors.y*material.coat_factors.y,0.0001);let ca2=ca*ca;
            let cd=ca2/max(3.14159265359*pow(ch*ch*(ca2-1.0)+1.0,2.0),1e-12);
            let cg=0.5/max(cl*sqrt(cv*cv*(1.0-ca2)+ca2)+cv*sqrt(cl*cl*(1.0-ca2)+ca2),1e-7);
            result+=vec3<f32>(material.coat_factors.x*raster_coat_fresnel(vh)*cd*cg*cl);
        }
    }
    return raster_sheen_direct(n,v,l,result);
}
// A pixel covers a distribution of surface slopes, not a single normal.
// Add a bounded pixel footprint to GGX alpha^2 (perceptual roughness^4).
// On a constant normal the authored lobe and mip choice are unchanged.
fn footprint_roughness(n: vec3<f32>, roughness: f32) -> f32 {
    let dx = dpdx(n);
    let dy = dpdy(n);
    let variance = min((dot(dx,dx) + dot(dy,dy)) / 6.0, 0.01);
    let alpha = roughness * roughness;
    return sqrt(sqrt(min(alpha * alpha + variance, 1.0)));
}

// Split-sum multiple-scattering estimate for the conducting fraction only.
// The missing single-scatter energy returns through the broad irradiance
// lobe, not via a gain on sharp reflections. F_avg integrates Schlick over
// a cosine hemisphere. A white conductor in a white furnace approaches 1.
fn conductor_bounce(color: vec3<f32>, ab: vec2<f32>) -> vec3<f32> {
    let f0 = clamp(color, vec3<f32>(0.0), vec3<f32>(1.0));
    let single = clamp(f0 * ab.x + ab.y, vec3<f32>(0.0), vec3<f32>(1.0));
    let escape = clamp(ab.x + ab.y, 0.0, 1.0);
    let average = f0 + (vec3<f32>(1.0) - f0) / 21.0;
    let repeat = (1.0 - escape) * average;
    let bounce = single * repeat / max(vec3<f32>(1.0) - repeat, vec3<f32>(0.0001));
    return min(bounce, vec3<f32>(1.0) - single);
}

// Existing split-sum environment approximation, extended with colored F0/F90.
// The coat uses its own roughness/reflection frame; neither is a delta integral.
fn studio_ibl(n:vec3<f32>,nc:vec3<f32>,v:vec3<f32>,base:vec3<f32>,metallic:f32,roughness:f32,dielectric:RasterDielectricSpecular,tangent:vec4<f32>)->vec3<f32> {
    let nv=max(dot(n,v),0.0);
    let f0=mix(dielectric.f0,base,metallic);let f90=mix(vec3<f32>(dielectric.f90),vec3<f32>(1.0),metallic);
    let fresnel=f0+(max(f90*(1.0-roughness),f0)-f0)*pow(1.0-nv,5.0);
    let diffuse=textureSampleLevel(studio_diffuse,studio_sampler,studio_direction(n),0.0).rgb;
    var radiance=textureSampleLevel(studio_radiance,studio_sampler,studio_direction(reflect(-v,n)),roughness*6.0).rgb;
    if material.coat_tint.w>0.0 {
        // Five filtered footprint taps approximate an elliptical environment lobe.
        // This is not a Monte Carlo path integral or anisotropic prefilter.
        let frame=anisotropic_frame(n,tangent,material.params.y);
        let axes=anisotropic_axes(roughness,material.coat_tint.w);
        let spread=axes.x-axes.y;let mip=sqrt(axes.y)*6.0;
        radiance=0.4*textureSampleLevel(studio_radiance,studio_sampler,studio_direction(reflect(-v,n)),mip).rgb;
        for(var tap=0u;tap<4u;tap++) {
            let positions=array<f32,4>(-1.0,-0.5,0.5,1.0);
            let weights=array<f32,4>(0.1,0.2,0.2,0.1);
            let h=normalize(n+frame[0]*(spread*positions[tap]));
            radiance+=weights[tap]*textureSampleLevel(studio_radiance,studio_sampler,studio_direction(reflect(-v,h)),mip).rgb;
        }
    }
    let fit=roughness*vec4<f32>(-1.0,-0.0275,-0.572,0.022)+vec4<f32>(1.0,0.0425,1.04,-0.04);
    let a=min(fit.x*fit.x,exp2(-9.28*nv))*fit.x+fit.y;let ab=vec2<f32>(-1.04,1.04)*a+fit.zw;
    var specular=radiance*max(f0*ab.x+f90*ab.y,vec3<f32>(0.0));
    if camera.forward.w > 0.5 && metallic > 0.0 {
        specular += metallic * diffuse * conductor_bounce(base, ab);
    }
    let fm=max(max(fresnel.x,fresnel.y),fresnel.z);
    var diffuse_base=vec3<f32>(1.0-fm)*(1.0-metallic)*base*diffuse;
    if material.specular_f0.w>0.0 {diffuse_base=(vec3<f32>(1.0)-fresnel)*(1.0-metallic)*base*diffuse;}
    if material.transmission.x>0.0 {diffuse_base*=1.0-material.transmission.x;}
    var result=diffuse_base+specular;
    if material.specular_map_flags.z==2u {
        let back=textureSampleLevel(studio_diffuse,studio_sampler,studio_direction(-n),0.0).rgb;
        let path=material.volume.xyz*(1.0-material.volume_log.w);
        let wrap=path/(path+vec3<f32>(1.0));
        let back_weight=wrap*wrap/((vec3<f32>(1.0)+wrap)*(vec3<f32>(1.0)+wrap));
        let scatter_irradiance=mix(diffuse,back,back_weight);
        let scatter_base=(vec3<f32>(1.0)-fresnel)*(1.0-metallic)*base*scatter_irradiance;
        result=mix(diffuse_base,scatter_base,material.volume.w)+specular;
    }
    if material.coat_factors.x>0.0 {
        let cv=max(dot(nc,v),0.0);let cr=material.coat_factors.y;
        result*=raster_coat_outgoing_scale(nc,v);
        let coat_radiance=textureSampleLevel(studio_radiance,studio_sampler,studio_direction(reflect(-v,nc)),cr*6.0).rgb;
        let cf=cr*vec4<f32>(-1.0,-0.0275,-0.572,0.022)+vec4<f32>(1.0,0.0425,1.04,-0.04);
        let ca=min(cf.x*cf.x,exp2(-9.28*cv))*cf.x+cf.y;let cab=vec2<f32>(-1.04,1.04)*ca+cf.zw;
        let spec=max(material.coat_factors.z*cab.x+material.coat_factors.w*cab.y,0.0);
        result+=material.coat_factors.x*coat_radiance*spec;
    }
    return raster_sheen_ibl(n,v,result)*camera.studio.x;
}
// Binding transforms apply equally to mesh UVs and generated MatCap coordinates.
fn transform_uv(uv: vec2<f32>, index: u32) -> vec2<f32> {
    let coordinates = material.coordinates[index];
    let scaled = uv * coordinates.offset_scale.zw;
    let rotation = coordinates.rotation_uv.xy;
    return coordinates.offset_scale.xy + vec2<f32>(
        rotation.x * scaled.x - rotation.y * scaled.y,
        rotation.y * scaled.x + rotation.x * scaled.y);
}
fn texture_uv(input: VertexOutput, index: u32) -> vec2<f32> {
    let all_uv = array<vec2<f32>, 4>(input.uv01.xy, input.uv01.zw, input.uv23.xy, input.uv23.zw);
    return transform_uv(all_uv[u32(material.coordinates[index].rotation_uv.z)], index);
}
fn raster_dielectric_specular(input:VertexOutput)->RasterDielectricSpecular {
    var weight=material.extension_factors.y;
    if material.specular_map_flags.x>0u {
        weight*=textureSample(specular_weight_texture,specular_weight_sampler,texture_uv(input,5u)).a;
    }
    var f0=material.specular_f0.rgb;
    if material.specular_map_flags.y>0u {
        f0*=textureSample(specular_color_texture,specular_color_sampler,texture_uv(input,6u)).rgb;
    }
    // A matched finite IOR has no dielectric interface at any angle. Keep the
    // separate metallic F90 mixing in the BRDF/IBL callers unchanged.
    let f90=select(weight,0.0,material.extension_factors.w==1.0);
    return RasterDielectricSpecular(min(f0,vec3<f32>(1.0))*weight,f90);
}
struct ShadedMaterial { color: vec4<f32>, coverage_alpha: f32 }
// xyz points toward the emitter; w contains distance and cone attenuation.
fn incident_light(light: Light, world: vec3<f32>, n: vec3<f32>) -> vec4<f32> {
    var l = -light.direction_range.xyz;
    var attenuation = 1.0;
    if light.position_kind.w > 0.0 {
        let delta = light.position_kind.xyz-world;
        let d2 = max(dot(delta,delta),0.0001);
        l = unit(delta,n); attenuation = 1.0/d2;
        if light.direction_range.w > 0.0 {
            attenuation *= clamp(1.0-pow(sqrt(d2)/light.direction_range.w,4.0),0.0,1.0);
        }
        if light.position_kind.w > 1.5 {
            let angle = dot(-l, light.direction_range.xyz);
            let cone_width = light.cone.x-light.cone.y;
            if cone_width < 0.00001 {
                // Valid very narrow cones may collapse to one f32 cosine; retain a hard beam.
                attenuation *= select(0.0, 1.0, angle >= light.cone.y-0.000001);
            } else {
                attenuation *= clamp((angle-light.cone.y)/cone_width,0.0,1.0);
            }
        }
    }
    return vec4<f32>(l, attenuation);
}
fn shade_material(input: VertexOutput, front: bool) -> ShadedMaterial {
    // With no authored normals glTF calls for flat faces, not averaged smoothing across edges.
    // WebGPU screen Y points down, hence dy x dx. Evaluate derivatives before alpha discard.
    let geometric = unit(cross(dpdy(input.world),dpdx(input.world)),vec3<f32>(0.0,0.0,1.0));
    var color = material.color * input.color;
    let flat_color = camera.settings.x == 2.0;
    if material.emission.w != 2.0 {
        if !flat_color {
            color *= textureSample(base_texture, base_sampler, texture_uv(input, 0u));
        } else if material.params.w != 0.0 {
            color.a *= textureSample(base_texture, base_sampler, texture_uv(input, 0u)).a;
        }
    }
    var alpha = 1.0;
    if material.params.w == 2.0 { alpha = color.a; }
    var radiance = color.rgb;
    if !flat_color && material.emission.w == 2.0 {
        var matcap_normal = geometric;
        if dot(input.normal, input.normal) > 1e-20 {
            matcap_normal = unit(input.normal, geometric);
            if !front { matcap_normal = -matcap_normal; }
        }
        // Inverse projection columns provide camera right/up in world space; normalize away
        // projection scale. The canonical top-left texture origin flips view-space normal Y.
        let right = unit(camera.inverse[0].xyz, vec3<f32>(1.0, 0.0, 0.0));
        let up = unit(camera.inverse[1].xyz, vec3<f32>(0.0, 1.0, 0.0));
        let matcap_uv = vec2<f32>(0.5 + 0.5 * dot(matcap_normal, right),
                                 0.5 - 0.5 * dot(matcap_normal, up));
        radiance = textureSample(base_texture, base_sampler, transform_uv(matcap_uv, 0u)).rgb * color.rgb;
    } else if camera.settings.x == 1.0 && material.emission.w > 0.0 {
        var n = geometric;
        if dot(input.normal,input.normal) > 1e-20 { n = unit(input.normal,geometric); if !front { n = -n; } }
        let coat_normal=n;
        let dielectric=raster_dielectric_specular(input);
        let uv_mr = texture_uv(input, 1u);
        let uv_normal = texture_uv(input, 2u);
        let uv_ao = texture_uv(input, 3u);
        let uv_emissive = texture_uv(input, 4u);
        var metallic = material.factors.x;
        var roughness = material.factors.y;
        var ao = 1.0;
        if material.map_flags.x > 0u {
            let mr = textureSample(mr_texture, mr_sampler, uv_mr);
            roughness = roughness * mr.g;
            metallic = metallic * mr.b;
        }
        if material.map_flags.y > 0u {
            let map_normal = textureSample(normal_texture, normal_sampler, uv_normal).xyz * 2.0 - vec3<f32>(1.0);
            let t = unit(input.tangent.xyz, vec3<f32>(1.0, 0.0, 0.0));
            let b = unit(cross(n, t) * input.tangent.w, vec3<f32>(0.0, 1.0, 0.0));
            n = unit((t * map_normal.x + b * map_normal.y) * material.factors.z + n * map_normal.z, n);
        }
        // Uniform per view; evaluate derivatives before alpha/section discard.
        // Preserve the source roughness for thin/solid transmission filtering.
        var reflection_roughness = roughness;
        if camera.forward.w > 0.5 {
            reflection_roughness = footprint_roughness(n, roughness);
        }
        if material.map_flags.z > 0u {
            ao = mix(1.0, textureSample(ao_texture, ao_sampler, uv_ao).r, material.factors.w);
        }
        var emission = material.emission.rgb;
        if material.map_flags.w > 0u { emission = emission * textureSample(emissive_texture, emissive_sampler, uv_emissive).rgb; }
        var v = unit(-camera.forward.xyz,n);
        if camera.eye.w > 0.0 { v = unit(camera.eye.xyz-input.world,n); }
        let coat_scale=raster_coat_outgoing_scale(coat_normal,v);
        var emission_scale=vec3<f32>(1.0);
        if material.coat_factors.x>0.0 {
            emission_scale=vec3<f32>(1.0-material.coat_factors.x)+material.coat_factors.x*material.coat_tint.rgb*(1.0-raster_coat_fresnel(abs(dot(coat_normal,v))));
        }
        var sheen_scale=1.0;
        if material.specular_map_flags.z==1u && dot(n,v)>0.0 {sheen_scale=sheen_base_scale(material.volume_log.xyz,sheen_coefficients(dot(n,v),material.volume_log.w));}
        emission_scale*=sheen_scale;
        radiance=color.rgb*(0.03*ao)*(1.0-material.transmission.x)*coat_scale*sheen_scale+emission*emission_scale;
        if camera.studio.w > 0.0 {
            // Baked AO and the dominant-lobe approximation overlap; keep the
            // stronger attenuation instead of darkening the same crease twice.
            let visibility = min(ao, environment_visibility(input.world,coat_normal,input.receive_shadow));
            radiance=studio_ibl(n,coat_normal,v,color.rgb,metallic,reflection_roughness,dielectric,input.tangent)*visibility+emission*emission_scale;
        }
        for (var i=0u; i<u32(camera.settings.z); i++) {
            let light = camera.lights[i];
            let incident = incident_light(light, input.world, n);
            let l = incident.xyz;
            let attenuation = incident.w;
            radiance += brdf(n,coat_normal,v,l,color.rgb,metallic,reflection_roughness,dielectric,input.tangent)
                * light.color_intensity.rgb * light.color_intensity.w * attenuation * direct_shadow(input.world,n,l,i,input.receive_shadow);
        }
        if material.transmission.x>0.0 {
            radiance+=raster_transmission(input,n,v,color.rgb,roughness)*(1.0-metallic)*coat_scale;
        }
    }
    // Finite half-float HDR storage; exposure and display encoding happen exactly once later.
    return ShadedMaterial(vec4<f32>(clamp(radiance,vec3<f32>(0.0),vec3<f32>(60000.0)) * alpha, alpha), color.a);
}
// These model preview overrides keep the shared vertex skinning and instance transforms.
@fragment fn fs_wire(input: VertexOutput) -> @location(0) vec4<f32> {
    if input.section_distance < 0.0 { discard; }
    return camera.wire_color;
}
@fragment fn fs_clay(input: VertexOutput, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    let geometric = unit(cross(dpdy(input.world), dpdx(input.world)), vec3<f32>(0.0, 0.0, 1.0));
    if input.section_distance < 0.0 { discard; }
    var n = geometric;
    if dot(input.normal, input.normal) > 1e-20 {
        n = unit(input.normal, geometric);
        if !front { n = -n; }
    }
    if camera.studio.w > 0.0 {
        var irradiance = textureSampleLevel(studio_diffuse, studio_sampler, studio_direction(n), 0.).rgb * camera.studio.x;
        for (var i = 0u; i < u32(camera.settings.z); i++) {
            let light = camera.lights[i];
            let incident = incident_light(light, input.world, n);
            irradiance += max(dot(n, incident.xyz), 0.) * incident.w * light.color_intensity.rgb
                * light.color_intensity.w * direct_shadow(input.world, n, incident.xyz, i, input.receive_shadow) / 3.14159265;
        }
        return vec4<f32>(clamp(0.72 * irradiance, vec3<f32>(0.), vec3<f32>(60000.)), 1.);
    }
    let right = unit(camera.inverse[0].xyz, vec3<f32>(1.0, 0.0, 0.0));
    let up = unit(camera.inverse[1].xyz, vec3<f32>(0.0, 1.0, 0.0));
    let toward_eye = -camera.forward.xyz;
    let key = unit(-0.50 * right + 0.65 * up + 0.75 * toward_eye, toward_eye);
    let fill = unit(0.70 * right + 0.15 * up + 0.35 * toward_eye, toward_eye);
    let halfway = unit(key + toward_eye, toward_eye);
    let light = 0.16 + 0.71 * max(dot(n, key), 0.0) + 0.24 * max(dot(n, fill), 0.0);
    let specular = 0.07 * pow(max(dot(n, halfway), 0.0), 24.0);
    return vec4<f32>(vec3<f32>(light * 0.86 + specular), 1.0);
}

// No section plane, mask or blending. Keep the exact same shading and depth.
@fragment fn fs_opaque(input: VertexOutput, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    return shade_material(input, front).color;
}

// Opaque and Blend retain their original color-only output and fixed-function depth.
@fragment fn fs_main(input: VertexOutput, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    let color = shade_material(input, front).color;
    if input.section_distance < 0.0 { discard; }
    return color;
}
struct MaskFragmentOutput { @location(0) color: vec4<f32>, @builtin(frag_depth) depth: f32 }
@fragment fn fs_mask(input: VertexOutput, @builtin(front_facing) front: bool) -> MaskFragmentOutput {
    let shaded = shade_material(input, front);
    let covered = input.section_distance >= 0.0 && !(material.params.w == 1.0 && shaded.coverage_alpha < material.params.z);
    // Only the Mask pipeline enables premultiplied blending plus this depth output.
    // With forward depth and LessEqual, rejected samples preserve existing color
    // and cannot overwrite any nearer depth; clear-depth 1 remains exactly 1.
    // Evaluate the original shading and all derivatives before coverage selection.
    return MaskFragmentOutput(select(vec4<f32>(0.0), shaded.color, covered), select(1.0, input.position.z, covered));
}

// Reuse exactly the scene vertex deformation, UV transform, winding and alpha cutout.
fn highlight_alpha(input: VertexOutput) -> f32 {
    if material.params.w == 0.0 || material.emission.w == 2.0 {
        return material.color.a * input.color.a;
    }
    let uv = texture_uv(input, 0u);
    return material.color.a * input.color.a * textureSample(base_texture, base_sampler, uv).a;
}
@fragment fn fs_selected(input: VertexOutput) -> @location(0) vec4<f32> {
    let alpha = highlight_alpha(input);
    if input.section_distance < 0.0 { discard; }
    if material.params.w == 1.0 && alpha < material.params.z { discard; }
    if material.params.w == 2.0 && alpha < 0.05 { discard; }
    return vec4<f32>(1.0, 0.0, 0.0, 1.0);
}
@fragment fn fs_hovered(input: VertexOutput) -> @location(0) vec4<f32> {
    let alpha = highlight_alpha(input);
    if input.section_distance < 0.0 { discard; }
    if material.params.w == 1.0 && alpha < material.params.z { discard; }
    if material.params.w == 2.0 && alpha < 0.05 { discard; }
    return vec4<f32>(0.0, 1.0, 0.0, 1.0);
}

@fragment fn fs_shadow(input:VertexOutput) {
    let alpha=highlight_alpha(input);
    if input.section_distance < 0.0 { discard; }
    if material.params.w==1.0&&alpha<material.params.z {discard;}
}
