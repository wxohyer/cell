struct SurfaceGlobals {
  viewport: vec4<f32>, // (width_px, height_px, dpr, time_sec)
  flags: vec4<f32>,    // (premultiplied_alpha [0=straight, 1=pma, 2=pma+srgb_target], reduced_motion, tx_px, ty_px)
};

// 96-byte (6 x 16B) compact GPU instance matching `cell_graphics::SurfaceInstanceCompact`.
struct SurfaceInstanceCompact {
  rect: vec4<f32>,                 // @0:  (center_x, center_y, half_w, half_h) in full f32
  radiiSquircleClip: vec4<u32>,    // @16: [f16x2(tl,tr), f16x2(br,bl), f16x2(squircle,strokeW), clip_idx | (flags << 16)]
  colorsPacked: vec4<u32>,         // @32: [fill_premul_rgba8, stroke_premul_rgba8, glow_rgba8, focus_rgba8]
  shadowGlowPacked: vec4<u32>,     // @48: [f16x2(shOffX,shOffY), f16x2(shBlur,shStr), f16x2(glowRad,hairline), f16x2(softHi,insetDepth)]
  specFxPacked: vec4<u32>,         // @64: [f16x2(innerInt,innerSpread), f16x2(innerAngle,innerWarm), f16x2(fillGrad,glassFrost), f16x2(ambTintMix,opacityMul)]
  pointerFocusPacked: vec4<u32>,   // @80: [f16x2(ptrX,ptrY), f16x2(ptrMix,hoverBoost), f16x2(focusGap,focusW), rgba8(ambR,ambG,ambB,gradStrokeStr)]
};

@group(0) @binding(0)
var<uniform> globals: SurfaceGlobals;

@group(0) @binding(1)
var<storage, read> instances: array<SurfaceInstanceCompact>;

// Shared per-pass clip-rect table (index 0 = unclipped, indices 1..N = logical-pixel (min_x, min_y, max_x, max_y)).
@group(0) @binding(2)
var<storage, read> clipRects: array<vec4<f32>>;

struct UiTransformSlot {
  offset: vec2<f32>,
  scale: vec2<f32>,
  origin: vec2<f32>,
  flags: u32,
  _pad: u32,
};

// Shared monotonic Early-Z depth per instance (`(0.0, 1.0)`, smaller = closer to camera).
@group(0) @binding(3)
var<storage, read> instanceDepths: array<f32>;

// Shared GPU Transform-Only matrix slot table (slot 0 = identity).
@group(0) @binding(4)
var<storage, read> transforms: array<UiTransformSlot>;

// Per-instance transform slot index.
@group(0) @binding(5)
var<storage, read> instanceTransformIds: array<u32>;

struct SurfaceVsOutput {
  @builtin(position) clipPos: vec4<f32>,
  @location(0) localPx: vec2<f32>,
  @location(1) @interpolate(flat) instIdx: u32,
};

fn decodeHalf(h: u32) -> f32 {
  let signBits = (h & 0x8000u) << 16u;
  let expBits = (h >> 10u) & 0x1Fu;
  let mantBits = h & 0x03FFu;
  if (expBits == 0u) {
    if (mantBits == 0u) {
      return bitcast<f32>(signBits);
    }
    let subVal = f32(mantBits) * 5.960464477539063e-8;
    return select(subVal, -subVal, signBits != 0u);
  }
  if (expBits == 31u) {
    return bitcast<f32>(signBits | 0x7F800000u | (mantBits << 13u));
  }
  return bitcast<f32>(signBits | ((expBits + 112u) << 23u) | (mantBits << 13u));
}

fn unpackHalf2(packed: u32) -> vec2<f32> {
  return vec2<f32>(decodeHalf(packed & 0xFFFFu), decodeHalf((packed >> 16u) & 0xFFFFu));
}

