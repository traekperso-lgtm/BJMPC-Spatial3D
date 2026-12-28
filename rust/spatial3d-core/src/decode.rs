//! Interpréteur du son binaire : lecture WAV sans conversion intermédiaire lossy.
//!
//! Formats réellement gérés (RIFF WAVE, y compris WAVE_FORMAT_EXTENSIBLE) :
//! - PCM entier 8 bits non signé, 16, 24 et 32 bits signés, little-endian
//! - IEEE float 32 bits (échantillons conservés bit à bit)
//! - IEEE float 64 bits (conservé en f64 ; le moteur DSP reçoit un f32)
//!
//! Non gérés : ADPCM, A-law, µ-law, MP3 dans un conteneur WAV, RF64, AIFF, FLAC, et tout
//! codec compressé. Ces fichiers sont refusés, pas transcodés.
//!
//! La fréquence et le nombre de canaux restent ceux du fichier. Aucun rééchantillonnage
//! n’est appliqué aux échantillons. La conversion vers f32, quand le moteur en a besoin,
//! est une seule passe linéaire (entier / 2^(bits-1), ou bits IEEE).

use std::fs::File;
use std::io::Read;

/// Format d’échantillon tel qu’il est stocké dans le fichier.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SampleFormat {
    U8,
    I16,
    I24,
    I32,
    F32,
    F64,
}

impl SampleFormat {
    pub fn bytes(self) -> usize {
        match self {
            Self::U8 => 1,
            Self::I16 => 2,
            Self::I24 => 3,
            Self::I32 | Self::F32 => 4,
            Self::F64 => 8,
        }
    }

    pub fn bits(self) -> u16 {
        (self.bytes() * 8) as u16
    }

    pub fn is_float(self) -> bool {
        matches!(self, Self::F32 | Self::F64)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::U8 => "PCM 8 bits",
            Self::I16 => "PCM 16 bits",
            Self::I24 => "PCM 24 bits",
            Self::I32 => "PCM 32 bits",
            Self::F32 => "flottant 32 bits",
            Self::F64 => "flottant 64 bits",
        }
    }
}

/// Source restaurée : métadonnées natives + octets du chunk `data`, sans autre copie des échantillons.
#[derive(Clone, Debug)]
pub struct NativeAudio {
    pub channels: usize,
    pub sample_rate: u32,
    pub format: SampleFormat,
    /// Masque SPEAKER_* si WAVE_FORMAT_EXTENSIBLE le fournit, sinon 0.
    pub channel_mask: u32,
    pub frames: usize,
    /// Entrelacé, little-endian, largeur native. Une seule copie depuis le fichier.
    pub data: Vec<u8>,
}

impl NativeAudio {
    pub fn sample_count(&self) -> usize {
        self.frames * self.channels
    }

    pub fn describe(&self) -> String {
        let mask = if self.channel_mask != 0 {
            format!(", masque 0x{:X}", self.channel_mask)
        } else {
            String::new()
        };
        let canaux = if self.channels == 1 { "canal" } else { "canaux" };
        format!(
            "WAV {}, {} {canaux}{}, {} Hz, {} trames",
            self.format.name(),
            self.channels,
            mask,
            self.sample_rate,
            self.frames
        )
    }

    /// Code entier restauré (PCM) ou bits IEEE f32. Pour f64, tronque vers les 32 bits hauts IEEE — utiliser `f64_bits`.
    pub fn sample_i32(&self, index: usize) -> Result<i32, String> {
        let p = self.sample_bytes(index)?;
        Ok(match self.format {
            SampleFormat::U8 => p[0] as i32,
            SampleFormat::I16 => i16::from_le_bytes(p[..2].try_into().unwrap()) as i32,
            SampleFormat::I24 => {
                let x = i32::from_le_bytes([0, p[0], p[1], p[2]]) >> 8;
                x
            }
            SampleFormat::I32 => i32::from_le_bytes(p[..4].try_into().unwrap()),
            SampleFormat::F32 => i32::from_le_bytes(p[..4].try_into().unwrap()),
            SampleFormat::F64 => {
                return Err("f64 : utiliser f64_at / f64_bits".into());
            }
        })
    }

