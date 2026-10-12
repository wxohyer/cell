// Exact dot of the received binary32 bits. No floating arithmetic precedes
// the final bitcast. Caller must check valid, then integer sign, then underflow.
// This helper does not certify the upstream normal/direction construction.
struct RoughDotResult {
    value: f32,
    bits: u32,
    sign: i32,
    // Exact positive sum whose round-to-nearest-even value is +0.
    underflow: bool,
    valid: bool,
}
struct RoughDotWords { limb: array<u32, 10> }
struct RoughDotProduct { lo: u32, hi: u32 }

// a,b are at most 24 bits. middle < 2^25, lo multiplication fits u32,
// and the final hi is at most 16 bits. All carry arithmetic is unsigned.
fn rough_dot_mul24(a: u32, b: u32) -> RoughDotProduct {
    let al = a & 65535u;
    let ah = a >> 16u;
    let bl = b & 65535u;
    let bh = b >> 16u;
    let low = al * bl;
    let middle = ah * bl + al * bh;
    let lo = low + ((middle & 65535u) << 16u);
    let hi = ah * bh + (middle >> 16u) + select(0u, 1u, lo < low);
    return RoughDotProduct(lo, hi);
}

// Product occupies at most 48 bits, shift is in [0,252]. Its highest
// possible occupied bit is 299 after summing three admitted products;
// 320 bits therefore covers the complete Q298 signed-dot magnitude.
fn rough_dot_place(product: RoughDotProduct, shift: u32) -> RoughDotWords {
    var out: RoughDotWords;
    let slot = shift >> 5u;
    let offset = shift & 31u;
    if offset == 0u {
        out.limb[slot] = product.lo;
        out.limb[slot + 1u] = product.hi;
    } else {
        out.limb[slot] = product.lo << offset;
        out.limb[slot + 1u] = (product.hi << offset) | (product.lo >> (32u - offset));
        out.limb[slot + 2u] = product.hi >> (32u - offset);
    }
    return out;
}

fn rough_dot_compare(a: RoughDotWords, b: RoughDotWords) -> i32 {
    for (var i = 10u; i > 0u; i--) {
        let slot = i - 1u;
        if a.limb[slot] < b.limb[slot] { return -1; }
        if a.limb[slot] > b.limb[slot] { return 1; }
    }
    return 0;
}

fn rough_dot_add(a: RoughDotWords, b: RoughDotWords) -> RoughDotWords {
    var out: RoughDotWords;
    var carry = 0u;
    for (var i = 0u; i < 10u; i++) {
        let sum = a.limb[i] + b.limb[i];
        let next = sum + carry;
        carry = select(0u, 1u, (sum < a.limb[i]) || (next < sum));
        out.limb[i] = next;
    }
    // Domain bound prevents a carry past limb9. This is not a generic
    // arbitrary-width integer API.
    return out;
}

// Precondition a>=b, established by rough_dot_compare.
fn rough_dot_subtract(a: RoughDotWords, b: RoughDotWords) -> RoughDotWords {
    var out: RoughDotWords;
    var borrow = 0u;
    for (var i = 0u; i < 10u; i++) {
        let difference = a.limb[i] - b.limb[i];
        let next = difference - borrow;
        borrow = select(0u, 1u, (a.limb[i] < b.limb[i]) || (difference < borrow));
        out.limb[i] = next;
    }
    return out;
}

fn rough_dot_highest(a: RoughDotWords) -> i32 {
    for (var i = 10u; i > 0u; i--) {
        let slot = i - 1u;
        let word = a.limb[slot];
        if word != 0u {
            return i32(slot * 32u + 31u - countLeadingZeros(word));
        }
    }
    return -1;
}

fn rough_dot_bit(a: RoughDotWords, index: u32) -> bool {
    return ((a.limb[index >> 5u] >> (index & 31u)) & 1u) != 0u;
}

