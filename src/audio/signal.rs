//! Chuyển định dạng mẫu: downmix/upmix giữa byte của WASAPI và mono float32.
//! Mọi hàm ở đây chạy được trong audio thread: không cấp phát, không khóa, không I/O.

/// Byte little-endian float32 (đan xen kênh) -> mono. Trả về số frame đã ghi vào `mono`.
///
/// Downmix lấy trung bình các kênh, nên không bao giờ vượt mức của kênh lớn nhất.
/// Mẫu không hữu hạn (NaN/Inf do driver lỗi) được thay bằng 0.
pub fn downmix_f32le(bytes: &[u8], channels: usize, mono: &mut [f32]) -> usize {
    let scale = 1.0 / channels as f32;
    let mut frames = 0;
    for (frame, out) in bytes.chunks_exact(channels * 4).zip(mono.iter_mut()) {
        let mut sum = 0.0;
        for s in frame.as_chunks::<4>().0 {
            let v = f32::from_le_bytes([s[0], s[1], s[2], s[3]]);
            if v.is_finite() {
                sum += v;
            }
        }
        *out = sum * scale;
        frames += 1;
    }
    frames
}

/// Byte little-endian float32 -> f32, giữ nguyên thứ tự kênh. Trả về số mẫu đã ghi. Mẫu không hữu hạn thành 0.
pub fn decode_f32le(bytes: &[u8], out: &mut [f32]) -> usize {
    let samples = bytes.as_chunks::<4>().0;
    for (bytes, out) in samples.iter().zip(out.iter_mut()) {
        let v = f32::from_le_bytes(*bytes);
        *out = if v.is_finite() { v } else { 0.0 };
    }
    samples.len().min(out.len())
}

/// Mono -> byte little-endian float32 đan xen kênh.
///
/// 1 kênh: giữ nguyên. Từ 2 kênh: chép y hệt vào trái và phải, các kênh còn lại im lặng.
pub fn upmix_f32le(mono: &[f32], channels: usize, bytes: &mut [u8]) {
    for (sample, frame) in mono.iter().zip(bytes.chunks_exact_mut(channels * 4)) {
        for (ch, out) in frame.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let v = if ch < 2 { *sample } else { 0.0 };
            out.copy_from_slice(&v.to_le_bytes());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn to_bytes(samples: &[f32]) -> Vec<u8> {
        samples.iter().flat_map(|s| s.to_le_bytes()).collect()
    }
    fn from_bytes(bytes: &[u8]) -> Vec<f32> {
        bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| f32::from_le_bytes(*b))
            .collect()
    }

    #[test]
    fn downmix_mono_is_identity() {
        let mut mono = [0.0; 3];
        assert_eq!(downmix_f32le(&to_bytes(&[0.1, -0.2, 0.3]), 1, &mut mono), 3);
        assert_eq!(mono, [0.1, -0.2, 0.3]);
    }

    #[test]
    fn downmix_stereo_averages_and_halves_frame_count() {
        let mut mono = [9.0; 4];
        let n = downmix_f32le(&to_bytes(&[1.0, 0.0, 0.5, 0.5]), 2, &mut mono);
        assert_eq!(n, 2);
        assert_eq!(mono, [0.5, 0.5, 9.0, 9.0]);
    }

    #[test]
    fn downmix_replaces_non_finite_samples() {
        let mut mono = [9.0; 2];
        downmix_f32le(&to_bytes(&[f32::NAN, f32::INFINITY]), 1, &mut mono);
        assert_eq!(mono, [0.0, 0.0]);
    }

    #[test]
    fn decode_keeps_every_channel_and_drops_non_finite_samples() {
        let mut out = [9.0; 5];
        let bytes = to_bytes(&[0.1, -0.2, f32::NAN, 0.4]);
        assert_eq!(decode_f32le(&bytes, &mut out), 4);
        assert_eq!(out, [0.1, -0.2, 0.0, 0.4, 9.0]);
    }

    #[test]
    fn upmix_layouts() {
        let mut one = [0u8; 8];
        upmix_f32le(&[0.25, -0.5], 1, &mut one);
        assert_eq!(from_bytes(&one), [0.25, -0.5]);

        let mut two = [0u8; 16];
        upmix_f32le(&[0.25, -0.5], 2, &mut two);
        assert_eq!(from_bytes(&two), [0.25, 0.25, -0.5, -0.5]);

        let mut four = [0xffu8; 16];
        upmix_f32le(&[0.25], 4, &mut four);
        assert_eq!(from_bytes(&four), [0.25, 0.25, 0.0, 0.0]);
    }
}
