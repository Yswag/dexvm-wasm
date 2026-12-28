//! `java.util.zip.CRC32`; the payload is the checksum so far.

use crate::vm::native::*;

fn crc32_init(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(JValue::Obj(this)) = args.first().copied() else {
        return Err(npe(vm));
    };
    vm.arena.objects[this as usize].native = Some(Native::LongBox(0));
    Ok(JValue::Null)
}

fn crc32_step(crc: u32, bytes: &[u8]) -> u32 {
    !bytes.iter().fold(!crc, |mut crc, byte| {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xEDB8_8320 & (crc & 1).wrapping_neg());
        }
        crc
    })
}

fn crc32_update(vm: &mut Vm, args: &[JValue]) -> R {
    let bytes = bytes_of(vm, args[1]).ok_or_else(|| npe(vm))?;
    match payload_mut(vm, args[0]) {
        Some(Native::LongBox(crc)) => *crc = i64::from(crc32_step(*crc as u32, &bytes)),
        _ => return Err(npe(vm)),
    }
    Ok(JValue::Null)
}

fn crc32_get_value(vm: &mut Vm, args: &[JValue]) -> R {
    match payload(vm, args[0]) {
        Some(Native::LongBox(crc)) => Ok(JValue::Long(*crc)),
        _ => Err(npe(vm)),
    }
}

pub(crate) const TABLE: &[NativeEntry] = &[
    ne!("Ljava/util/zip/CRC32;", "<init>", "()V", true, crc32_init),
    ne!("Ljava/util/zip/CRC32;", "update", "([B)V", true, crc32_update),
    ne!("Ljava/util/zip/CRC32;", "getValue", "()J", true, crc32_get_value),
];

#[cfg(test)]
mod tests {
    use super::crc32_step;

    #[test]
    fn crc32_matches_the_check_value() {
        assert_eq!(crc32_step(0, b"123456789"), 0xCBF4_3926);
        assert_eq!(crc32_step(crc32_step(0, b"1234"), b"56789"), 0xCBF4_3926);
    }
}