@vertex
fn vs_main(
  @builtin(vertex_index) vIdx: u32,
  @builtin(instance_index) instIdx: u32,
) -> SurfaceVsOutput {
  var quad = array<vec2<f32>, 6>(
    vec2<f32>(-1.0, -1.0), vec2<f32>( 1.0, -1.0), vec2<f32>( 1.0,  1.0),
    vec2<f32>(-1.0, -1.0), vec2<f32>( 1.0,  1.0), vec2<f32>(-1.0,  1.0)
  );
  let inst = instances[instIdx];
  let unit = quad[vIdx];
  let dims = max(globals.viewport.xy, vec2<f32>(1.0, 1.0));

  let sqStroke = unpackHalf2(inst.radiiSquircleClip.z);
  let flags = (inst.radiiSquircleClip.w >> 16u) & 0xFFFFu;
  let strokeAlignBits = flags & 3u;

  let shOff = unpackHalf2(inst.shadowGlowPacked.x);
  let shBlurStr = unpackHalf2(inst.shadowGlowPacked.y);
  let glowHair = unpackHalf2(inst.shadowGlowPacked.z);
  let glowCol = unpack4x8unorm(inst.colorsPacked.z);
  let focusCol = unpack4x8unorm(inst.colorsPacked.w);
  let focusGeom = unpackHalf2(inst.pointerFocusPacked.z);

  let shadowPad = length(shOff) + shBlurStr.x * 3.0 + 18.0;
  let glowPad = select(0.0, glowHair.x * 2.6 + 8.0, glowCol.a > 0.003);
  let strokeOutPad = select(0.0, sqStroke.y, strokeAlignBits == 1u || strokeAlignBits == 2u) + 4.0;
  let focusPad = select(0.0, focusGeom.x + focusGeom.y + 12.0, focusCol.a > 0.01);
  let margin = max(max(shadowPad, glowPad), max(strokeOutPad, focusPad));

  let xform = transforms[instanceTransformIds[instIdx]];
  let expandHalf = inst.rect.zw + vec2<f32>(margin, margin);
  let localPos = unit * expandHalf;
  let transformedCenter = (inst.rect.xy - xform.origin) * xform.scale + xform.origin + xform.offset;
  let screenPx = transformedCenter + localPos * xform.scale + globals.flags.zw;

  let ndc = vec2<f32>(
    (screenPx.x / dims.x) * 2.0 - 1.0,
    1.0 - (screenPx.y / dims.y) * 2.0
  );

  var outData: SurfaceVsOutput;
  outData.clipPos = vec4<f32>(ndc, instanceDepths[instIdx], 1.0);
  outData.localPx = localPos;
  outData.instIdx = instIdx;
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
  let inst = instances[inp.instIdx];
  let p = inp.localPx;

  // GPU shared clip-rect culling (keeps Surfaces across different ScrollViews in 1 draw call).
  // `cRect` and `inst.rect` share the same untranslated logical UI coordinate space.
  let clipIdx = inst.radiiSquircleClip.w & 0xFFFFu;
  if (clipIdx > 0u) {
    let xform = transforms[instanceTransformIds[inp.instIdx]];
    let rawClip = clipRects[clipIdx];
    let transformClip = (xform.flags & 1u) != 0u;
    let cMin = select(
      rawClip.xy,
      (rawClip.xy - xform.origin) * xform.scale + xform.origin + xform.offset,
      transformClip,
    );
    let cMax = select(
      rawClip.zw,
      (rawClip.zw - xform.origin) * xform.scale + xform.origin + xform.offset,
      transformClip,
    );
    let transformedCenter = (inst.rect.xy - xform.origin) * xform.scale + xform.origin + xform.offset;
    let localScreenPx = transformedCenter + p * xform.scale;
    if (localScreenPx.x < cMin.x || localScreenPx.y < cMin.y || localScreenPx.x > cMax.x || localScreenPx.y > cMax.y) {
      discard;
    }
  }

  let halfSize = inst.rect.zw;
  let rTop = unpackHalf2(inst.radiiSquircleClip.x);
  let rBot = unpackHalf2(inst.radiiSquircleClip.y);
  let radii = vec4<f32>(rTop.x, rTop.y, rBot.x, rBot.y);

  let sqStroke = unpackHalf2(inst.radiiSquircleClip.z);
  let squircle = sqStroke.x;
  let strokeW = sqStroke.y;

  let flags = (inst.radiiSquircleClip.w >> 16u) & 0xFFFFu;
  let strokeAlignBits = flags & 3u;
  let outerCornerMask = strokeAlignBits == 3u;
  let strokeAlign = select(f32(strokeAlignBits), 0.0, outerCornerMask);
  let legacyShadow = (flags & 4u) != 0u;
  let isLight = select(0.0, 1.0, (flags & 8u) != 0u);
  let concOn = (flags & 16u) != 0u;

  // Unpack premultiplied RGBA8 colors back to straight RGB + alpha for analytic shading.
  let fillPma = unpack4x8unorm(inst.colorsPacked.x);
  let fillCol = vec4<f32>(fillPma.rgb / max(fillPma.a, 0.0001), fillPma.a);
  let strokePma = unpack4x8unorm(inst.colorsPacked.y);
  let strokeCol = vec4<f32>(strokePma.rgb / max(strokePma.a, 0.0001), strokePma.a);
  let glowUnorm = unpack4x8unorm(inst.colorsPacked.z);
  let glowRgb = glowUnorm.rgb;
  let glowInt = glowUnorm.a * 1.5;
  let focusUnorm = unpack4x8unorm(inst.colorsPacked.w);
  let focusRgb = focusUnorm.rgb;
  let focusAlpha = focusUnorm.a;

  let shOff = unpackHalf2(inst.shadowGlowPacked.x);
  let shBlurStr = unpackHalf2(inst.shadowGlowPacked.y);
  let shBlur = shBlurStr.x;
  let shStr = shBlurStr.y;
  let glowHair = unpackHalf2(inst.shadowGlowPacked.z);
  let glowRad = glowHair.x;
  let hairlineStr = glowHair.y;
  let softParams = unpackHalf2(inst.shadowGlowPacked.w);
  let softHighlight = softParams.x;
  let softInsetDepth = softParams.y;

  let inner0 = unpackHalf2(inst.specFxPacked.x);
  let innerInt = inner0.x;
  let innerSpread = inner0.y;
  let inner1 = unpackHalf2(inst.specFxPacked.y);
  let innerAngle = inner1.x;
  let innerWarm = inner1.y;
  let gradFrost = unpackHalf2(inst.specFxPacked.z);
  let fillGradStr = gradFrost.x;
  let glassFrost = gradFrost.y;
  let tintOpacity = unpackHalf2(inst.specFxPacked.w);
  let shTintMix = tintOpacity.x;
  let opacityMul = clamp(tintOpacity.y, 0.0, 1.0);

  let ptrLocal = unpackHalf2(inst.pointerFocusPacked.x);
  let ptrMixHover = unpackHalf2(inst.pointerFocusPacked.y);
  let ptrMix = ptrMixHover.x;
  let hoverBoost = ptrMixHover.y;
  let focusGeom = unpackHalf2(inst.pointerFocusPacked.z);
  let focusGap = focusGeom.x;
  let focusW = focusGeom.y;
  let ambGrad = unpack4x8unorm(inst.pointerFocusPacked.w);
  let ambRgb = ambGrad.rgb;
  let gradStrokeStr = ambGrad.a;

  let concPad = f32((flags >> 5u) & 63u);
  let ditherStr = f32((flags >> 11u) & 31u) * (0.04 / 31.0);

  let dist = sdRoundedBox4(p, halfSize, radii, squircle);

  // Outer-corner spandrel mask mode (`strokeAlignBits == 3`): interior stays transparent for
  // panel children; the 4 outer corner spandrels inside the bounding rect (`boxDist <= 0`) are
  // filled with `fillCol` and the Inside-aligned stroke is composited cleanly on top.
  if (outerCornerMask) {
    if (dist < -(strokeW + 1.5)) {
      discard;
    }
    let boxDist = max(abs(p.x) - halfSize.x, abs(p.y) - halfSize.y);
    var accMask = vec4<f32>(0.0, 0.0, 0.0, 0.0);
    if (fillCol.a > 0.001) {
      let inBox = 1.0 - smoothstep(-0.05, 0.45, boxDist);
      let outRound = smoothstep(-0.5, 0.5, dist);
      let spandrelMask = inBox * outRound;
      if (spandrelMask > 0.001) {
        accMask = overPma(accMask, fillCol.rgb, spandrelMask * fillCol.a);
      }
    }
    if (strokeW > 0.05 && strokeCol.a > 0.005) {
      let strokeDist = abs(dist + strokeW * 0.5) - strokeW * 0.5;
      let strokeMask = 1.0 - smoothstep(-0.68, 0.68, strokeDist);
      if (strokeMask > 0.001) {
        accMask = overPma(accMask, strokeCol.rgb, strokeMask * strokeCol.a);
      }
    }
    if (accMask.a <= 0.001) {
      discard;
    }
    let outA = accMask.a * opacityMul;
    let outRgb = accMask.rgb * opacityMul;
    if (globals.flags.x > 1.5) {
      let straight = outRgb / max(outA, 0.0001);
      let linearRgb = srgbToLinear(clamp(straight, vec3<f32>(0.0), vec3<f32>(1.0)));
      return vec4<f32>(linearRgb * outA, outA);
    }
    if (globals.flags.x > 0.5) {
      return vec4<f32>(outRgb, outA);
    }
    return vec4<f32>(outRgb / max(outA, 0.0001), outA);
  }

  // Opaque Center Fast-Path: skip 4x SDF normal gradients, 3-layer erf() shadows,
  // outer glow, focus ring, and directional stroke when safely inside pure solid interior.
  let safeInteriorMargin = max(select(0.0, innerSpread, innerInt > 0.005), strokeW) + 2.0;
  if (
    fillCol.a >= 0.999
    && opacityMul >= 0.999
    && dist < -safeInteriorMargin
    && glassFrost <= 0.01
    && ptrMix <= 0.01
    && !concOn
    && softInsetDepth <= 0.005
    && fillGradStr <= 0.005
  ) {
    let grain = interleavedNoise(inp.clipPos.xy) * ditherStr;
    let fastRgb = clamp(fillCol.rgb + vec3<f32>(grain), vec3<f32>(0.0), vec3<f32>(1.0));
    if (globals.flags.x > 1.5) {
      return vec4<f32>(srgbToLinear(fastRgb), 1.0);
    }
    return vec4<f32>(fastRgb, 1.0);
  }

  let eps = 0.65;
  let gradX = sdRoundedBox4(p + vec2<f32>(eps, 0.0), halfSize, radii, squircle) - sdRoundedBox4(p - vec2<f32>(eps, 0.0), halfSize, radii, squircle);
  let gradY = sdRoundedBox4(p + vec2<f32>(0.0, eps), halfSize, radii, squircle) - sdRoundedBox4(p - vec2<f32>(0.0, eps), halfSize, radii, squircle);
  let norm2 = normalize(vec2<f32>(gradX, gradY) + vec2<f32>(0.0, -0.0001));

  let baseLight = vec2<f32>(cos(innerAngle), sin(innerAngle));
  let ptrDir = normalize(ptrLocal + vec2<f32>(0.0, -1.0));
  let lightVec = normalize(mix(baseLight, ptrDir, ptrMix * 0.68));
  let ndl = clamp(dot(norm2, lightVec) * 0.5 + 0.5, 0.0, 1.0);

  var acc = vec4<f32>(0.0, 0.0, 0.0, 0.0);

  // 1) 阴影阶段（第三代三层解析阴影 ↔ 旧版死黑硬影 + Soft UI 左上亮部阴影）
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

    if (softHighlight > 0.005 && softInsetDepth <= 0.005) {
      let hiOff = -shOff * 0.85;
      let hiSigma = max(3.0, shBlur * 0.62);
      let dHi = sdRoundedBox4(p - hiOff, halfSize, radii, squircle);
      let covHi = 0.5 * (1.0 - erf_approx(dHi / (hiSigma * 1.41421356)));
      let hiRgb = select(vec3<f32>(0.85, 0.90, 1.0), vec3<f32>(1.0, 1.0, 1.0), isLight > 0.5);
      acc = overPma(acc, hiRgb, covHi * clamp(softHighlight * select(0.18, 0.68, isLight > 0.5), 0.0, 0.82));
    }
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

  // 4) Surface 本体填充 + 光标柔光 + 同心圆角子容器 + 内反光 + 1px 发丝线 + Soft UI 凹陷双内影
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

    if (softInsetDepth > 0.005) {
      let insetSpread = max(4.0, shBlur * 0.55);
      let dInDark = sdRoundedBox4(p - vec2<f32>(insetSpread * 0.32, insetSpread * 0.32), halfSize, radii, squircle);
      let inDarkMask = smoothstep(-insetSpread, 0.0, dInDark) * frameMask;
      let dInHi = sdRoundedBox4(p + vec2<f32>(insetSpread * 0.32, insetSpread * 0.32), halfSize, radii, squircle);
      let inHiMask = smoothstep(-insetSpread, 0.0, dInHi) * frameMask;
      let darkCol = select(vec3<f32>(0.02, 0.03, 0.05), vec3<f32>(0.55, 0.58, 0.65), isLight > 0.5);
      let hiCol = select(vec3<f32>(0.78, 0.85, 0.98), vec3<f32>(1.0, 1.0, 1.0), isLight > 0.5);
      let depthFactor = clamp(softInsetDepth, 0.0, 1.5);
      surfRgb = mix(surfRgb, darkCol, clamp(inDarkMask * depthFactor * select(0.42, 0.28, isLight > 0.5), 0.0, 0.65));
      surfRgb = mix(surfRgb, hiCol, clamp(inHiMask * max(softHighlight, 0.35) * depthFactor * select(0.16, 0.45, isLight > 0.5), 0.0, 0.55));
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
  if (acc.a > 0.005) {
    let grain = interleavedNoise(inp.clipPos.xy) * ditherStr * acc.a;
    acc = vec4<f32>(clamp(acc.rgb + vec3<f32>(grain), vec3<f32>(0.0), vec3<f32>(1.0)), acc.a);
  }

  let outA = acc.a * opacityMul;
  let outRgb = acc.rgb * opacityMul;
  if (globals.flags.x > 1.5) {
    let straight = outRgb / max(outA, 0.0001);
    let linearRgb = srgbToLinear(clamp(straight, vec3<f32>(0.0), vec3<f32>(1.0)));
    return vec4<f32>(linearRgb * outA, outA);
  }
  if (globals.flags.x > 0.5) {
    return vec4<f32>(outRgb, outA);
  }
  return vec4<f32>(outRgb / max(outA, 0.0001), outA);
}
