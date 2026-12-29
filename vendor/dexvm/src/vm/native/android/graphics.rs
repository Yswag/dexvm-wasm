//! android.graphics host shims: Bitmap, Canvas, Paint, Rect and BitmapFactory.
//! PNG/JPEG/WebP are decoded and encoded natively (png, zune, image-webp,
//! jpeg-encoder).

use super::*;
use crate::vm::native::output_stream_append;

fn bitmap_parts(vm: &mut Vm, v: JValue) -> Result<(i32, i32, Vec<u32>), NatErr> {
    match payload(vm, v) {
        Some(Native::Bitmap {
            width,
            height,
            pixels,
        }) => Ok((*width, *height, pixels.clone())),
        _ => Err(npe(vm)),
    }
}

fn bitmap_mut(vm: &mut Vm, v: JValue) -> Result<&mut Native, NatErr> {
    if !matches!(payload(vm, v), Some(Native::Bitmap { .. })) {
        return Err(npe(vm));
    }
    let err = npe(vm);
    match payload_mut(vm, v) {
        Some(payload) => Ok(payload),
        None => Err(err),
    }
}

fn bitmap_alloc(vm: &mut Vm, width: i32, height: i32, pixels: Vec<u32>) -> R {
    alloc(
        vm,
        "Landroid/graphics/Bitmap;",
        Native::Bitmap {
            width,
            height,
            pixels,
        },
    )
}

fn bitmap_rect_ok(
    vm: &mut Vm,
    width: i32,
    height: i32,
    region: (i32, i32, i32, i32, i32, i32),
) -> Result<(i32, i32), NatErr> {
    let (offset, stride, x, y, w, h) = region;
    if stride <= 0 || w < 0 || h < 0 || x < 0 || y < 0 || x + w > width || y + h > height {
        return Err(iae(vm, "pixel region out of bounds"));
    }
    Ok((offset, stride))
}

pub(crate) fn bitmap_get_width(vm: &mut Vm, args: &[JValue]) -> R {
    Ok(JValue::Int(bitmap_parts(vm, args[0])?.0))
}

pub(crate) fn bitmap_get_height(vm: &mut Vm, args: &[JValue]) -> R {
    Ok(JValue::Int(bitmap_parts(vm, args[0])?.1))
}

pub(crate) fn bitmap_get_pixel(vm: &mut Vm, args: &[JValue]) -> R {
    let (width, height, pixels) = bitmap_parts(vm, args[0])?;
    let x = int_of(vm, args[1]);
    let y = int_of(vm, args[2]);
    if x < 0 || y < 0 || x >= width || y >= height {
        return Err(aioobe(vm, x.max(y), width.max(height).max(1)));
    }
    Ok(JValue::Int(pixels[(y * width + x) as usize] as i32))
}

pub(crate) fn bitmap_get_pixels(vm: &mut Vm, args: &[JValue]) -> R {
    let (width, height, pixels) = bitmap_parts(vm, args[0])?;
    let offset = int_of(vm, args[2]);
    let stride = int_of(vm, args[3]);
    let x = int_of(vm, args[4]);
    let y = int_of(vm, args[5]);
    let w = int_of(vm, args[6]);
    let h = int_of(vm, args[7]);
    let (offset, stride) = bitmap_rect_ok(vm, width, height, (offset, stride, x, y, w, h))?;
    let Some(Native::Array(ArrayData::Int(vals))) = payload_mut(vm, args[1]) else {
        return Err(npe(vm));
    };
    for row in 0..h {
        for col in 0..w {
            let src = ((y + row) * width + x + col) as usize;
            let dst = offset as usize + (row as usize * stride as usize + col as usize);
            let Some(slot) = vals.get_mut(dst) else {
                return Err(iae(vm, "getPixels destination too small"));
            };
            *slot = pixels[src] as i32;
        }
    }
    Ok(JValue::Null)
}

pub(crate) fn bitmap_set_pixels(vm: &mut Vm, args: &[JValue]) -> R {
    let (width, height, _) = bitmap_parts(vm, args[0])?;
    let offset = int_of(vm, args[2]);
    let stride = int_of(vm, args[3]);
    let x = int_of(vm, args[4]);
    let y = int_of(vm, args[5]);
    let w = int_of(vm, args[6]);
    let h = int_of(vm, args[7]);
    let (offset, stride) = bitmap_rect_ok(vm, width, height, (offset, stride, x, y, w, h))?;
    let Some(Native::Array(ArrayData::Int(vals))) = payload(vm, args[1]) else {
        return Err(npe(vm));
    };
    let vals = vals.clone();
    let src_max = offset + (h - 1) * stride + (w - 1);
    if src_max >= vals.len() as i32 {
        return Err(iae(vm, "setPixels source too small"));
    }
    let Native::Bitmap { pixels, .. } = bitmap_mut(vm, args[0])? else {
        unreachable!("payload checked")
    };
    for row in 0..h {
        for col in 0..w {
            let src = offset as usize + (row as usize * stride as usize + col as usize);
            pixels[((y + row) * width + x + col) as usize] = vals[src] as u32;
        }
    }
    Ok(JValue::Null)
}

pub(crate) fn bitmap_recycle(_vm: &mut Vm, _args: &[JValue]) -> R {
    Ok(JValue::Null)
}

pub(crate) fn bitmap_erase_color(vm: &mut Vm, args: &[JValue]) -> R {
    let color = int_of(vm, args[1]) as u32;
    let Native::Bitmap { pixels, .. } = bitmap_mut(vm, args[0])? else {
        unreachable!("payload checked")
    };
    pixels.fill(color);
    Ok(JValue::Null)
}

pub(crate) fn bitmap_copy(vm: &mut Vm, args: &[JValue]) -> R {
    let (width, height, pixels) = bitmap_parts(vm, args[0])?;
    bitmap_alloc(vm, width, height, pixels)
}

pub(crate) fn bitmap_create_empty(vm: &mut Vm, args: &[JValue]) -> R {
    let width = int_of(vm, args[0]);
    let height = int_of(vm, args[1]);
    if width <= 0 || height <= 0 {
        return Err(iae(vm, "width and height must be > 0"));
    }
    bitmap_alloc(vm, width, height, vec![0; (width * height) as usize])
}

pub(crate) fn bitmap_crop(vm: &mut Vm, args: &[JValue]) -> R {
    let (width, height, pixels) = bitmap_parts(vm, args[0])?;
    let x = int_of(vm, args[1]);
    let y = int_of(vm, args[2]);
    let w = int_of(vm, args[3]);
    let h = int_of(vm, args[4]);
    if x < 0 || y < 0 || w < 0 || h < 0 || x + w > width || y + h > height {
        return Err(iae(vm, "crop region out of bounds"));
    }
    let mut cropped = Vec::with_capacity((w * h) as usize);
    for row in 0..h {
        let start = ((y + row) * width + x) as usize;
        cropped.extend_from_slice(&pixels[start..start + w as usize]);
    }
    bitmap_alloc(vm, w, h, cropped)
}