    pub fn f64_at(&self, index: usize) -> Result<f64, String> {
        if self.format != SampleFormat::F64 {
            return Err("pas un WAV f64".into());
        }
        let p = self.sample_bytes(index)?;
        Ok(f64::from_le_bytes(p[..8].try_into().unwrap()))
    }

    /// Un échantillon vers f32, conversion unique, sans rééchantillonnage.
    pub fn sample_f32(&self, index: usize) -> Result<f32, String> {
        let p = self.sample_bytes(index)?;
        Ok(decode_one(self.format, p))
    }

    /// Décode `frames` trames à partir de `start` dans `dst` (entrelacé f32). Pas d’autre tampon source.
    pub fn decode_frames_f32(&self, start: usize, frames: usize, dst: &mut [f32]) -> Result<(), String> {
        if start + frames > self.frames {
            return Err("trames hors fichier".into());
        }
        let n = frames * self.channels;
        if dst.len() < n {
            return Err("tampon de décodage trop court".into());
        }
        let bps = self.format.bytes();
        let base = start * self.channels * bps;
        for i in 0..n {
            let o = base + i * bps;
            dst[i] = decode_one(self.format, &self.data[o..o + bps]);
        }
        Ok(())
    }

    fn sample_bytes(&self, index: usize) -> Result<&[u8], String> {
        if index >= self.sample_count() {
            return Err("échantillon hors fichier".into());
        }
        let bps = self.format.bytes();
        let o = index * bps;
        Ok(&self.data[o..o + bps])
    }
}

fn decode_one(fmt: SampleFormat, p: &[u8]) -> f32 {
    match fmt {
        SampleFormat::U8 => (p[0] as i16 - 128) as f32 / 128.0,
        SampleFormat::I16 => i16::from_le_bytes(p[..2].try_into().unwrap()) as f32 / 32768.0,
        SampleFormat::I24 => {
            let x = i32::from_le_bytes([0, p[0], p[1], p[2]]) >> 8;
            x as f32 / 8_388_608.0
        }
        SampleFormat::I32 => i32::from_le_bytes(p[..4].try_into().unwrap()) as f32 / 2_147_483_648.0,
        SampleFormat::F32 => f32::from_le_bytes(p[..4].try_into().unwrap()),
        SampleFormat::F64 => f64::from_le_bytes(p[..8].try_into().unwrap()) as f32,
    }
}

fn rd16(b: &[u8], i: usize) -> u16 {
    u16::from_le_bytes(b[i..i + 2].try_into().unwrap())
}
fn rd32(b: &[u8], i: usize) -> u32 {
    u32::from_le_bytes(b[i..i + 4].try_into().unwrap())
}

fn format_from_tag(tag: u16, bits: u16) -> Result<SampleFormat, String> {
    match (tag, bits) {
        (1, 8) => Ok(SampleFormat::U8),
        (1, 16) => Ok(SampleFormat::I16),
        (1, 24) => Ok(SampleFormat::I24),
        (1, 32) => Ok(SampleFormat::I32),
        (3, 32) => Ok(SampleFormat::F32),
        (3, 64) => Ok(SampleFormat::F64),
        (1, _) => Err(format!("PCM {bits} bits non géré")),
        (3, _) => Err(format!("flottant {bits} bits non géré")),
        (6, _) => Err("A-law non géré".into()),
        (7, _) => Err("µ-law non géré".into()),
        (t, _) => Err(format!("format WAV {t} non géré (PCM et IEEE float seulement)")),
    }
}

