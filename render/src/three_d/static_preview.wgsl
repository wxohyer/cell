// Linear material factors and vertex colors; sRGB base texture sampling performs decoding.
struct TextureCoordinates { offset_scale: vec4<f32>, rotation_uv: vec4<f32> }
struct Material {
    color: vec4<f32>,
    params: vec4<f32>,
    factors: vec4<f32>,
    emission: vec4<f32>,
    map_flags: vec4<u32>,
    coordinates: array<TextureCoordinates, 5>,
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
}
@vertex fn vs_main(input: VertexInput) -> VertexOutput {
    var output: VertexOutput;
    let world = mat4x4<f32>(input.world0, input.world1, input.world2, input.world3);
    let joints = input.influences & vec4<u32>(65535u);
    let weights = vec4<f32>(input.influences >> vec4<u32>(16u)) / 65535.0;
    let skin = skin_palette.matrices[joints.x] * weights.x
        + skin_palette.matrices[joints.y] * weights.y
        + skin_palette.matrices[joints.z] * weights.z
        + skin_palette.matrices[joints.w] * weights.w;
    let local_position = skin * vec4<f32>(input.position, 1.0);
    let local_normal = mat3x3<f32>(skin[0].xyz, skin[1].xyz, skin[2].xyz) * input.normal;
    let local_tangent = mat3x3<f32>(skin[0].xyz, skin[1].xyz, skin[2].xyz) * input.tangent.xyz;
    output.position = camera.view_projection * world * local_position;
    output.world = (world * local_position).xyz;
    output.normal = mat3x3<f32>(input.normal0.xyz,input.normal1.xyz,input.normal2.xyz) * local_normal;
    output.tangent = vec4<f32>((world * vec4<f32>(local_tangent,0.0)).xyz, input.tangent.w * input.normal0.w);
    output.color = input.color;
    output.receive_shadow=input.normal1.w;
    output.uv01 = vec4<f32>(input.uv0, input.uv1);
    output.uv23 = vec4<f32>(input.uv2, input.uv3);
    return output;
}
fn unit(v: vec3<f32>, fallback: vec3<f32>) -> vec3<f32> {
    let d = dot(v,v); if d > 1e-20 { return v * inverseSqrt(d); } return fallback;
}
fn brdf(n: vec3<f32>, v: vec3<f32>, l: vec3<f32>, base: vec3<f32>, metallic: f32, roughness: f32) -> vec3<f32> {
    let nl = max(dot(n,l),0.0); let nv = max(dot(n,v),0.0001);
    if nl <= 0.0 { return vec3<f32>(0.0); }
    let h = unit(v+l,n);
    let nh = max(dot(n,h),0.0); let vh = max(dot(v,h),0.0);
    let alpha = max(roughness*roughness,0.0001); let a2 = alpha*alpha;
    let d = a2 / max(3.14159265359 * pow(nh*nh*(a2-1.0)+1.0,2.0),1e-12);
    let visibility = 0.5 / max(nl*sqrt(nv*nv*(1.0-a2)+a2)+nv*sqrt(nl*nl*(1.0-a2)+a2),1e-7);
    let f0 = mix(vec3<f32>(0.04),base,metallic);
    let f = f0 + (vec3<f32>(1.0)-f0)*pow(1.0-vh,5.0);
    let diffuse = (vec3<f32>(1.0)-f)*(1.0-metallic)*base/3.14159265359;
    return (diffuse + f*d*visibility)*nl;
}
// Split-sum IBL: Lambert-convolved diffuse and GGX-prefiltered radiance. Perceptual roughness
// maps to the seven authored mip levels. Environment BRDF uses Karis' bounded analytic fit
// (Epic, Physically Based Shading on Mobile, 2014), rather than another sampler/LUT.
fn studio_ibl(n: vec3<f32>, v: vec3<f32>, base: vec3<f32>, metallic: f32, roughness: f32) -> vec3<f32> {
    let nv = max(dot(n, v), 0.0);
    let f0 = mix(vec3<f32>(0.04), base, metallic);
    let fresnel = f0 + (max(vec3<f32>(1.0 - roughness), f0) - f0) * pow(1.0 - nv, 5.0);
    let diffuse = textureSampleLevel(studio_diffuse, studio_sampler, studio_direction(n), 0.0).rgb;
    let reflection = reflect(-v, n);
    let radiance = textureSampleLevel(studio_radiance, studio_sampler, studio_direction(reflection), roughness * 6.0).rgb;
    let fit = roughness * vec4<f32>(-1.0, -0.0275, -0.572, 0.022) + vec4<f32>(1.0, 0.0425, 1.04, -0.04);
    let a = min(fit.x * fit.x, exp2(-9.28 * nv)) * fit.x + fit.y;
    let ab = vec2<f32>(-1.04, 1.04) * a + fit.zw;
    let specular = radiance * max(f0 * ab.x + vec3<f32>(ab.y), vec3<f32>(0.0));
    return ((vec3<f32>(1.0) - fresnel) * (1.0 - metallic) * base * diffuse + specular) * camera.studio.x;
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
@fragment fn fs_main(input: VertexOutput, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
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
        if material.map_flags.z > 0u {
            ao = mix(1.0, textureSample(ao_texture, ao_sampler, uv_ao).r, material.factors.w);
        }
        var emission = material.emission.rgb;
        if material.map_flags.w > 0u { emission = emission * textureSample(emissive_texture, emissive_sampler, uv_emissive).rgb; }
        var v = unit(-camera.forward.xyz,n);
        if camera.eye.w > 0.0 { v = unit(camera.eye.xyz-input.world,n); }
        radiance = color.rgb * (0.03 * ao) + emission;
        if camera.studio.w > 0.0 {
            radiance = studio_ibl(n, v, color.rgb, metallic, roughness) * ao + emission;
        }
        for (var i=0u; i<u32(camera.settings.z); i++) {
            let light = camera.lights[i];
            var l = -light.direction_range.xyz;
            var attenuation = 1.0;
            if light.position_kind.w > 0.0 {
                let delta = light.position_kind.xyz-input.world;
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
            radiance += brdf(n,v,l,color.rgb,metallic,roughness)
                * light.color_intensity.rgb * light.color_intensity.w * attenuation * direct_shadow(input.world,n,l,i,input.receive_shadow);
        }
    }
    // Keep implicit texture derivatives above alpha-dependent discard. Discarding
    // earlier makes subsequent PBR/matcap sampling non-uniform on browser WebGPU.
    if material.params.w == 1.0 && color.a < material.params.z { discard; }
    // Finite half-float HDR storage; exposure and display encoding happen exactly once later.
    return vec4<f32>(clamp(radiance,vec3<f32>(0.0),vec3<f32>(60000.0)) * alpha, alpha);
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
    if material.params.w == 1.0 && alpha < material.params.z { discard; }
    if material.params.w == 2.0 && alpha < 0.05 { discard; }
    return vec4<f32>(1.0, 0.0, 0.0, 1.0);
}
@fragment fn fs_hovered(input: VertexOutput) -> @location(0) vec4<f32> {
    let alpha = highlight_alpha(input);
    if material.params.w == 1.0 && alpha < material.params.z { discard; }
    if material.params.w == 2.0 && alpha < 0.05 { discard; }
    return vec4<f32>(0.0, 1.0, 0.0, 1.0);
}

@fragment fn fs_shadow(input:VertexOutput) {
    let alpha=highlight_alpha(input);
    if material.params.w==1.0&&alpha<material.params.z {discard;}
}