pub(crate) fn bitmap_compress(vm: &mut Vm, args: &[JValue]) -> R {
    let (width, height, pixels) = bitmap_parts(vm, args[0])?;
    let format = match args[1] {
        JValue::Int(i) => i,
        JValue::Obj(_) => match payload(vm, args[1]) {
            Some(Native::Enum { ordinal, .. }) => *ordinal,
            _ => -1,
        },
        _ => -1,
    };
    if width <= 0 || height <= 0 {
        return Ok(JValue::Int(0));
    }
    let mut rgba = Vec::with_capacity((width * height * 4) as usize);
    for &px in &pixels {
        rgba.push(((px >> 16) & 0xFF) as u8);
        rgba.push(((px >> 8) & 0xFF) as u8);
        rgba.push((px & 0xFF) as u8);
        rgba.push(((px >> 24) & 0xFF) as u8);
    }
    let quality = int_of(vm, args[2]).clamp(0, 100) as u8;
    let encoded = match format {
        // Bitmap.CompressFormat.JPEG
        0 => match jpeg_encode_rgba(width as u32, height as u32, &rgba, quality) {
            Ok(bytes) => bytes,
            Err(e) => {
                log::warn!("Bitmap.compress JPEG encode failed: {e}");
                return Ok(JValue::Int(0));
            }
        },
        // Bitmap.CompressFormat.PNG
        1 => match png_encode_rgba(width as u32, height as u32, &rgba) {
            Ok(bytes) => bytes,
            Err(_) => return Ok(JValue::Int(0)),
        },
        // Bitmap.CompressFormat.WEBP / WEBP_LOSSY / WEBP_LOSSLESS
        2 | 3 | 4 => match webp_encode_rgba(width as u32, height as u32, &rgba) {
            Ok(bytes) => bytes,
            Err(e) => {
                log::warn!("Bitmap.compress WEBP encode failed: {e}");
                return Ok(JValue::Int(0));
            }
        },
        _ => match png_encode_rgba(width as u32, height as u32, &rgba) {
            Ok(bytes) => bytes,
            Err(_) => return Ok(JValue::Int(0)),
        },
    };
    // wasm: compress(CompressFormat, int quality, OutputStream) -> stream is args[3], not args[2].
    output_stream_append(vm, args[3], &encoded)?;
    Ok(JValue::Int(1))
}

fn png_encode_rgba(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().map_err(|e| e.to_string())?;
    writer.write_image_data(rgba).map_err(|e| e.to_string())?;
    writer.finish().map_err(|e| e.to_string())?;
    Ok(out)
}

fn jpeg_encode_rgba(
    width: u32,
    height: u32,
    rgba: &[u8],
    quality: u8,
) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let encoder = jpeg_encoder::Encoder::new(&mut out, quality.max(1));
    encoder
        .encode(
            rgba,
            width as u16,
            height as u16,
            jpeg_encoder::ColorType::Rgba,
        )
        .map_err(|e| format!("{e:?}"))?;
    Ok(out)
}

fn webp_encode_rgba(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    image_webp::WebPEncoder::new(&mut out)
        .encode(rgba, width, height, image_webp::ColorType::Rgba8)
        .map_err(|e| format!("{e:?}"))?;
    Ok(out)
}

/// Decode PNG or JPEG bytes to RGBA using zune decoders. Returns
/// `(width, height, rgba)` or an error string.
fn decode_image_rgba(bytes: &[u8]) -> Result<(u32, u32, Vec<u8>), String> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return png_decoded_zune(bytes);
    }
    if bytes.starts_with(&[0xFF, 0xD8]) {
        return jpeg_decoded_zune(bytes);
    }
    if is_webp(bytes) {
        return webp_decoded(bytes);
    }
    Err("unsupported image format".into())
}

fn is_webp(bytes: &[u8]) -> bool {
    bytes.len() >= 12 && bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP"
}

/// Decodes a still WebP, or the first frame of an animated one.
fn webp_decoded(bytes: &[u8]) -> Result<(u32, u32, Vec<u8>), String> {
    let mut decoder = image_webp::WebPDecoder::new(std::io::Cursor::new(bytes))
        .map_err(|e| e.to_string())?;
    let (width, height) = decoder.dimensions();
    let size = decoder.output_buffer_size().ok_or("webp: too large")?;
    let mut data = vec![0; size];
    if decoder.is_animated() {
        decoder.read_frame(&mut data).map_err(|e| e.to_string())?;
    } else {
        decoder.read_image(&mut data).map_err(|e| e.to_string())?;
    }
    if !decoder.has_alpha() {
        data = data
            .chunks_exact(3)
            .flat_map(|c| [c[0], c[1], c[2], 255])
            .collect();
    }
    Ok((width, height, data))
}

fn png_decoded_zune(bytes: &[u8]) -> Result<(u32, u32, Vec<u8>), String> {
    use zune_png::zune_core::options::DecoderOptions;
    let options = DecoderOptions::default().png_set_add_alpha_channel(true);
    let mut decoder = zune_png::PngDecoder::new_with_options(
        zune_png::zune_core::bytestream::ZCursor::new(bytes),
        options,
    );
    let pixels = decoder.decode().map_err(|e| e.to_string())?;
    let info = decoder.info().ok_or("png: no info")?;
    let width = info.width;
    let height = info.height;
    let rgba = match pixels {
        zune_png::zune_core::result::DecodingResult::U8(data) => data,
        zune_png::zune_core::result::DecodingResult::U16(data) => {
            data.iter().map(|&v| (v >> 8) as u8).collect()
        }
        zune_png::zune_core::result::DecodingResult::F32(data) => data
            .iter()
            .map(|&v| (v.clamp(0.0, 1.0) * 255.0) as u8)
            .collect(),
        _ => unreachable!("DecodingResult is exhaustive"),
    };
    let out = match decoder.colorspace() {
        Some(zune_png::zune_core::colorspace::ColorSpace::RGBA) => rgba,
        Some(zune_png::zune_core::colorspace::ColorSpace::LumaA) => {
            let mut out = Vec::with_capacity(rgba.len() * 2);
            for c in rgba.chunks_exact(2) {
                out.extend_from_slice(&[c[0], c[0], c[0], c[1]]);
            }
            out
        }
        _ => {
            let mut out = Vec::with_capacity(rgba.len() * 2);
            for &c in &rgba {
                out.extend_from_slice(&[c, c, c, 255]);
            }
            out
        }
    };
    Ok((width as u32, height as u32, out))
}

fn jpeg_decoded_zune(bytes: &[u8]) -> Result<(u32, u32, Vec<u8>), String> {
    use zune_png::zune_core::options::DecoderOptions;
    let options = DecoderOptions::default()
        .jpeg_set_out_colorspace(zune_png::zune_core::colorspace::ColorSpace::RGBA);
    let mut decoder = zune_jpeg::JpegDecoder::new_with_options(
        zune_png::zune_core::bytestream::ZCursor::new(bytes),
        options,
    );
    let data = decoder.decode().map_err(|e| e.to_string())?;
    let info = decoder.info().ok_or("jpeg: no info")?;
    Ok((u32::from(info.width), u32::from(info.height), data))
}

fn jpeg_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    let mut pos = 2usize;
    while pos + 4 <= bytes.len() {
        if bytes[pos] != 0xFF {
            pos += 1;
            continue;
        }
        let marker = bytes[pos + 1];
        if marker == 0xD8 || marker == 0xD9 {
            return None;
        }
        if matches!(marker, 0xC0..=0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF) {
            if pos + 9 <= bytes.len() {
                let height = u16::from_be_bytes([bytes[pos + 5], bytes[pos + 6]]) as u32;
                let width = u16::from_be_bytes([bytes[pos + 7], bytes[pos + 8]]) as u32;
                return Some((width, height));
            }
            return None;
        }
        if marker == 0x01 || matches!(marker, 0xD0..=0xD7) {
            pos += 2;
            continue;
        }
        let len = u16::from_be_bytes([bytes[pos + 2], bytes[pos + 3]]) as usize;
        if len < 2 {
            return None;
        }
        pos += 2 + len;
    }
    None
}