/// Lit un WAV depuis un tampon déjà chargé. Le chunk `data` est copié une fois.
pub fn decode_wav(bytes: &[u8]) -> Result<NativeAudio, String> {
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err("pas un WAV RIFF/WAVE".into());
    }
    let mut i = 12usize;
    let mut channels = 0usize;
    let mut rate = 0u32;
    let mut bits = 0u16;
    let mut tag = 0u16;
    let mut mask = 0u32;
    let mut block_align = 0u16;
    let mut data: Option<&[u8]> = None;
    let mut have_fmt = false;
    while i + 8 <= bytes.len() {
        let id = &bytes[i..i + 4];
        let size = rd32(bytes, i + 4) as usize;
        i += 8;
        if i + size > bytes.len() {
            return Err("chunk WAV tronqué".into());
        }
        if id == b"fmt " {
            if size < 16 {
                return Err("en-tête WAV invalide".into());
            }
            tag = rd16(bytes, i);
            channels = rd16(bytes, i + 2) as usize;
            rate = rd32(bytes, i + 4);
            block_align = rd16(bytes, i + 12);
            bits = rd16(bytes, i + 14);
            if tag == 0xFFFE {
                if size < 40 {
                    return Err("WAVE_FORMAT_EXTENSIBLE incomplet".into());
                }
                mask = rd32(bytes, i + 20);
                tag = rd16(bytes, i + 24);
            }
            have_fmt = true;
        } else if id == b"data" {
            data = Some(&bytes[i..i + size]);
            break;
        }
        i += size + (size & 1);
    }
    if !have_fmt {
        return Err("chunk fmt absent".into());
    }
    let data = data.ok_or("chunk data absent")?;
    if channels == 0 || channels > 32 {
        return Err("nombre de canaux hors limites".into());
    }
    if rate < 8000 || rate > 192_000 {
        return Err(format!("fréquence {rate} Hz hors limites (8000–192000)"));
    }
    let format = format_from_tag(tag, bits)?;
    let bps = format.bytes();
    let frame_bytes = if block_align as usize >= channels * bps {
        block_align as usize
    } else {
        channels * bps
    };
    if frame_bytes == 0 || data.len() < frame_bytes {
        return Err("chunk data trop court".into());
    }
    let frames = data.len() / frame_bytes;
    // Recopie uniquement les échantillons utiles si un padding de trame existe.
    let packed = channels * bps;
    let mut owned = Vec::with_capacity(frames * packed);
    if frame_bytes == packed {
        owned.extend_from_slice(&data[..frames * packed]);
    } else {
        for f in 0..frames {
            let o = f * frame_bytes;
            owned.extend_from_slice(&data[o..o + packed]);
        }
    }
    Ok(NativeAudio {
        channels,
        sample_rate: rate,
        format,
        channel_mask: mask,
        frames,
        data: owned,
    })
}

pub fn decode_wav_file(path: &str) -> Result<NativeAudio, String> {
    let mut f = File::open(path).map_err(|e| e.to_string())?;
    let mut b = Vec::new();
    f.read_to_end(&mut b).map_err(|e| e.to_string())?;
    decode_wav(&b)
}

fn push_u16(v: &mut Vec<u8>, x: u16) {
    v.extend_from_slice(&x.to_le_bytes());
}
fn push_u32(v: &mut Vec<u8>, x: u32) {
    v.extend_from_slice(&x.to_le_bytes());
}

/// Réécrit la source dans son format natif (même bits, même fréquence, même masque).
pub fn encode_wav_native(audio: &NativeAudio) -> Vec<u8> {
    let extensible = audio.channel_mask != 0;
    let fmt_size: u32 = if extensible { 40 } else { 16 };
    let data_bytes = audio.data.len() as u32;
    let mut out = Vec::with_capacity(12 + 8 + fmt_size as usize + 8 + audio.data.len() + 1);
    out.extend_from_slice(b"RIFF");
    let riff_size_at = out.len();
    push_u32(&mut out, 0);
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    push_u32(&mut out, fmt_size);
    if extensible {
        push_u16(&mut out, 0xFFFE);
    } else if audio.format.is_float() {
        push_u16(&mut out, 3);
    } else {
        push_u16(&mut out, 1);
    }
    push_u16(&mut out, audio.channels as u16);
    push_u32(&mut out, audio.sample_rate);
    let bps = audio.format.bytes() as u32;
    let byte_rate = audio.sample_rate * audio.channels as u32 * bps;
    push_u32(&mut out, byte_rate);
    push_u16(&mut out, (audio.channels as u16) * audio.format.bits() / 8);
    push_u16(&mut out, audio.format.bits());
    if extensible {
        push_u16(&mut out, 22); // cbSize
        push_u16(&mut out, audio.format.bits());
        push_u32(&mut out, audio.channel_mask);
        // GUID KSDATAFORMAT_SUBTYPE_PCM / IEEE_FLOAT
        if audio.format.is_float() {
            out.extend_from_slice(&[0x03, 0x00, 0x00, 0x00, 0x00, 0x00, 0x10, 0x00, 0x80, 0x00, 0x00, 0xAA, 0x00, 0x38, 0x9B, 0x71]);
        } else {
            out.extend_from_slice(&[0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x10, 0x00, 0x80, 0x00, 0x00, 0xAA, 0x00, 0x38, 0x9B, 0x71]);
        }
    }
    out.extend_from_slice(b"data");
    push_u32(&mut out, data_bytes);
    out.extend_from_slice(&audio.data);
    if audio.data.len() & 1 == 1 {
        out.push(0);
    }
    let riff_len = (out.len() - 8) as u32;
    out[riff_size_at..riff_size_at + 4].copy_from_slice(&riff_len.to_le_bytes());
    out
}

