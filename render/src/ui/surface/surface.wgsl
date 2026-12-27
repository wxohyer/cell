struct SurfaceGlobals {
  viewport: vec4<f32>, // (width_px, height_px, dpr, time_sec)
  flags: vec4<f32>,    // (premultiplied_alpha [0=straight, 1=pma, 2=pma+srgb_target], reduced_motion, tx_px, ty_px)
};

@group(0) @binding(0)
var<uniform> globals: SurfaceGlobals;

struct SurfaceVsInput {
  @builtin(vertex_index) vIdx: u32,
  @location(0) rect: vec4<f32>,
  @location(1) cornerRadii: vec4<f32>,
  @location(2) shapeCfg: vec4<f32>,
  @location(3) fillColor: vec4<f32>,
  @location(4) strokeColor: vec4<f32>,
  @location(5) innerSpec: vec4<f32>,
  @location(6) outerGlow: vec4<f32>,
  @location(7) edgeCfg: vec4<f32>,
  @location(8) shadowOffset: vec4<f32>,
  @location(9) surfaceFx: vec4<f32>,
  @location(10) bgAmbient: vec4<f32>,
  @location(11) concentricCfg: vec4<f32>,
  @location(12) pointerCfg: vec4<f32>,
  @location(13) focusRingCfg: vec4<f32>,
  @location(14) focusRingGeom: vec4<f32>,
};

struct SurfaceVsOutput {
  @builtin(position) clipPos: vec4<f32>,
  @location(0) localPx: vec2<f32>,
  @location(1) @interpolate(flat) rect: vec4<f32>,
  @location(2) @interpolate(flat) cornerRadii: vec4<f32>,
  @location(3) @interpolate(flat) shapeCfg: vec4<f32>,
  @location(4) @interpolate(flat) fillColor: vec4<f32>,
  @location(5) @interpolate(flat) strokeColor: vec4<f32>,
  @location(6) @interpolate(flat) innerSpec: vec4<f32>,
  @location(7) @interpolate(flat) outerGlow: vec4<f32>,
  @location(8) @interpolate(flat) edgeCfg: vec4<f32>,
  @location(9) @interpolate(flat) shadowOffset: vec4<f32>,
  @location(10) @interpolate(flat) surfaceFx: vec4<f32>,
  @location(11) @interpolate(flat) bgAmbient: vec4<f32>,
  @location(12) @interpolate(flat) concentricCfg: vec4<f32>,
  @location(13) @interpolate(flat) pointerCfg: vec4<f32>,
  @location(14) @interpolate(flat) focusRingCfg: vec4<f32>,
  @location(15) @interpolate(flat) focusRingGeom: vec4<f32>,
};

@vertex
fn vs_main(inp: SurfaceVsInput) -> SurfaceVsOutput {
  var quad = array<vec2<f32>, 6>(
    vec2<f32>(-1.0, -1.0), vec2<f32>( 1.0, -1.0), vec2<f32>( 1.0,  1.0),
    vec2<f32>(-1.0, -1.0), vec2<f32>( 1.0,  1.0), vec2<f32>(-1.0,  1.0)
  );
  let unit = quad[inp.vIdx];
  let dims = max(globals.viewport.xy, vec2<f32>(1.0, 1.0));

  let shadowPad = length(inp.shadowOffset.xy) + inp.shadowOffset.z * 3.0 + 18.0;
  let glowPad = select(0.0, inp.edgeCfg.x * 2.6 + 8.0, inp.outerGlow.a > 0.005);
  let strokeOutPad = select(0.0, inp.shapeCfg.y, inp.shapeCfg.z > 0.5) + 4.0;
  let focusPad = select(0.0, inp.focusRingGeom.x + inp.focusRingGeom.y + 12.0, inp.focusRingCfg.a > 0.01);
  let margin = max(max(shadowPad, glowPad), max(strokeOutPad, focusPad));

  let expandHalf = inp.rect.zw + vec2<f32>(margin, margin);
  let localPos = unit * expandHalf;
  let screenPx = inp.rect.xy + globals.flags.zw + localPos;

  let ndc = vec2<f32>(
    (screenPx.x / dims.x) * 2.0 - 1.0,
    1.0 - (screenPx.y / dims.y) * 2.0
  );

  var outData: SurfaceVsOutput;
  outData.clipPos = vec4<f32>(ndc, 0.0, 1.0);
  outData.localPx = localPos;
  outData.rect = inp.rect;
  outData.cornerRadii = inp.cornerRadii;
  outData.shapeCfg = inp.shapeCfg;
  outData.fillColor = inp.fillColor;
  outData.strokeColor = inp.strokeColor;
  outData.innerSpec = inp.innerSpec;
  outData.outerGlow = inp.outerGlow;
  outData.edgeCfg = inp.edgeCfg;
  outData.shadowOffset = inp.shadowOffset;
  outData.surfaceFx = inp.surfaceFx;
  outData.bgAmbient = inp.bgAmbient;
  outData.concentricCfg = inp.concentricCfg;
  outData.pointerCfg = inp.pointerCfg;
  outData.focusRingCfg = inp.focusRingCfg;
  outData.focusRingGeom = inp.focusRingGeom;
  return outData;
}