fn webp_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() < 30 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WEBP" {
        return None;
    }
    if bytes.len() >= 34 && &bytes[12..16] == b"VP8 " {
        let width = u16::from_le_bytes([bytes[26], bytes[27]]) as u32 & 0x3FFF;
        let height = u16::from_le_bytes([bytes[28], bytes[29]]) as u32 & 0x3FFF;
        return Some((width, height));
    }
    if bytes.len() >= 25 && &bytes[12..16] == b"VP8L" {
        let bits = u32::from_le_bytes([bytes[21], bytes[22], bytes[23], bytes[24]]);
        let width = (bits & 0x3FFF) + 1;
        let height = ((bits >> 14) & 0x3FFF) + 1;
        return Some((width, height));
    }
    None
}

fn decode_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        if bytes.len() >= 24 {
            let width = u32::from_be_bytes(bytes[16..20].try_into().ok()?);
            let height = u32::from_be_bytes(bytes[20..24].try_into().ok()?);
            return Some((width, height));
        }
        return None;
    }
    if bytes.starts_with(&[0xFF, 0xD8]) {
        return jpeg_dimensions(bytes);
    }
    webp_dimensions(bytes)
}

fn rgb_to_argb_words(rgba: &[u8]) -> Vec<u32> {
    rgba.chunks_exact(4)
        .map(|c| {
            u32::from(c[3]) << 24 | u32::from(c[0]) << 16 | u32::from(c[1]) << 8 | u32::from(c[2])
        })
        .collect()
}

/// `BitmapFactory.decodeStream(...)`: PNG and JPEG via zune, WebP via image-webp.
// wasm: BitmapFactory.decodeStream and decodeByteArray are static (`instance: false`),
// so the stream / byte array is `args[0]`, not `args[1]`.
pub(crate) fn bitmap_factory_decode_stream(vm: &mut Vm, args: &[JValue]) -> R {
    let bytes = match args.first().and_then(|v| payload(vm, *v)) {
        Some(Native::ByteArrayInputStream { bytes, pos }) => {
            bytes[(*pos).min(bytes.len())..].to_vec()
        }
        _ => return Err(npe(vm)),
    };
    decode_bitmap_bytes(vm, &bytes)
}

pub(crate) fn bitmap_factory_decode_array(vm: &mut Vm, args: &[JValue]) -> R {
    let raw = args
        .first()
        .and_then(|v| bytes_of(vm, *v))
        .ok_or_else(|| npe(vm))?;
    let bytes = if args.len() >= 3 {
        let off = int_of(vm, args[1]).max(0) as usize;
        let len = int_of(vm, args[2]).max(0) as usize;
        let end = off.saturating_add(len).min(raw.len());
        if off <= end {
            &raw[off..end]
        } else {
            &raw[..]
        }
    } else {
        &raw[..]
    };
    decode_bitmap_bytes(vm, bytes)
}

pub(crate) fn bitmap_factory_decode_array_opts(vm: &mut Vm, args: &[JValue]) -> R {
    bitmap_factory_decode_array(vm, args)
}

fn decode_bitmap_bytes(vm: &mut Vm, bytes: &[u8]) -> R {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n")
        || bytes.starts_with(&[0xFF, 0xD8])
        || is_webp(bytes)
    {
        return match decode_image_rgba(bytes) {
            Ok((width, height, rgba)) => {
                bitmap_alloc(vm, width as i32, height as i32, rgb_to_argb_words(&rgba))
            }
            Err(e) => {
                log::warn!("BitmapFactory: decode failed: {e}");
                Ok(JValue::Null)
            }
        };
    }
    Ok(JValue::Null)
}
fn canvas_bitmap_id(vm: &mut Vm, v: JValue) -> Result<u32, NatErr> {
    match payload(vm, v) {
        Some(Native::Canvas { bitmap, .. }) => Ok(*bitmap),
        _ => Err(npe(vm)),
    }
}

pub(crate) fn canvas_init(vm: &mut Vm, args: &[JValue]) -> R {
    let bitmap = match args[1] {
        JValue::Obj(id) => id,
        _ => return Err(npe(vm)),
    };
    let Some(JValue::Obj(this)) = args.first().copied() else {
        return Err(npe(vm));
    };
    vm.arena.objects[this as usize].native = Some(Native::Canvas {
        bitmap,
        transform: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
        stack: Vec::new(),
    });
    Ok(JValue::Null)
}

fn blend_pixel(dst: u32, src: u32) -> u32 {
    let sa = (src >> 24) & 0xFF;
    if sa == 0 {
        return dst;
    }
    if sa == 255 {
        return src;
    }
    let da = (dst >> 24) & 0xFF;
    let sa_f = sa as f32 / 255.0;
    let da_f = da as f32 / 255.0;
    let inv = 1.0 - sa_f;
    let oa = sa_f + da_f * inv;
    if oa <= 0.0 {
        return 0;
    }
    let blend = |sc: u32, dc: u32| -> u32 {
        ((sc as f32 * sa_f + dc as f32 * da_f * inv) / oa)
            .round()
            .clamp(0.0, 255.0) as u32
    };
    let r = blend((src >> 16) & 0xFF, (dst >> 16) & 0xFF);
    let g = blend((src >> 8) & 0xFF, (dst >> 8) & 0xFF);
    let b = blend(src & 0xFF, dst & 0xFF);
    let a = (oa * 255.0).round().clamp(0.0, 255.0) as u32;
    (a << 24) | (r << 16) | (g << 8) | b
}

fn canvas_transform(vm: &mut Vm, v: JValue) -> Result<[f32; 6], NatErr> {
    match payload(vm, v) {
        Some(Native::Canvas { transform, .. }) => Ok(*transform),
        _ => Err(npe(vm)),
    }
}

fn inverse_transform(t: [f32; 6], cx: f32, cy: f32) -> Option<(f32, f32)> {
    let [a, b, c, d, tx, ty] = t;
    let det = a * d - b * c;
    if det.abs() < 1e-6 {
        return None;
    }
    let x = cx - tx;
    let y = cy - ty;
    Some(((d * x - c * y) / det, (-b * x + a * y) / det))
}

fn paint_color(vm: &Vm, v: JValue) -> u32 {
    match payload(vm, v) {
        Some(Native::Paint { color, .. }) => *color as u32,
        _ => 0xFF00_0000,
    }
}

