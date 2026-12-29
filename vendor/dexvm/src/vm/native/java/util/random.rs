//! java.util.Random host shims.

use crate::vm::native::*;

// java.util.Random
// ---------------------------------------------------------------------------

pub(crate) fn rand_next(seed: &mut u64) -> u64 {
    let mut x = *seed;
    if x == 0 {
        x = 0x9E37_79B9_7F4A_7C15;
    }
    x ^= x >> 12;
    x ^= x << 25;
    x ^= x >> 27;
    *seed = x;
    x.wrapping_mul(0x2545_F491_4F6C_DD1D)
}

const MULTIPLIER: u64 = 0x5_DEEC_E66D;
const MASK: u64 = (1 << 48) - 1;

/// `Random.next(bits)`.
fn next_bits(state: &mut u64, bits: u32) -> i32 {
    *state = state.wrapping_mul(MULTIPLIER).wrapping_add(0xB) & MASK;
    (*state >> (48 - bits)) as i32
}

fn random_state(vm: &mut Vm, random: JValue) -> Result<&mut u64, NatErr> {
    if !matches!(payload(vm, random), Some(Native::Random(_))) {
        return Err(npe(vm));
    }
    match payload_mut(vm, random) {
        Some(Native::Random(state)) => Ok(state),
        _ => unreachable!("payload checked"),
    }
}

pub(crate) fn random_init(vm: &mut Vm, args: &[JValue]) -> R {
    let seed = ((now_millis() as u64) ^ next_random_u64()) & MASK;
    let Some(n) = payload_mut(vm, args[0]) else {
        return Err(npe(vm));
    };
    match n {
        Native::Random(dst) => *dst = seed,
        _ => return Err(npe(vm)),
    }
    Ok(JValue::Null)
}

pub(crate) fn random_init_seed(vm: &mut Vm, args: &[JValue]) -> R {
    let seed = (long_of(vm, args[1]) as u64 ^ MULTIPLIER) & MASK;
    let Some(n) = payload_mut(vm, args[0]) else {
        return Err(npe(vm));
    };
    match n {
        Native::Random(dst) => *dst = seed,
        _ => return Err(npe(vm)),
    }
    Ok(JValue::Null)
}

pub(crate) fn random_next_int(vm: &mut Vm, args: &[JValue]) -> R {
    Ok(JValue::Int(next_bits(random_state(vm, args[0])?, 32)))
}

pub(crate) fn random_next_int_bound(vm: &mut Vm, args: &[JValue]) -> R {
    let bound = int_of(vm, args[1]);
    if bound <= 0 {
        return Err(iae(vm, "bound must be positive"));
    }
    let state = random_state(vm, args[0])?;
    if bound & (bound - 1) == 0 {
        let bits = i64::from(next_bits(state, 31));
        return Ok(JValue::Int((i64::from(bound) * bits >> 31) as i32));
    }
    loop {
        let bits = next_bits(state, 31);
        let value = bits % bound;
        // Rejects the incomplete last interval.
        if bits.wrapping_sub(value).wrapping_add(bound - 1) >= 0 {
            return Ok(JValue::Int(value));
        }
    }
}

pub(crate) fn random_next_long(vm: &mut Vm, args: &[JValue]) -> R {
    let state = random_state(vm, args[0])?;
    let high = i64::from(next_bits(state, 32)) << 32;
    Ok(JValue::Long(high.wrapping_add(i64::from(next_bits(state, 32)))))
}

pub(crate) fn random_next_double(vm: &mut Vm, args: &[JValue]) -> R {
    let state = random_state(vm, args[0])?;
    let high = i64::from(next_bits(state, 26)) << 27;
    let bits = high + i64::from(next_bits(state, 27));
    Ok(JValue::Double(bits as f64 / (1u64 << 53) as f64))
}

pub(crate) fn random_next_float(vm: &mut Vm, args: &[JValue]) -> R {
    let bits = next_bits(random_state(vm, args[0])?, 24);
    Ok(JValue::Float(bits as f32 / (1u32 << 24) as f32))
}

pub(crate) fn random_next_boolean(vm: &mut Vm, args: &[JValue]) -> R {
    Ok(JValue::Int(next_bits(random_state(vm, args[0])?, 1)))
}

pub(crate) fn random_next_bytes(vm: &mut Vm, args: &[JValue]) -> R {
    let len = bytes_of(vm, args[1]).ok_or_else(|| npe(vm))?.len();
    let state = random_state(vm, args[0])?;
    let mut bytes = Vec::with_capacity(len + 3);
    while bytes.len() < len {
        bytes.extend(next_bits(state, 32).to_le_bytes().map(|b| b as i8));
    }
    bytes.truncate(len);
    if let Some(Native::Array(ArrayData::Byte(target))) = payload_mut(vm, args[1]) {
        *target = bytes;
    }
    Ok(JValue::Null)
}

pub(crate) fn random_set_seed(vm: &mut Vm, args: &[JValue]) -> R {
    let seed = (long_of(vm, args[1]) as u64 ^ MULTIPLIER) & MASK;
    let Some(n) = payload_mut(vm, args[0]) else {
        return Err(npe(vm));
    };
    match n {
        Native::Random(dst) => *dst = seed,
        _ => return Err(npe(vm)),
    }
    Ok(JValue::Null)
}

/// Native methods for Ljava/util/Random;
pub(crate) const TABLE: &[NativeEntry] = &[
    ne!("Ljava/util/Random;", "<init>", "()V", true, random_init),
    ne!(
        "Ljava/util/Random;",
        "<init>",
        "(J)V",
        true,
        random_init_seed
    ),
    ne!(
        "Ljava/util/Random;",
        "nextInt",
        "()I",
        true,
        random_next_int
    ),
    ne!(
        "Ljava/util/Random;",
        "nextInt",
        "(I)I",
        true,
        random_next_int_bound
    ),
    ne!(
        "Ljava/util/Random;",
        "nextLong",
        "()J",
        true,
        random_next_long
    ),
    ne!(
        "Ljava/util/Random;",
        "nextDouble",
        "()D",
        true,
        random_next_double
    ),
    ne!(
        "Ljava/util/Random;",
        "nextFloat",
        "()F",
        true,
        random_next_float
    ),
    ne!(
        "Ljava/util/Random;",
        "nextBoolean",
        "()Z",
        true,
        random_next_boolean
    ),
    ne!(
        "Ljava/util/Random;",
        "nextBytes",
        "([B)V",
        true,
        random_next_bytes
    ),
    ne!(
        "Ljava/util/Random;",
        "setSeed",
        "(J)V",
        true,
        random_set_seed
    ),
];
