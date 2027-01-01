//! Âm báo ngắn khi đổi trạng thái bằng phím tắt hoặc tray. Phát ra loa mặc định, không qua đường mic.

use std::f32::consts::TAU;
use std::sync::OnceLock;

use windows::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_MEMORY, SND_NODEFAULT};
use windows::core::PCWSTR;

const RATE: u32 = 48_000;

/// WAV mono 16-bit: hai nốt ngắn, nhỏ (đỉnh khoảng -20 dBFS), có vuốt đầu cuối.
fn wav(notes: [f32; 2]) -> Vec<u8> {
    let note = RATE as usize * 55 / 1000;
    let samples = notes.iter().flat_map(|freq| {
        (0..note).map(move |i| {
            let t = i as f32 / RATE as f32;
            let fade = (std::f32::consts::PI * i as f32 / note as f32).sin();
            ((TAU * freq * t).sin() * fade * 0.1 * f32::from(i16::MAX)) as i16
        })
    });
    let data: Vec<u8> = samples.flat_map(i16::to_le_bytes).collect();
    let mut out = Vec::with_capacity(44 + data.len());
    let size = data.len() as u32;
    out.extend(b"RIFF");
    out.extend((36 + size).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16u32.to_le_bytes());
    out.extend([1u16, 1].map(u16::to_le_bytes).concat());
    out.extend([RATE, RATE * 2].map(u32::to_le_bytes).concat());
    out.extend([2u16, 16].map(u16::to_le_bytes).concat());
    out.extend(b"data");
    out.extend(size.to_le_bytes());
    out.extend(data);
    out
}

/// Đi lên khi tiếng được bật lại, đi xuống khi tắt.
pub fn play(rising: bool) {
    static SOUNDS: OnceLock<[Vec<u8>; 2]> = OnceLock::new();
    let sounds = SOUNDS.get_or_init(|| [wav([660.0, 440.0]), wav([440.0, 660.0])]);
    let sound = &sounds[usize::from(rising)];
    // SAFETY: dữ liệu nằm trong biến tĩnh nên sống lâu hơn việc phát không đồng bộ.
    let _ = unsafe {
        PlaySoundW(
            PCWSTR(sound.as_ptr().cast()),
            None,
            SND_MEMORY | SND_ASYNC | SND_NODEFAULT,
        )
    };
}

#[cfg(test)]
mod tests {
    #[test]
    fn sound_is_a_quiet_valid_wav() {
        let bytes = super::wav([440.0, 660.0]);
        let mut reader = hound::WavReader::new(bytes.as_slice()).unwrap();
        assert_eq!(reader.spec().sample_rate, super::RATE);
        let samples: Vec<i16> = reader.samples().map(Result::unwrap).collect();
        let peak = samples.iter().map(|s| s.unsigned_abs()).max().unwrap();
        assert!((2000..=3300).contains(&peak), "{peak}");
        assert!(samples.len() < super::RATE as usize / 5);
    }
}