pub(crate) fn canvas_draw_bitmap_rect(vm: &mut Vm, args: &[JValue]) -> R {
    let (src_w, src_h, src_px) = bitmap_parts(vm, args[1])?;
    let src = match payload(vm, args[2]) {
        Some(Native::Rect {
            left,
            top,
            right,
            bottom,
        }) => Some((*left, *top, *right, *bottom)),
        None if matches!(args[2], JValue::Null) => None,
        _ => return Err(npe(vm)),
    };
    let dst = match payload(vm, args[3]) {
        Some(Native::Rect {
            left,
            top,
            right,
            bottom,
        }) => Some((*left, *top, *right, *bottom)),
        None if matches!(args[3], JValue::Null) => None,
        _ => return Err(npe(vm)),
    };
    let canvas_id = canvas_bitmap_id(vm, args[0])?;
    let (canvas_w, canvas_h, _) = bitmap_parts(vm, JValue::Obj(canvas_id))?;
    let (dst_off_x, dst_off_y, dst_w, dst_h) = match dst {
        Some((l, t, r, b)) => (l, t, r - l, b - t),
        None => (0, 0, canvas_w, canvas_h),
    };
    let (sx, sy, sw, sh) = match src {
        Some((l, t, r, b)) => (l, t, r - l, b - t),
        None => (0, 0, src_w, src_h),
    };
    if sw <= 0 || sh <= 0 || dst_w <= 0 || dst_h <= 0 {
        return Ok(JValue::Null);
    }
    let transform = canvas_transform(vm, args[0])?;
    let Native::Bitmap { pixels, .. } = bitmap_mut(vm, JValue::Obj(canvas_id))? else {
        unreachable!("payload checked")
    };
    for dy in 0..canvas_h {
        for dx in 0..canvas_w {
            let Some((u, v)) = inverse_transform(transform, dx as f32 + 0.5, dy as f32 + 0.5)
            else {
                continue;
            };
            if u < dst_off_x as f32
                || v < dst_off_y as f32
                || u >= (dst_off_x + dst_w) as f32
                || v >= (dst_off_y + dst_h) as f32
            {
                continue;
            }
            let fx = (u - dst_off_x as f32) * sw as f32 / dst_w as f32;
            let fy = (v - dst_off_y as f32) * sh as f32 / dst_h as f32;
            let sx_px = sx + fx.floor() as i32;
            let sy_px = sy + fy.floor() as i32;
            if sx_px < sx || sy_px < sy || sx_px >= sx + sw || sy_px >= sy + sh {
                continue;
            }
            let Some(px) = src_px.get((sy_px * src_w + sx_px) as usize) else {
                continue;
            };
            let idx = (dy * canvas_w + dx) as usize;
            if let Some(slot) = pixels.get_mut(idx) {
                *slot = blend_pixel(*slot, *px);
            }
        }
    }
    Ok(JValue::Null)
}

pub(crate) fn canvas_draw_bitmap_xy(vm: &mut Vm, args: &[JValue]) -> R {
    let (src_w, src_h, src_px) = bitmap_parts(vm, args[1])?;
    let x = float_of(vm, args[2]);
    let y = float_of(vm, args[3]);
    let canvas_id = canvas_bitmap_id(vm, args[0])?;
    let (canvas_w, canvas_h, _) = bitmap_parts(vm, JValue::Obj(canvas_id))?;
    let transform = canvas_transform(vm, args[0])?;
    let Native::Bitmap { pixels, .. } = bitmap_mut(vm, JValue::Obj(canvas_id))? else {
        unreachable!("payload checked")
    };
    for dy in 0..canvas_h {
        for dx in 0..canvas_w {
            let Some((u, v)) = inverse_transform(transform, dx as f32 + 0.5, dy as f32 + 0.5)
            else {
                continue;
            };
            let fx = u - x;
            let fy = v - y;
            if fx < 0.0 || fy < 0.0 || fx >= src_w as f32 || fy >= src_h as f32 {
                continue;
            }
            let sx = fx.floor() as i32;
            let sy = fy.floor() as i32;
            let Some(px) = src_px.get((sy * src_w + sx) as usize) else {
                continue;
            };
            let idx = (dy * canvas_w + dx) as usize;
            if let Some(slot) = pixels.get_mut(idx) {
                *slot = blend_pixel(*slot, *px);
            }
        }
    }
    Ok(JValue::Null)
}

pub(crate) fn canvas_draw_color(vm: &mut Vm, args: &[JValue]) -> R {
    let color = int_of(vm, args[1]) as u32;
    let canvas_id = canvas_bitmap_id(vm, args[0])?;
    let Native::Bitmap { pixels, .. } = bitmap_mut(vm, JValue::Obj(canvas_id))? else {
        unreachable!()
    };
    for px in pixels.iter_mut() {
        *px = blend_pixel(*px, color);
    }
    Ok(JValue::Null)
}

fn canvas_draw_rect_impl(
    vm: &mut Vm,
    canvas: JValue,
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
    color: u32,
) -> R {
    let canvas_id = canvas_bitmap_id(vm, canvas)?;
    let (canvas_w, canvas_h, _) = bitmap_parts(vm, JValue::Obj(canvas_id))?;
    let transform = canvas_transform(vm, canvas)?;
    let Native::Bitmap { pixels, .. } = bitmap_mut(vm, JValue::Obj(canvas_id))? else {
        unreachable!("payload checked")
    };
    for dy in 0..canvas_h {
        for dx in 0..canvas_w {
            let Some((u, v)) = inverse_transform(transform, dx as f32 + 0.5, dy as f32 + 0.5)
            else {
                continue;
            };
            if u < left || u >= right || v < top || v >= bottom {
                continue;
            }
            let idx = (dy * canvas_w + dx) as usize;
            if let Some(slot) = pixels.get_mut(idx) {
                *slot = blend_pixel(*slot, color);
            }
        }
    }
    Ok(JValue::Null)
}

pub(crate) fn canvas_draw_rect_floats(vm: &mut Vm, args: &[JValue]) -> R {
    let color = paint_color(vm, args[5]);
    canvas_draw_rect_impl(
        vm,
        args[0],
        float_of(vm, args[1]),
        float_of(vm, args[2]),
        float_of(vm, args[3]),
        float_of(vm, args[4]),
        color,
    )
}

pub(crate) fn canvas_draw_rect_ints(vm: &mut Vm, args: &[JValue]) -> R {
    let color = paint_color(vm, args[5]);
    canvas_draw_rect_impl(
        vm,
        args[0],
        int_of(vm, args[1]) as f32,
        int_of(vm, args[2]) as f32,
        int_of(vm, args[3]) as f32,
        int_of(vm, args[4]) as f32,
        color,
    )
}

pub(crate) fn canvas_draw_rect_rect(vm: &mut Vm, args: &[JValue]) -> R {
    let (left, top, right, bottom) = match payload(vm, args[1]) {
        Some(Native::Rect {
            left,
            top,
            right,
            bottom,
        }) => (*left as f32, *top as f32, *right as f32, *bottom as f32),
        _ => return Err(npe(vm)),
    };
    let color = paint_color(vm, args[2]);
    canvas_draw_rect_impl(vm, args[0], left, top, right, bottom, color)
}

pub(crate) fn canvas_draw_rect_rectf(vm: &mut Vm, args: &[JValue]) -> R {
    let (left, top, right, bottom) = match payload(vm, args[1]) {
        Some(Native::RectF {
            left,
            top,
            right,
            bottom,
        }) => (*left, *top, *right, *bottom),
        _ => return Err(npe(vm)),
    };
    let color = paint_color(vm, args[2]);
    canvas_draw_rect_impl(vm, args[0], left, top, right, bottom, color)
}

pub(crate) fn canvas_noop(_vm: &mut Vm, _args: &[JValue]) -> R {
    Ok(JValue::Null)
}

pub(crate) fn canvas_save(_vm: &mut Vm, _args: &[JValue]) -> R {
    let vm = _vm;
    let Some(Native::Canvas {
        transform, stack, ..
    }) = payload_mut(vm, _args[0])
    else {
        return Err(npe(vm));
    };
    stack.push(*transform);
    Ok(JValue::Int(stack.len() as i32))
}

