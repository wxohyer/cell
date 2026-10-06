// Certified generated unit-normal means, author-code 1/kappa convention.
// RGB8 radial dead zone is our conservative policy, not part of the paper.
const NORMAL_QUANTIZATION_BOUND:f32=0.0067923563;
fn unit_mean_roughness(roughness:f32,mean_length:f32)->f32 {
    if !(mean_length>NORMAL_QUANTIZATION_BOUND && mean_length<1e25) {return roughness;}
    let l=min(mean_length+NORMAL_QUANTIZATION_BOUND,1.0);
    let numerator=max(0.0,1.0-l*l);
    if numerator==0.0 {return roughness;}
    let denominator=l*(3.0-l*l);
    let alpha=roughness*roughness;let alpha_squared=alpha*alpha;
    // Saturate before division, including poorly concentrated valid distributions.
    if numerator>=denominator*(1.0-alpha_squared) {return 1.0;}
    return sqrt(sqrt(alpha_squared+numerator/denominator));
}
