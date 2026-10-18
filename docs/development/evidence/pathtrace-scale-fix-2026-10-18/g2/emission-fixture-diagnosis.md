# Ordinary emitter reference deficit diagnosis

Read-only review after `emission-before.log` reported two expected failures and an extra ordinary-reference deficit. No production BRDF/shader change or tolerance change is proposed.

## Lambert material assumption is valid

The receiver in `render/tests/pathtrace_scaled_emission.rs` has metallic0 and extension specular_weight0. Production `surface` therefore emits dielectric_f0=[0,0,0] and dielectric_f90=0. In `bsdf.wgsl`, multiple_scatter=0, SS=0, and dielectric_transmittance reduces to energy.x+loss.x=1 (only finite rounding residues). Diffuse response is BASE/PI. Replacing IOR or making roughness0 is not needed to obtain Lambert behavior and would not explain an 8% deficit.

The existing before capture independently supports this: tiny depth2 has NEE0 and emissive_pdf0, hence full-weight BSDF-only emitter hits. Its measured RGB [.3326171953,.4989258052,.6652343906] agrees with the f64 square target [.3324116011,.4986174141,.6648232022] within approximately0.062%. The ordinary depth1 and depth2 references are darker, so the discrepancy is not the Lambert area formula or black-environment contribution.

## Broad emitter exposes the existing shadow-endpoint approximation

Production direct lighting currently computes direct.direction and direct.distance from unoffset Surface.position, then starts shadow at position+geometric*epsilon, along that original direction, and calls shadow_scene with maximum=distance-2*epsilon.

For this parallel receiver/emitter setup, the emitter plane intersects that ray at approximately distance-epsilon/cos(theta). If cos(theta)<1/2, the sampled emitter itself lies before maximum and is accepted as an occluder. The current half-width2, height1 square contains such points: the corner cosine is1/3. An independent projected-area integral for the whole square is0.831029; the centered cosine>=1/2 disk gives0.75. The ordinary measured factor0.760557 is consistent with this broad-angle self-shadow regime plus finite sampling/intersection/endpoint rounding. This source diagnosis does not claim a per-event GPU counter measurement of blocked light endpoints.

## Bounded fixture correction

Keep the pure Lambert receiver and all assertion tolerances. Use half-width1, height1 emitter, matching the established `pathtrace_ior_specular_jobs` geometry; its corner cosine1/sqrt(3)≈.57735 exceeds1/2 with margin. Update the independent area integration domain from[-2,2]^2 to[-1,1]^2. The primary footprint stays half-height.001; scalar mean drift remains far below the unchanged2% window. The emitter still occupies about55.4% of the receiver cosine hemisphere and therefore retains a strong BSDF endpoint contribution at64SPP/1024 pixels. Direct NEE remains strictly positive.

The separate production emissive_pdf probe retains its fixed world-area2 triangle and exact expected PDF.5; that probe is unrelated to the area of the whole Job emitter rectangle.

The wide-angle light self-shadow behavior should be tracked separately; it must not be hidden by changing production BRDF or widening the scale regression threshold. The original `emission-before.log` and captured full-square images remain evidence of both the scale defect and this fixture visibility boundary.