pub(crate) fn canvas_restore(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(Native::Canvas {
        transform, stack, ..
    }) = payload_mut(vm, args[0])
    else {
        return Err(npe(vm));
    };
    if let Some(saved) = stack.pop() {
        *transform = saved;
    }
    Ok(JValue::Null)
}

pub(crate) fn canvas_translate(vm: &mut Vm, args: &[JValue]) -> R {
    let dx = float_of(vm, args[1]);
    let dy = float_of(vm, args[2]);
    let Some(Native::Canvas { transform, .. }) = payload_mut(vm, args[0]) else {
        return Err(npe(vm));
    };
    transform[4] += transform[0] * dx + transform[2] * dy;
    transform[5] += transform[1] * dx + transform[3] * dy;
    Ok(JValue::Null)
}

pub(crate) fn canvas_rotate(vm: &mut Vm, args: &[JValue]) -> R {
    let radians = float_of(vm, args[1]).to_radians();
    let (sin, cos) = radians.sin_cos();
    let Some(Native::Canvas { transform, .. }) = payload_mut(vm, args[0]) else {
        return Err(npe(vm));
    };
    let [a, b, c, d, tx, ty] = *transform;
    *transform = [
        a * cos + c * sin,
        b * cos + d * sin,
        c * cos - a * sin,
        d * cos - b * sin,
        tx,
        ty,
    ];
    Ok(JValue::Null)
}

fn paint_mut(vm: &mut Vm, v: JValue) -> Result<&mut Native, NatErr> {
    let JValue::Obj(id) = v else {
        return Err(npe(vm));
    };
    let Some(obj) = vm.arena.get(id) else {
        return Err(npe(vm));
    };
    let class = obj.class;
    let has = matches!(obj.native.as_ref(), Some(Native::Paint { .. }));
    if !has {
        let desc = vm.class_desc_str(class).to_string();
        if desc != "android.graphics.Paint" && desc != "android.text.TextPaint" {
            return Err(npe(vm));
        }
    }
    let obj = vm.arena.get_mut(id).expect("checked above");
    if !has {
        obj.native = Some(Native::Paint {
            color: 0xFF00_0000u32 as i32,
            text_size: 0.0,
            stroke_width: 0.0,
            style: 0,
        });
    }
    match obj.native.as_mut() {
        Some(payload @ Native::Paint { .. }) => Ok(payload),
        _ => Err(nat_fatal(JvmError::Resolution("paint payload missing".into()))),
    }
}

pub(crate) fn paint_init(vm: &mut Vm, args: &[JValue]) -> R {
    let _ = paint_mut(vm, args[0])?;
    Ok(JValue::Null)
}

pub(crate) fn text_paint_init_copy(vm: &mut Vm, args: &[JValue]) -> R {
    let source = payload(vm, args[1]).and_then(|n| match n {
        Native::Paint {
            color,
            text_size,
            stroke_width,
            style,
        } => Some((*color, *text_size, *stroke_width, *style)),
        _ => None,
    });
    let (color, text_size, stroke_width, style) = source.unwrap_or((
        0xFF00_0000u32 as i32,
        0.0,
        0.0,
        0,
    ));
    let Some(JValue::Obj(this)) = args.first().copied() else {
        return Err(npe(vm));
    };
    vm.arena.objects[this as usize].native = Some(Native::Paint {
        color,
        text_size,
        stroke_width,
        style,
    });
    Ok(JValue::Null)
}

pub(crate) fn paint_has_glyph(vm: &mut Vm, args: &[JValue]) -> R {
    let _ = jstr(vm, args[1])?;
    Ok(JValue::Int(1))
}

pub(crate) fn paint_set_color(vm: &mut Vm, args: &[JValue]) -> R {
    let color = int_of(vm, args[1]);
    let Native::Paint {
        color: slot,
        text_size: _,
        stroke_width: _,
        style: _,
    } = paint_mut(vm, args[0])?
    else {
        unreachable!("payload checked")
    };
    *slot = color;
    Ok(JValue::Null)
}

pub(crate) fn paint_set_text_size(vm: &mut Vm, args: &[JValue]) -> R {
    let size = float_of(vm, args[1]);
    let Native::Paint {
        color: _,
        text_size: slot,
        stroke_width: _,
        style: _,
    } = paint_mut(vm, args[0])?
    else {
        unreachable!("payload checked")
    };
    *slot = size;
    Ok(JValue::Null)
}

pub(crate) fn paint_set_stroke_width(vm: &mut Vm, args: &[JValue]) -> R {
    let width = float_of(vm, args[1]);
    let Native::Paint {
        color: _,
        text_size: _,
        stroke_width: slot,
        style: _,
    } = paint_mut(vm, args[0])?
    else {
        unreachable!("payload checked")
    };
    *slot = width;
    Ok(JValue::Null)
}

pub(crate) fn paint_set_style(vm: &mut Vm, args: &[JValue]) -> R {
    let style = int_of(vm, args[1]);
    let Native::Paint {
        color: _,
        text_size: _,
        stroke_width: _,
        style: slot,
    } = paint_mut(vm, args[0])?
    else {
        unreachable!("payload checked")
    };
    *slot = style;
    Ok(JValue::Null)
}

pub(crate) fn paint_set_antialias(_vm: &mut Vm, _args: &[JValue]) -> R {
    Ok(JValue::Null)
}

pub(crate) fn paint_set_typeface(_vm: &mut Vm, args: &[JValue]) -> R {
    Ok(args.get(1).copied().unwrap_or(JValue::Null))
}

pub(crate) fn paint_get_color(vm: &mut Vm, args: &[JValue]) -> R {
    match payload(vm, args[0]) {
        Some(Native::Paint { color, .. }) => Ok(JValue::Int(*color)),
        _ => Err(npe(vm)),
    }
}

pub(crate) fn paint_get_style(_vm: &mut Vm, _args: &[JValue]) -> R {
    Ok(JValue::Int(0))
}

pub(crate) fn paint_get_text_size(vm: &mut Vm, args: &[JValue]) -> R {
    match payload(vm, args[0]) {
        Some(Native::Paint { text_size, .. }) => Ok(JValue::Float(*text_size)),
        _ => Err(npe(vm)),
    }
}

/// The proportions of Roboto, Android's default font.
pub(crate) fn paint_get_font_metrics(vm: &mut Vm, args: &[JValue]) -> R {
    let size = match payload(vm, args[0]) {
        Some(Native::Paint { text_size, .. }) => *text_size,
        _ => 12.0,
    };
    let class = vm
        .ensure_class_by_desc("Landroid/graphics/Paint$FontMetrics;")
        .map_err(nat_fatal)?;
    let metrics = vm.alloc_instance(class).map_err(nat_fatal)?;
    for (name, ratio) in [("top", -1.056), ("ascent", -0.928), ("descent", 0.244), ("bottom", 0.271)] {
        vm.instance_field_set(metrics, name, JValue::Float(ratio * size));
    }
    Ok(JValue::Obj(metrics))
}

fn rect_mut(vm: &mut Vm, v: JValue) -> Result<&mut Native, NatErr> {
    if !matches!(payload(vm, v), Some(Native::Rect { .. })) {
        return Err(npe(vm));
    }
    let err = npe(vm);
    match payload_mut(vm, v) {
        Some(payload) => Ok(payload),
        None => Err(err),
    }
}