fn erf_approx(xVal: f32) -> f32 {
  let sgn = sign(xVal);
  let ax = abs(xVal);
  let tVal = 1.0 / (1.0 + 0.3275911 * ax);
  let poly = ((((1.061405429 * tVal - 1.453152027) * tVal) + 1.421413741) * tVal - 0.284496736) * tVal + 0.254829592;
  let yVal = 1.0 - poly * tVal * exp(-ax * ax);
  return sgn * yVal;
}

fn interleavedNoise(px: vec2<f32>) -> f32 {
  let magic = vec3<f32>(0.06711056, 0.00583715, 52.9829189);
  return fract(magic.z * fract(dot(px, magic.xy))) - 0.5;
}

fn srgbToLinear(c: vec3<f32>) -> vec3<f32> {
  let lo = c / 12.92;
  let hi = pow(max((c + vec3<f32>(0.055)) / 1.055, vec3<f32>(0.0001)), vec3<f32>(2.4));
  return select(hi, lo, c <= vec3<f32>(0.04045));
}

fn sdRoundedBox4(p: vec2<f32>, halfSize: vec2<f32>, radii: vec4<f32>, squircle: f32) -> f32 {
  let isRight = p.x > 0.0;
  let isBottom = p.y > 0.0;
  let rRight = select(radii.y, radii.z, isBottom);
  let rLeft = select(radii.x, radii.w, isBottom);
  var rad = clamp(select(rLeft, rRight, isRight), 0.0, min(halfSize.x, halfSize.y));

  let q = abs(p) - halfSize + vec2<f32>(rad, rad);
  let qPos = max(q, vec2<f32>(0.0, 0.0));
  let insideDist = min(max(q.x, q.y), 0.0);

  var cornerDist = length(qPos);
  if (squircle > 0.005) {
    let hasOuter = max(qPos.x, qPos.y) > 0.0;
    let expN = 2.0 + squircle * 2.8;
    let px = pow(max(qPos.x, 0.0001), expN);
    let py = pow(max(qPos.y, 0.0001), expN);
    let lnDist = pow(max(px + py, 0.0001), 1.0 / expN);
    cornerDist = select(0.0, lnDist, hasOuter);
  }
  return cornerDist + insideDist - rad;
}

fn overPma(dst: vec4<f32>, srcRgb: vec3<f32>, srcA: f32) -> vec4<f32> {
  let a = clamp(srcA, 0.0, 1.0);
  let outRgb = srcRgb * a + dst.rgb * (1.0 - a);
  let outA = a + dst.a * (1.0 - a);
  return vec4<f32>(outRgb, outA);
}