// True if any bit below the exclusive bit limit is set.
fn rough_dot_sticky(a: RoughDotWords, limit: u32) -> bool {
    let slot = limit >> 5u;
    let remainder = limit & 31u;
    for (var i = 0u; i < slot; i++) {
        if a.limb[i] != 0u { return true; }
    }
    if remainder != 0u {
        return (a.limb[slot] & ((1u << remainder) - 1u)) != 0u;
    }
    return false;
}

// Low 32 bits after shifting right. Current rounding shifts are [149,276].
fn rough_dot_extract(a: RoughDotWords, shift: u32) -> u32 {
    let slot = shift >> 5u;
    let offset = shift & 31u;
    var out = a.limb[slot] >> offset;
    if offset != 0u && slot + 1u < 10u {
        out |= a.limb[slot + 1u] << (32u - offset);
    }
    return out;
}

fn rough_dot_round_bits(magnitude: RoughDotWords, negative: bool) -> u32 {
    let highest = rough_dot_highest(magnitude);
    if highest < 0 { return 0u; }
    var exponent = highest - 298;
    var shift = 149u; // f32 subnormal unit = 2^-149 = 2^149 in Q298.
    if exponent >= -126 { shift = u32(highest - 23); }
    var significand = rough_dot_extract(magnitude, shift);
    let guard = rough_dot_bit(magnitude, shift - 1u);
    let sticky = rough_dot_sticky(magnitude, shift - 1u);
    if guard && (sticky || (significand & 1u) != 0u) {
        significand += 1u;
    }
    let sign_bit = select(0u, 0x80000000u, negative);
    if exponent < -126 {
        // Rounding can promote max subnormal to min normal (0x00800000).
        return sign_bit | significand;
    }
    if significand == 0x01000000u {
        significand >>= 1u;
        exponent += 1;
    }
    return sign_bit | (u32(exponent + 127) << 23u) | (significand & 0x007fffffu);
}

fn rough_dot(a: vec3<f32>, b: vec3<f32>) -> RoughDotResult {
    let abits = bitcast<vec3<u32>>(a);
    let bbits = bitcast<vec3<u32>>(b);
    let amag = abits & vec3<u32>(0x7fffffffu);
    let bmag = bbits & vec3<u32>(0x7fffffffu);
    // 0x3f800020 = exactly 1+2^-18. The ordered integer comparison also
    // rejects NaN and infinity. Subnormal input bits are accepted, not flushed.
    if any(amag > vec3<u32>(0x3f800020u)) || any(bmag > vec3<u32>(0x3f800020u)) {
        return RoughDotResult(0.0, 0u, 0, false, false);
    }
    var magnitude: RoughDotWords;
    var direction = 0;
    for (var i = 0u; i < 3u; i++) {
        let ae = amag[i] >> 23u;
        let be = bmag[i] >> 23u;
        var am = amag[i] & 0x007fffffu;
        var bm = bmag[i] & 0x007fffffu;
        if ae != 0u { am |= 0x00800000u; }
        if be != 0u { bm |= 0x00800000u; }
        if am == 0u || bm == 0u { continue; }
        let product = rough_dot_mul24(am, bm);
        let term = rough_dot_place(product, max(ae, 1u) + max(be, 1u) - 2u);
        let term_negative = ((abits[i] ^ bbits[i]) & 0x80000000u) != 0u;
        let term_direction = select(1, -1, term_negative);
        if direction == 0 {
            magnitude = term;
            direction = term_direction;
        } else if direction == term_direction {
            magnitude = rough_dot_add(magnitude, term);
        } else {
            let order = rough_dot_compare(magnitude, term);
            if order > 0 {
                magnitude = rough_dot_subtract(magnitude, term);
            } else if order < 0 {
                magnitude = rough_dot_subtract(term, magnitude);
                direction = term_direction;
            } else {
                magnitude = RoughDotWords();
                direction = 0;
            }
        }
    }
    let bits = rough_dot_round_bits(magnitude, direction < 0);
    let underflow = direction > 0 && (bits & 0x7fffffffu) == 0u;
    return RoughDotResult(bitcast<f32>(bits), bits, direction, underflow, true);
}