// wasm: new-instance Rect starts with native: None; attach Native::Rect on <init>.
pub(crate) fn rect_init(vm: &mut Vm, args: &[JValue]) -> R {
    let JValue::Obj(id) = args[0] else {
        return Err(npe(vm));
    };
    vm.arena.objects[id as usize].native = Some(Native::Rect {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    });
    Ok(JValue::Null)
}

pub(crate) fn rect_init_4(vm: &mut Vm, args: &[JValue]) -> R {
    let (l, t, r, b) = (
        int_of(vm, args[1]),
        int_of(vm, args[2]),
        int_of(vm, args[3]),
        int_of(vm, args[4]),
    );
    let JValue::Obj(id) = args[0] else {
        return Err(npe(vm));
    };
    vm.arena.objects[id as usize].native = Some(Native::Rect {
        left: l,
        top: t,
        right: r,
        bottom: b,
    });
    Ok(JValue::Null)
}

pub(crate) fn rect_set(vm: &mut Vm, args: &[JValue]) -> R {
    rect_init_4(vm, args)
}

pub(crate) fn rect_width(vm: &mut Vm, args: &[JValue]) -> R {
    match payload(vm, args[0]) {
        Some(Native::Rect { left, right, .. }) => Ok(JValue::Int(*right - *left)),
        _ => Err(npe(vm)),
    }
}

pub(crate) fn rect_height(vm: &mut Vm, args: &[JValue]) -> R {
    match payload(vm, args[0]) {
        Some(Native::Rect { top, bottom, .. }) => Ok(JValue::Int(*bottom - *top)),
        _ => Err(npe(vm)),
    }
}

pub(crate) fn static_layout_init(_vm: &mut Vm, _args: &[JValue]) -> R {
    Ok(JValue::Null)
}

/// There are no fonts: whatever else is drawn on the image stays, the text is
/// missing.
fn text_not_drawn(_vm: &mut Vm, _args: &[JValue]) -> R {
    log::warn!("android.graphics: text is not drawn, dexvm has no fonts");
    Ok(JValue::Null)
}

/// `Paint.measureText`: half an em per character, a whole one for wide ones.
fn paint_measure_text(vm: &mut Vm, args: &[JValue]) -> R {
    let text = charseq_of(vm, args[1])?;
    let size = match payload(vm, args[0]) {
        Some(Native::Paint { text_size, .. }) => *text_size,
        _ => 12.0,
    };
    let em = |c: char| if c >= '\u{1100}' { 1.0 } else { 0.5 };
    Ok(JValue::Float(text.chars().map(em).sum::<f32>() * size))
}

fn canvas_draw_round_rect(vm: &mut Vm, args: &[JValue]) -> R {
    canvas_draw_rect_rectf(vm, &[args[0], args[1], args[4]])
}

fn color_rgb(vm: &mut Vm, args: &[JValue]) -> R {
    let [r, g, b] = [0, 1, 2].map(|i| int_of(vm, args[i]) & 0xff);
    Ok(JValue::Int(0xff << 24 | r << 16 | g << 8 | b))
}

fn color_argb(vm: &mut Vm, args: &[JValue]) -> R {
    let [a, r, g, b] = [0, 1, 2, 3].map(|i| int_of(vm, args[i]) & 0xff);
    Ok(JValue::Int(a << 24 | r << 16 | g << 8 | b))
}

/// `Color.parseColor`: `#RRGGBB`, `#AARRGGBB` or a name.
fn color_parse(vm: &mut Vm, args: &[JValue]) -> R {
    let text = jstr(vm, args[0])?;
    let hex = text.strip_prefix('#').filter(|hex| hex.is_ascii());
    let value = match hex.map(|hex| (hex.len(), u32::from_str_radix(hex, 16))) {
        Some((6, Ok(rgb))) => Some(0xff00_0000 | rgb),
        Some((8, Ok(argb))) => Some(argb),
        Some(_) => None,
        None => match text.to_ascii_lowercase().as_str() {
            "black" => Some(0xff00_0000),
            "darkgray" | "darkgrey" => Some(0xff44_4444),
            "gray" | "grey" => Some(0xff88_8888),
            "lightgray" | "lightgrey" => Some(0xffcc_cccc),
            "white" => Some(0xffff_ffff),
            "red" => Some(0xffff_0000),
            "maroon" => Some(0xff80_0000),
            "green" => Some(0xff00_8000),
            "lime" => Some(0xff00_ff00),
            "blue" => Some(0xff00_00ff),
            "navy" => Some(0xff00_0080),
            "yellow" => Some(0xffff_ff00),
            "olive" => Some(0xff80_8000),
            "cyan" | "aqua" => Some(0xff00_ffff),
            "teal" => Some(0xff00_8080),
            "magenta" | "fuchsia" => Some(0xffff_00ff),
            "purple" => Some(0xff80_0080),
            "silver" => Some(0xffc0_c0c0),
            _ => None,
        },
    };
    match value {
        Some(value) => Ok(JValue::Int(value as i32)),
        None => Err(iae(vm, "Unknown color")),
    }
}

pub(crate) fn static_layout_builder_obtain(vm: &mut Vm, _args: &[JValue]) -> R {
    alloc(vm, "Landroid/text/StaticLayout$Builder;", Native::Opaque)
}

pub(crate) fn static_layout_builder_build(vm: &mut Vm, _args: &[JValue]) -> R {
    alloc(vm, "Landroid/text/StaticLayout;", Native::Opaque)
}

pub(crate) fn pdf_page_render(_vm: &mut Vm, _args: &[JValue]) -> R {
    Ok(JValue::Null)
}

/// `ImageDecoder.newInstance(stream, cropBorders, displayProfile)` of
/// tachiyomi.decoder; null when the format is not supported.
fn tachi_decoder_new(vm: &mut Vm, args: &[JValue]) -> R {
    let bytes = match payload(vm, args[1]) {
        Some(Native::ByteArrayInputStream { bytes, pos }) => bytes[(*pos).min(bytes.len())..].to_vec(),
        _ => return Err(npe(vm)),
    };
    match decode_image_rgba(&bytes) {
        Ok((width, height, rgba)) => alloc(
            vm,
            "Ltachiyomi/decoder/ImageDecoder;",
            Native::Bitmap {
                width: width as i32,
                height: height as i32,
                pixels: rgb_to_argb_words(&rgba),
            },
        ),
        Err(e) => {
            log::warn!("tachiyomi.decoder.ImageDecoder: {e}");
            Ok(JValue::Null)
        }
    }
}

/// `decode(region = whole image, sampleSize = 1)`.
fn tachi_decoder_decode(vm: &mut Vm, args: &[JValue]) -> R {
    let (width, height, pixels) = bitmap_parts(vm, args[0])?;
    let mask = int_of(vm, args[3]);
    let region = match payload(vm, args[1]) {
        Some(Native::Rect {
            left,
            top,
            right,
            bottom,
        }) if mask & 1 == 0 => (*left, *top, *right, *bottom),
        _ => (0, 0, width, height),
    };
    let (left, top) = (region.0.clamp(0, width), region.1.clamp(0, height));
    let (right, bottom) = (region.2.clamp(left, width), region.3.clamp(top, height));
    let step = if mask & 2 != 0 { 1 } else { int_of(vm, args[2]).max(1) };
    let (out_w, out_h) = ((right - left) / step, (bottom - top) / step);
    if out_w <= 0 || out_h <= 0 {
        return Ok(JValue::Null);
    }
    let mut out = Vec::with_capacity((out_w * out_h) as usize);
    for y in 0..out_h {
        for x in 0..out_w {
            out.push(pixels[((top + y * step) * width + left + x * step) as usize]);
        }
    }
    bitmap_alloc(vm, out_w, out_h, out)
}