@fragment
fn fs_main(inp: SurfaceVsOutput) -> @location(0) vec4<f32> {
  let p = inp.localPx;
  let halfSize = inp.rect.zw;
  let radii = inp.cornerRadii;
  let squircle = inp.shapeCfg.x;
  let strokeW = inp.shapeCfg.y;
  let strokeAlign = inp.shapeCfg.z;
  let legacyShadow = inp.shapeCfg.w > 0.5;

  let fillCol = inp.fillColor;
  let strokeCol = inp.strokeColor;
  let innerInt = inp.innerSpec.x;
  let innerSpread = inp.innerSpec.y;
  let innerAngle = inp.innerSpec.z;
  let innerWarm = inp.innerSpec.w;

  let glowRgb = inp.outerGlow.rgb;
  let glowInt = inp.outerGlow.a;
  let glowRad = inp.edgeCfg.x;
  let hairlineStr = inp.edgeCfg.y;
  let gradStrokeStr = inp.edgeCfg.z;
  let glassFrost = inp.edgeCfg.w;

  let shOff = inp.shadowOffset.xy;
  let shBlur = inp.shadowOffset.z;
  let shStr = inp.shadowOffset.w;
  let shTintMix = inp.surfaceFx.x;
  let fillGradStr = inp.surfaceFx.y;
  let ditherStr = inp.surfaceFx.z;
  let ambRgb = inp.bgAmbient.rgb;
  let isLight = inp.bgAmbient.w;

  let concOn = inp.concentricCfg.x > 0.5;
  let concPad = inp.concentricCfg.y;
  let opacityMul = clamp(inp.concentricCfg.w, 0.0, 1.0);
  let ptrLocal = inp.pointerCfg.xy;
  let ptrMix = inp.pointerCfg.z;
  let hoverBoost = inp.pointerCfg.w;
  let focusRgb = inp.focusRingCfg.rgb;
  let focusAlpha = inp.focusRingCfg.a;
  let focusGap = inp.focusRingGeom.x;
  let focusW = inp.focusRingGeom.y;

  let dist = sdRoundedBox4(p, halfSize, radii, squircle);
  let eps = 0.65;
  let gradX = sdRoundedBox4(p + vec2<f32>(eps, 0.0), halfSize, radii, squircle) - sdRoundedBox4(p - vec2<f32>(eps, 0.0), halfSize, radii, squircle);
  let gradY = sdRoundedBox4(p + vec2<f32>(0.0, eps), halfSize, radii, squircle) - sdRoundedBox4(p - vec2<f32>(0.0, eps), halfSize, radii, squircle);
  let norm2 = normalize(vec2<f32>(gradX, gradY) + vec2<f32>(0.0, -0.0001));

  let baseLight = vec2<f32>(cos(innerAngle), sin(innerAngle));
  let ptrDir = normalize(ptrLocal + vec2<f32>(0.0, -1.0));
  let lightVec = normalize(mix(baseLight, ptrDir, ptrMix * 0.68));
  let ndl = clamp(dot(norm2, lightVec) * 0.5 + 0.5, 0.0, 1.0);

  var acc = vec4<f32>(0.0, 0.0, 0.0, 0.0);

  // 1) 阴影阶段（第三代三层解析阴影 ↔ 旧版死黑硬影）
  if (legacyShadow) {
    let dLeg = sdRoundedBox4(p - shOff, halfSize, radii, squircle);
    let covLeg = 1.0 - smoothstep(-1.4, 1.4, dLeg);
    acc = overPma(acc, vec3<f32>(0.0, 0.0, 0.0), covLeg * clamp(shStr * 0.68, 0.0, 0.88));
  } else {
    let neutralDark = select(vec3<f32>(0.008, 0.010, 0.015), vec3<f32>(0.06, 0.065, 0.08), isLight > 0.5);
    let tintedDark = mix(neutralDark, ambRgb * select(0.45, 0.58, isLight > 0.5), shTintMix);

    let ambSigma = max(8.0, shBlur * 1.12 + 10.0);
    let dAmb = sdRoundedBox4(p - vec2<f32>(shOff.x * 0.62, shOff.y * 1.24 + 6.0), halfSize + vec2<f32>(2.0, 2.0), radii, squircle);
    let covAmb = 0.5 * (1.0 - erf_approx(dAmb / (ambSigma * 1.41421356)));
    acc = overPma(acc, tintedDark, covAmb * clamp(shStr * select(0.36, 0.16, isLight > 0.5), 0.0, 0.58));

    let keySigma = max(3.0, shBlur * 0.50);
    let dKey = sdRoundedBox4(p - shOff, halfSize, radii, squircle);
    let covKey = 0.5 * (1.0 - erf_approx(dKey / (keySigma * 1.41421356)));
    acc = overPma(acc, mix(neutralDark, tintedDark, 0.62), covKey * clamp(shStr * select(0.44, 0.19, isLight > 0.5), 0.0, 0.68));

    let contactSigma = max(2.2, shBlur * 0.14);
    let contactOff = vec2<f32>(shOff.x * 0.12, max(1.5, shOff.y * 0.16));
    let dContact = sdRoundedBox4(p - contactOff, max(halfSize - vec2<f32>(1.0, 1.0), vec2<f32>(2.0, 2.0)), max(radii - vec4<f32>(0.5), vec4<f32>(0.0)), squircle);
    let covContact = 0.5 * (1.0 - erf_approx(dContact / (contactSigma * 1.41421356)));
    acc = overPma(acc, mix(neutralDark, ambRgb * 0.22, shTintMix * 0.45), covContact * clamp(shStr * select(0.54, 0.24, isLight > 0.5), 0.0, 0.75));
  }

  // 2) 外反光（解析高斯 + erf 柔尾）
  if (glowInt > 0.005) {
    let dOut = max(dist, 0.0);
    let gSigma = max(2.0, glowRad * 0.42);
    let gauss = exp(-(dOut * dOut) / (2.0 * gSigma * gSigma));
    let erfTail = 0.5 * (1.0 - erf_approx((dist - glowRad * 0.26) / max(glowRad * 0.58, 1.0)));
    let outerFade = 1.0 - smoothstep(-2.0, 0.6, -dist);
    let gMask = clamp((gauss * 0.68 + erfTail * 0.32) * outerFade, 0.0, 1.0);
    let gEnergy = clamp(gMask * (glowInt + hoverBoost * 0.22) * select(0.62, 0.38, isLight > 0.5), 0.0, 0.92);
    acc = overPma(acc, glowRgb, gEnergy);
  }

  // 3) 不挤占布局的 Focus Ring
  if (focusAlpha > 0.01) {
    let centerDist = focusGap + focusW * 0.5;
    let ringD = abs(dist - centerDist) - focusW * 0.5;
    let ringMask = 1.0 - smoothstep(-0.7, 0.7, ringD);
    let haloMask = exp(-pow(max(abs(dist - centerDist) / 5.5, 0.0001), 2.0)) * 0.38;
    acc = overPma(acc, focusRgb, clamp((ringMask * 0.92 + haloMask) * focusAlpha, 0.0, 1.0));
  }

  // 4) Surface 本体填充 + 光标柔光 + 同心圆角子容器 + 内反光 + 1px 发丝线
  let frameMask = 1.0 - smoothstep(-0.75, 0.75, dist);
  if (frameMask > 0.001) {
    let localUv = clamp(p / max(halfSize, vec2<f32>(1.0, 1.0)), vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, 1.0));
    let gradShade = mix(1.0 + fillGradStr * 0.14, 1.0 - fillGradStr * 0.12, localUv.y * 0.5 + 0.5);
    var surfRgb = fillCol.rgb * gradShade;

    if (glassFrost > 0.01) {
      let sheen = pow(max(1.0 - abs(localUv.y + 0.35), 0.0001), 2.4) * 0.16 * glassFrost;
      surfRgb = surfRgb + vec3<f32>(sheen);
    }

    if (ptrMix > 0.01) {
      let spotDist = length(p - ptrLocal) / max(max(halfSize.x, halfSize.y) * 1.15, 1.0);
      surfRgb = surfRgb + vec3<f32>(0.82, 0.90, 1.0) * exp(-spotDist * spotDist * 2.8) * ptrMix * 0.14;
    }

    if (concOn) {
      let innerHalf = max(halfSize - vec2<f32>(concPad, concPad), vec2<f32>(8.0, 8.0));
      let innerRad = max(radii - vec4<f32>(concPad, concPad, concPad, concPad), vec4<f32>(0.0));
      let dSub = sdRoundedBox4(p, innerHalf, innerRad, squircle);
      let subMask = 1.0 - smoothstep(-0.7, 0.7, dSub);
      let subBorder = 1.0 - smoothstep(-0.65, 0.65, abs(dSub + 0.5) - 0.5);
      let subTint = select(vec3<f32>(1.0, 1.0, 1.0), vec3<f32>(0.12, 0.15, 0.22), isLight > 0.5);
      surfRgb = mix(surfRgb, mix(surfRgb, subTint, select(0.065, 0.045, isLight > 0.5)), subMask);
      surfRgb = mix(surfRgb, subTint, subBorder * (0.28 + 0.72 * ndl) * select(0.22, 0.16, isLight > 0.5));
    }

    let coolTint = vec3<f32>(0.62, 0.86, 1.0);
    let warmTint = vec3<f32>(1.0, 0.82, 0.56);
    var specTint = vec3<f32>(1.0, 1.0, 1.0);
    if (innerWarm < 0.0) {
      specTint = mix(specTint, coolTint, -innerWarm);
    } else {
      specTint = mix(specTint, warmTint, innerWarm);
    }

    let innerDepth = max(-dist, 0.0);
    let effectiveInner = innerInt * (1.0 + hoverBoost * 0.45);
    if (effectiveInner > 0.005) {
      let falloff = exp(-pow(max(innerDepth / max(innerSpread * 0.48, 0.5), 0.0001), 1.38));
      surfRgb = surfRgb + specTint * falloff * (0.24 + 0.76 * pow(max(ndl, 0.0001), 1.8)) * effectiveInner * 0.34;
    }

    if (hairlineStr > 0.005) {
      let hairBand = (1.0 - smoothstep(0.0, 1.35, innerDepth)) * (1.0 - smoothstep(-0.2, 0.55, dist));
      let topBias = clamp(dot(norm2, vec2<f32>(0.0, -1.0)) * 0.75 + 0.25, 0.0, 1.0);
      surfRgb = surfRgb + specTint * hairBand * topBias * (0.48 + 0.52 * ndl) * hairlineStr * (0.62 + hoverBoost * 0.25);
    }

    let surfAlpha = clamp(fillCol.a + glassFrost * 0.16 * (1.0 - fillCol.a), 0.0, 1.0);
    acc = overPma(acc, clamp(surfRgb, vec3<f32>(0.0), vec3<f32>(1.0)), surfAlpha * frameMask);
  }

  // 5) 方向性渐变描边
  if (strokeW > 0.05 && strokeCol.a > 0.005) {
    var strokeDist = abs(dist) - strokeW * 0.5;
    if (strokeAlign < 0.5) {
      strokeDist = abs(dist + strokeW * 0.5) - strokeW * 0.5;
    } else if (strokeAlign > 1.5) {
      strokeDist = abs(dist - strokeW * 0.5) - strokeW * 0.5;
    }
    let strokeMask = 1.0 - smoothstep(-0.68, 0.68, strokeDist);
    let directional = mix(0.28, 1.48, pow(max(ndl, 0.0001), 1.35));
    let strokeRgb = clamp(strokeCol.rgb * mix(1.0, directional, gradStrokeStr) * (1.0 + hoverBoost * 0.16), vec3<f32>(0.0), vec3<f32>(1.0));
    acc = overPma(acc, strokeRgb, strokeMask * strokeCol.a);
  }

  // 6) 微噪点抖动防色带（仅作用于可见像素）
  if (ditherStr > 0.0001 && acc.a > 0.005) {
    let grain = interleavedNoise(inp.clipPos.xy) * ditherStr * acc.a;
    acc = vec4<f32>(clamp(acc.rgb + vec3<f32>(grain), vec3<f32>(0.0), vec3<f32>(1.0)), acc.a);
  }

  let outA = acc.a * opacityMul;
  let outRgb = acc.rgb * opacityMul;
  if (globals.flags.x > 1.5) {
    // sRGB render target: convert straight sRGB -> linear, then re-premultiply so hardware sRGB write matches prototype.
    let straight = outRgb / max(outA, 0.0001);
    let linearRgb = srgbToLinear(clamp(straight, vec3<f32>(0.0), vec3<f32>(1.0)));
    return vec4<f32>(linearRgb * outA, outA);
  }
  if (globals.flags.x > 0.5) {
    return vec4<f32>(outRgb, outA); // Premultiplied Alpha
  }
  return vec4<f32>(outRgb / max(outA, 0.0001), outA); // Straight Alpha 兼容路径
}
