use std::fs::File;
use std::io::{Read, Write};

pub struct Wav {
    pub channels: usize,
    pub sample_rate: u32,
    pub samples: Vec<f32>,
}

pub fn read_wav(path: &str) -> Result<Wav, String> {
    let mut f = File::open(path).map_err(|e| e.to_string())?;
    let mut b = Vec::new();
    f.read_to_end(&mut b).map_err(|e| e.to_string())?;
    if b.len() < 12 || &b[0..4] != b"RIFF" || &b[8..12] != b"WAVE" {
        return Err("pas un WAV".into());
    }
    let mut i = 12;
    let mut ch = 0usize;
    let mut rate = 0u32;
    let mut bits = 0u16;
    let mut float = false;
    let mut data: Option<&[u8]> = None;
    while i + 8 <= b.len() {
        let id = &b[i..i + 4];
        let size = u32::from_le_bytes(b[i + 4..i + 8].try_into().unwrap()) as usize;
        i += 8;
        if i + size > b.len() {
            break;
        }
        if id == b"fmt " && size >= 16 {
            let mut tag = u16::from_le_bytes(b[i..i + 2].try_into().unwrap());
            ch = u16::from_le_bytes(b[i + 2..i + 4].try_into().unwrap()) as usize;
            rate = u32::from_le_bytes(b[i + 4..i + 8].try_into().unwrap());
            bits = u16::from_le_bytes(b[i + 14..i + 16].try_into().unwrap());
            if tag == 0xFFFE && size >= 40 {
                tag = u16::from_le_bytes(b[i + 24..i + 26].try_into().unwrap());
            }
            float = tag == 3;
        } else if id == b"data" {
            data = Some(&b[i..i + size]);
            break;
        }
        i += size + (size & 1);
    }
    let data = data.ok_or("chunk data absent")?;
    if ch == 0 || rate == 0 {
        return Err("en-tête WAV invalide".into());
    }
    let bytes = (bits / 8) as usize;
    if bytes == 0 {
        return Err("bits invalides".into());
    }
    let n = data.len() / bytes;
    let mut samples = Vec::with_capacity(n);
    for k in 0..n {
        let p = &data[k * bytes..];
        let v = if float && bytes == 4 {
            f32::from_le_bytes(p[..4].try_into().unwrap())
        } else if bytes == 2 {
            i16::from_le_bytes(p[..2].try_into().unwrap()) as f32 / 32768.0
        } else if bytes == 3 {
            let x = i32::from_le_bytes([0, p[0], p[1], p[2]]) >> 8;
            x as f32 / 8_388_608.0
        } else if bytes == 4 && !float {
            i32::from_le_bytes(p[..4].try_into().unwrap()) as f32 / 2_147_483_648.0
        } else {
            return Err("format WAV non géré".into());
        };
        samples.push(v);
    }
    Ok(Wav {
        channels: ch,
        sample_rate: rate,
        samples,
    })
}

pub fn write_wav_f32(path: &str, channels: u16, rate: u32, samples: &[f32]) -> Result<(), String> {
    let mut f = File::create(path).map_err(|e| e.to_string())?;
    let data_bytes = (samples.len() * 4) as u32;
    let mut hdr = Vec::new();
    hdr.extend_from_slice(b"RIFF");
    hdr.extend_from_slice(&(36 + data_bytes).to_le_bytes());
    hdr.extend_from_slice(b"WAVE");
    hdr.extend_from_slice(b"fmt ");
    hdr.extend_from_slice(&16u32.to_le_bytes());
    hdr.extend_from_slice(&3u16.to_le_bytes());
    hdr.extend_from_slice(&channels.to_le_bytes());
    hdr.extend_from_slice(&rate.to_le_bytes());
    hdr.extend_from_slice(&(rate * channels as u32 * 4).to_le_bytes());
    hdr.extend_from_slice(&(channels * 4).to_le_bytes());
    hdr.extend_from_slice(&32u16.to_le_bytes());
    hdr.extend_from_slice(b"data");
    hdr.extend_from_slice(&data_bytes.to_le_bytes());
    f.write_all(&hdr).map_err(|e| e.to_string())?;
    for s in samples {
        f.write_all(&s.to_le_bytes()).map_err(|e| e.to_string())?;
    }
    Ok(())
}