fn rect_f_init(vm: &mut Vm, args: &[JValue]) -> R {
    let edge = |vm: &Vm, index: usize| args.get(index).map_or(0.0, |v| float_of(vm, *v));
    let rect = Native::RectF {
        left: edge(vm, 1),
        top: edge(vm, 2),
        right: edge(vm, 3),
        bottom: edge(vm, 4),
    };
    vm.arena.objects[args[0].as_obj() as usize].native = Some(rect);
    Ok(JValue::Null)
}

fn canvas_scale(vm: &mut Vm, args: &[JValue]) -> R {
    let (sx, sy) = (float_of(vm, args[1]), float_of(vm, args[2]));
    let Some(Native::Canvas { transform, .. }) = payload_mut(vm, args[0]) else {
        return Err(npe(vm));
    };
    for (index, scale) in [sx, sx, sy, sy].into_iter().enumerate() {
        transform[index] *= scale;
    }
    Ok(JValue::Null)
}

pub(crate) fn image_decoder_decode(vm: &mut Vm, _args: &[JValue]) -> R {
    bitmap_alloc(vm, 0, 0, Vec::new())
}

/// `Point(x, y)`.
fn point_init(vm: &mut Vm, args: &[JValue]) -> R {
    let JValue::Obj(id) = args[0] else {
        return Err(npe(vm));
    };
    vm.instance_field_set(id, "x", args[1]);
    vm.instance_field_set(id, "y", args[2]);
    Ok(JValue::Null)
}