/// WAV IEEE float 32, à la fréquence donnée (celle de la source après spatialisation).
pub fn encode_wav_f32(channels: u16, rate: u32, samples: &[f32]) -> Vec<u8> {
    let data_bytes = (samples.len() * 4) as u32;
    let mut out = Vec::with_capacity(44 + samples.len() * 4);
    out.extend_from_slice(b"RIFF");
    push_u32(&mut out, 36 + data_bytes);
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    push_u32(&mut out, 16);
    push_u16(&mut out, 3);
    push_u16(&mut out, channels);
    push_u32(&mut out, rate);
    push_u32(&mut out, rate * channels as u32 * 4);
    push_u16(&mut out, channels * 4);
    push_u16(&mut out, 32);
    out.extend_from_slice(b"data");
    push_u32(&mut out, data_bytes);
    for s in samples {
        out.extend_from_slice(&s.to_le_bytes());
    }
    out
}

/// Quantification unique en fin de chaîne, vers un format PCM entier. Pas de dither.
pub fn quantize_pcm(samples: &[f32], format: SampleFormat) -> Result<Vec<u8>, String> {
    if format.is_float() {
        return Err("quantize_pcm attend un format entier".into());
    }
    let mut out = Vec::with_capacity(samples.len() * format.bytes());
    for &x in samples {
        let y = x.clamp(-1.0, 1.0 - f32::EPSILON);
        match format {
            SampleFormat::U8 => {
                let v = ((y * 128.0).round() as i16 + 128).clamp(0, 255) as u8;
                out.push(v);
            }
            SampleFormat::I16 => {
                let v = (y * 32768.0).round().clamp(-32768.0, 32767.0) as i16;
                out.extend_from_slice(&v.to_le_bytes());
            }
            SampleFormat::I24 => {
                let v = (y * 8_388_608.0).round().clamp(-8_388_608.0, 8_388_607.0) as i32;
                out.push((v & 0xFF) as u8);
                out.push(((v >> 8) & 0xFF) as u8);
                out.push(((v >> 16) & 0xFF) as u8);
            }
            SampleFormat::I32 => {
                let v = (y as f64 * 2_147_483_648.0).round().clamp(-2_147_483_648.0, 2_147_483_647.0) as i32;
                out.extend_from_slice(&v.to_le_bytes());
            }
            _ => unreachable!(),
        }
    }
    Ok(out)
}

pub fn encode_wav_pcm(channels: u16, rate: u32, format: SampleFormat, data: &[u8], mask: u32) -> Result<Vec<u8>, String> {
    if format.is_float() {
        return Err("encode_wav_pcm : format entier attendu".into());
    }
    let audio = NativeAudio {
        channels: channels as usize,
        sample_rate: rate,
        format,
        channel_mask: mask,
        frames: if channels == 0 {
            0
        } else {
            data.len() / (channels as usize * format.bytes())
        },
        data: data.to_vec(),
    };
    Ok(encode_wav_native(&audio))
}

/// Construit un WAV de test (PCM ou float) à partir d’octets natifs déjà encodés.
pub fn wrap_wav(channels: u16, rate: u32, format: SampleFormat, data: &[u8], mask: u32) -> Vec<u8> {
    encode_wav_native(&NativeAudio {
        channels: channels as usize,
        sample_rate: rate,
        format,
        channel_mask: mask,
        frames: data.len() / (channels as usize * format.bytes()).max(1),
        data: data.to_vec(),
    })
}

pub const HANDLED_FORMATS: &str = "\
WAV PCM 8/16/24/32 bits et IEEE float 32/64 bits, WAVE_FORMAT_EXTENSIBLE (masque de canaux). \
Refusés : compressé, A-law, µ-law, RF64, AIFF, FLAC.";