pub(crate) const GRAPHICS_TABLE: &[NativeEntry] = &[
    ne!("Landroid/graphics/Canvas;", "drawText", "(Ljava/lang/String;FFLandroid/graphics/Paint;)V", true, text_not_drawn),
    ne!("Landroid/graphics/Canvas;", "drawRoundRect", "(Landroid/graphics/RectF;FFLandroid/graphics/Paint;)V", true, canvas_draw_round_rect),
    ne!("Landroid/graphics/Paint;", "measureText", "(Ljava/lang/String;)F", true, paint_measure_text),
    ne!("Landroid/graphics/Paint;", "setTextScaleX", "(F)V", true, paint_set_antialias),
    ne!("Landroid/graphics/Paint;", "setStrokeJoin", "(Landroid/graphics/Paint$Join;)V", true, paint_set_antialias),
    ne!("Landroid/graphics/Color;", "rgb", "(III)I", false, color_rgb),
    ne!("Landroid/graphics/Color;", "argb", "(IIII)I", false, color_argb),
    ne!("Landroid/graphics/Color;", "parseColor", "(Ljava/lang/String;)I", false, color_parse),
    ne!("Ltachiyomi/decoder/ImageDecoder$Companion;", "newInstance$default", "(Ltachiyomi/decoder/ImageDecoder$Companion;Ljava/io/InputStream;Z[BILjava/lang/Object;)Ltachiyomi/decoder/ImageDecoder;", false, tachi_decoder_new),
    ne!("Ltachiyomi/decoder/ImageDecoder;", "decode$default", "(Ltachiyomi/decoder/ImageDecoder;Landroid/graphics/Rect;IILjava/lang/Object;)Landroid/graphics/Bitmap;", false, tachi_decoder_decode),
    ne!("Ltachiyomi/decoder/ImageDecoder;", "getWidth", "()I", true, bitmap_get_width),
    ne!("Ltachiyomi/decoder/ImageDecoder;", "getHeight", "()I", true, bitmap_get_height),
    ne!("Landroid/graphics/Paint;", "<init>", "(I)V", true, paint_init),
    ne!("Landroid/graphics/Paint;", "<init>", "(Landroid/graphics/Paint;)V", true, text_paint_init_copy),
    ne!("Landroid/text/TextPaint;", "<init>", "(I)V", true, paint_init),
    ne!("Landroid/graphics/RectF;", "<init>", "()V", true, rect_f_init),
    ne!("Landroid/graphics/RectF;", "<init>", "(FFFF)V", true, rect_f_init),
    ne!("Landroid/graphics/Canvas;", "scale", "(FF)V", true, canvas_scale),
    ne!("Landroid/graphics/Point;", "<init>", "(II)V", true, point_init),
    ne!(
        "Landroid/graphics/Bitmap;",
        "getWidth",
        "()I",
        true,
        bitmap_get_width
    ),
    ne!(
        "Landroid/graphics/Bitmap;",
        "getHeight",
        "()I",
        true,
        bitmap_get_height
    ),
    ne!(
        "Landroid/graphics/Bitmap;",
        "getPixel",
        "(II)I",
        true,
        bitmap_get_pixel
    ),
    ne!(
        "Landroid/graphics/Bitmap;",
        "getPixels",
        "([IIIIIII)V",
        true,
        bitmap_get_pixels
    ),
    ne!(
        "Landroid/graphics/Bitmap;",
        "setPixels",
        "([IIIIIII)V",
        true,
        bitmap_set_pixels
    ),
    ne!(
        "Landroid/graphics/Bitmap;",
        "recycle",
        "()V",
        true,
        bitmap_recycle
    ),
    ne!(
        "Landroid/graphics/Bitmap;",
        "eraseColor",
        "(I)V",
        true,
        bitmap_erase_color
    ),
    ne!(
        "Landroid/graphics/Bitmap;",
        "copy",
        "(Landroid/graphics/Bitmap$Config;Z)Landroid/graphics/Bitmap;",
        true,
        bitmap_copy
    ),
    ne!(
        "Landroid/graphics/Bitmap;",
        "createBitmap",
        "(IILandroid/graphics/Bitmap$Config;)Landroid/graphics/Bitmap;",
        false,
        bitmap_create_empty
    ),
    ne!(
        "Landroid/graphics/Bitmap;",
        "createBitmap",
        "(Landroid/graphics/Bitmap;IIII)Landroid/graphics/Bitmap;",
        false,
        bitmap_crop
    ),
    ne!(
        "Landroid/graphics/Bitmap;",
        "compress",
        "(Landroid/graphics/Bitmap$CompressFormat;ILjava/io/OutputStream;)Z",
        true,
        bitmap_compress
    ),
    ne!(
        "Landroid/graphics/BitmapFactory;",
        "decodeStream",
        "(Ljava/io/InputStream;)Landroid/graphics/Bitmap;",
        false,
        bitmap_factory_decode_stream
    ),
    ne!(
        "Landroid/graphics/BitmapFactory;",
        "decodeStream",
        "(Ljava/io/InputStream;Landroid/graphics/Rect;Landroid/graphics/BitmapFactory$Options;)Landroid/graphics/Bitmap;",
        false,
        bitmap_factory_decode_stream
    ),
    ne!(
        "Landroid/graphics/BitmapFactory;",
        "decodeByteArray",
        "([BII)Landroid/graphics/Bitmap;",
        false,
        bitmap_factory_decode_array
    ),
    ne!(
        "Landroid/graphics/BitmapFactory;",
        "decodeByteArray",
        "([BIILandroid/graphics/BitmapFactory$Options;)Landroid/graphics/Bitmap;",
        false,
        bitmap_factory_decode_array_opts
    ),
    ne!(
        "Landroid/graphics/BitmapFactory$Options;",
        "<init>",
        "()V",
        true,
        canvas_noop
    ),
    ne!(
        "Landroid/graphics/Canvas;",
        "<init>",
        "(Landroid/graphics/Bitmap;)V",
        true,
        canvas_init
    ),
    ne!(
        "Landroid/graphics/Canvas;",
        "drawBitmap",
        "(Landroid/graphics/Bitmap;Landroid/graphics/Rect;Landroid/graphics/Rect;Landroid/graphics/Paint;)V",
        true,
        canvas_draw_bitmap_rect
    ),
    ne!(
        "Landroid/graphics/Canvas;",
        "drawBitmap",
        "(Landroid/graphics/Bitmap;FFLandroid/graphics/Paint;)V",
        true,
        canvas_draw_bitmap_xy
    ),
    ne!(
        "Landroid/graphics/Canvas;",
        "drawRect",
        "(FFFFLandroid/graphics/Paint;)V",
        true,
        canvas_draw_rect_floats
    ),
    ne!(
        "Landroid/graphics/Canvas;",
        "drawRect",
        "(IIIILandroid/graphics/Paint;)V",
        true,
        canvas_draw_rect_ints
    ),
    ne!(
        "Landroid/graphics/Canvas;",
        "drawRect",
        "(Landroid/graphics/Rect;Landroid/graphics/Paint;)V",
        true,
        canvas_draw_rect_rect
    ),
    ne!(
        "Landroid/graphics/Canvas;",
        "drawRect",
        "(Landroid/graphics/RectF;Landroid/graphics/Paint;)V",
        true,
        canvas_draw_rect_rectf
    ),
    ne!(
        "Landroid/graphics/Canvas;",
        "drawColor",
        "(I)V",
        true,
        canvas_draw_color
    ),
    ne!(
        "Landroid/graphics/Canvas;",
        "save",
        "()I",
        true,
        canvas_save
    ),
    ne!("Landroid/graphics/Canvas;", "restore", "()V", true, canvas_restore),
    ne!(
        "Landroid/graphics/Canvas;",
        "translate",
        "(FF)V",
        true,
        canvas_translate
    ),
    ne!("Landroid/graphics/Canvas;", "rotate", "(F)V", true, canvas_rotate),
    ne!("Landroid/graphics/Paint;", "<init>", "()V", true, paint_init),
    ne!(
        "Landroid/graphics/Paint;",
        "setColor",
        "(I)V",
        true,
        paint_set_color
    ),
    ne!(
        "Landroid/graphics/Paint;",
        "setTextSize",
        "(F)V",
        true,
        paint_set_text_size
    ),
    ne!(
        "Landroid/graphics/Paint;",
        "setStrokeWidth",
        "(F)V",
        true,
        paint_set_stroke_width
    ),
    ne!(
        "Landroid/graphics/Paint;",
        "setStyle",
        "(Landroid/graphics/Paint$Style;)V",
        true,
        paint_set_style
    ),
    ne!(
        "Landroid/graphics/Paint;",
        "setAntiAlias",
        "(Z)V",
        true,
        paint_set_antialias
    ),
    ne!(
        "Landroid/graphics/Paint;",
        "setTypeface",
        "(Landroid/graphics/Typeface;)Landroid/graphics/Typeface;",
        true,
        paint_set_typeface
    ),
    ne!(
        "Landroid/graphics/Paint;",
        "getColor",
        "()I",
        true,
        paint_get_color
    ),
    ne!(
        "Landroid/graphics/Paint;",
        "getStyle",
        "()Landroid/graphics/Paint$Style;",
        true,
        paint_get_style
    ),
    ne!(
        "Landroid/graphics/Paint;",
        "getTextSize",
        "()F",
        true,
        paint_get_text_size
    ),
    ne!(
        "Landroid/graphics/Paint;",
        "getFontMetrics",
        "()Landroid/graphics/Paint$FontMetrics;",
        true,
        paint_get_font_metrics
    ),
    ne!(
        "Landroid/graphics/Paint;",
        "hasGlyph",
        "(Ljava/lang/String;)Z",
        true,
        paint_has_glyph
    ),
    ne!("Landroid/graphics/Rect;", "<init>", "()V", true, rect_init),
    ne!(
        "Landroid/graphics/Rect;",
        "<init>",
        "(IIII)V",
        true,
        rect_init_4
    ),
    ne!(
        "Landroid/graphics/Rect;",
        "set",
        "(IIII)V",
        true,
        rect_set
    ),
    ne!("Landroid/graphics/Rect;", "width", "()I", true, rect_width),
    ne!("Landroid/graphics/Rect;", "height", "()I", true, rect_height),
    ne!(
        "Landroid/graphics/ImageDecoder;",
        "decodeBitmap",
        "(Landroid/graphics/ImageDecoder$Source;Landroid/graphics/ImageDecoder$OnHeaderDecodedListener;)Landroid/graphics/Bitmap;",
        false,
        image_decoder_decode
    ),
    ne!(
        "Landroid/graphics/pdf/PdfRenderer$Page;",
        "<init>",
        "()V",
        true,
        canvas_noop
    ),
    ne!(
        "Landroid/graphics/pdf/PdfRenderer$Page;",
        "render",
        "(Landroid/graphics/Bitmap;Landroid/graphics/Rect;Landroid/graphics/Matrix;I)V",
        true,
        pdf_page_render
    ),
    ne!(
        "Landroid/text/TextPaint;",
        "<init>",
        "()V",
        true,
        paint_init
    ),
    ne!(
        "Landroid/text/TextPaint;",
        "<init>",
        "(Landroid/graphics/Paint;)V",
        true,
        text_paint_init_copy
    ),
    ne!(
        "Landroid/text/StaticLayout;",
        "<init>",
        "(Landroid/text/CharSequence;Landroid/text/TextPaint;ILandroid/text/Layout$Alignment;FFZ)V",
        true,
        static_layout_init
    ),
    ne!(
        "Landroid/text/StaticLayout$Builder;",
        "obtain",
        "(Landroid/text/CharSequence;IILandroid/text/TextPaint;I)Landroid/text/StaticLayout$Builder;",
        false,
        static_layout_builder_obtain
    ),
    ne!(
        "Landroid/text/StaticLayout$Builder;",
        "build",
        "()Landroid/text/StaticLayout;",
        true,
        static_layout_builder_build
    ),
    ne!(
        "Landroid/text/Layout;",
        "draw",
        "(Landroid/graphics/Canvas;)V",
        true,
        text_not_drawn
    ),
];

#[cfg(test)]
mod webp_tests {
    use super::*;

    #[test]
    fn decodes_webp_pixels() {
        for (color, pixel) in [
            (image_webp::ColorType::Rgb8, &[10u8, 20, 30][..]),
            (image_webp::ColorType::Rgba8, &[10, 20, 30, 128][..]),
        ] {
            let mut webp = Vec::new();
            image_webp::WebPEncoder::new(&mut webp)
                .encode(&pixel.repeat(6), 3, 2, color)
                .unwrap();
            let (width, height, rgba) = decode_image_rgba(&webp).unwrap();
            let alpha = pixel.get(3).copied().unwrap_or(255);
            assert_eq!((width, height), (3, 2));
            assert_eq!(rgba, [10, 20, 30, alpha].repeat(6));
        }
        assert!(decode_image_rgba(b"RIFF\0\0\0\0WEBPjunk").is_err());
    }
}
