//! Chemin direct : source binaire restaurée, puis spatialisation 360° (azimut, élévation, distance).
//!
//! Les échantillons restent à la fréquence native. Pas de rééchantillonnage audio.
//! Le casque réutilise l’HRTF KEMAR du cœur ; les enceintes réutilisent le VBAP 2D/3D.
//! Si la fréquence n’est pas 48 kHz, seules les réponses HRTF sont rééchantillonnées
//! (la table KEMAR est mesurée à 48 kHz) ; l’audio source n’est pas touché.

use crate::decode::{
    decode_wav, encode_wav_f32, encode_wav_native, encode_wav_pcm, quantize_pcm, NativeAudio,
    SampleFormat,
};
use crate::engine::{Engine, EngineConfig, OutputKind, MAX_BLOCK};
use crate::layout::{
    channel_position, default_mask, layout_from_name, ChannelId, Layout, DEFAULT_DIST,
};
use crate::params::{ObjectPose, MAX_OBJECTS};
use std::fs::File;
use std::io::Write;

/// Sortie demandée. `Speakers` accepte toute disposition, y compris stéréo 2.0 et layouts libres.
#[derive(Clone, Debug)]
pub enum DirectSink {
    Headphones,
    Speakers(Layout),
}

impl DirectSink {
    pub fn from_name(name: &str) -> Result<Self, String> {
        let layout = layout_from_name(name).ok_or_else(|| format!("disposition inconnue : {name}"))?;
        if layout.headphones {
            Ok(Self::Headphones)
        } else {
            Ok(Self::Speakers(layout))
        }
    }

    pub fn channels(&self) -> usize {
        match self {
            Self::Headphones => 2,
            Self::Speakers(l) => l.speakers.len(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct DirectOptions {
    pub sink: DirectSink,
    /// Poses libres (un objet par canal). `None` : lit ITU à partir du masque ou du nombre de canaux.
    pub poses: Option<Vec<ObjectPose>>,
    pub ambisonics: bool,
    pub limiter: bool,
    pub block: usize,
}

impl DirectOptions {
    pub fn headphones() -> Self {
        Self {
            sink: DirectSink::Headphones,
            poses: None,
            ambisonics: false,
            limiter: true,
            block: 64,
        }
    }
}

#[derive(Clone, Debug)]
pub struct DirectRender {
    pub source: NativeAudio,
    pub sample_rate: u32,
    pub channels: usize,
    pub samples: Vec<f32>,
}

/// Restaure le WAV : format, fréquence et octets d’échantillons d’origine.
pub fn restore_wav(bytes: &[u8]) -> Result<NativeAudio, String> {
    decode_wav(bytes)
}

/// Réécrit la source telle quelle (même format, même fréquence). Fidélité bit à bit du chunk data.
pub fn rewrite_native(audio: &NativeAudio) -> Vec<u8> {
    encode_wav_native(audio)
}

fn bed_poses(audio: &NativeAudio) -> Result<Vec<ObjectPose>, String> {
    if audio.channels == 0 || audio.channels > MAX_OBJECTS {
        return Err("nombre de canaux hors limites du moteur (1..=16)".into());
    }
    let mask = if audio.channel_mask != 0 {
        audio.channel_mask
    } else {
        default_mask(audio.channels)
    };
    let mut poses = Vec::with_capacity(audio.channels);
    for i in 0..audio.channels {
        let cid = if mask != 0 {
            nth_channel(mask, i).unwrap_or(ChannelId::from_i32(i as i32))
        } else {
            ChannelId::from_i32(i as i32)
        };
        if let Some((az, el, lfe)) = channel_position(cid, mask) {
            poses.push(ObjectPose {
                azimuth_deg: az,
                elevation_deg: el,
                distance_m: DEFAULT_DIST,
                gain: if lfe { 0.5 } else { 1.0 },
                mute: false,
            });
        } else {
            poses.push(ObjectPose {
                azimuth_deg: 0.0,
                elevation_deg: 0.0,
                distance_m: DEFAULT_DIST,
                gain: 1.0,
                mute: false,
            });
        }
    }
    Ok(poses)
}

fn nth_channel(mask: u32, n: usize) -> Option<ChannelId> {
    let mut seen = 0;
    for id in 0..32 {
        if (mask >> id) & 1 == 1 {
            if seen == n {
                return Some(ChannelId::from_i32(id));
            }
            seen += 1;
        }
    }
    None
}

/// Décode par blocs, spatialise, conserve la fréquence native. Une conversion f32 par échantillon.
pub fn spatialize(audio: &NativeAudio, opt: &DirectOptions) -> Result<DirectRender, String> {
    if audio.sample_rate < 8000 || audio.sample_rate > 192_000 {
        return Err("fréquence hors limites du moteur".into());
    }
    let in_ch = audio.channels;
    if !opt.ambisonics && (in_ch == 0 || in_ch > MAX_OBJECTS) {
        return Err("nombre de canaux hors limites du moteur (1..=16)".into());
    }
    let block = opt.block.clamp(1, MAX_BLOCK);
    let (output, layout) = match &opt.sink {
        DirectSink::Headphones => (OutputKind::Headphones, None),
        DirectSink::Speakers(l) => (OutputKind::Speakers, Some(l.clone())),
    };
    let mut eng = Engine::new(EngineConfig {
        sample_rate: audio.sample_rate as f32,
        input_channels: in_ch,
        output,
        layout,
        max_block: block,
        ambisonics: opt.ambisonics,
    })?;
    eng.set_limiter(opt.limiter);
    if !opt.ambisonics {
        let poses = if let Some(p) = &opt.poses {
            if p.len() != in_ch {
                return Err("une pose par canal d’entrée".into());
            }
            p.clone()
        } else {
            bed_poses(audio)?
        };
        eng.set_poses(&poses);
    }
    let out_ch = eng.output_channels();
    let mut samples = vec![0.0f32; audio.frames * out_ch];
    let mut in_blk = vec![0.0f32; block * in_ch];
    let mut out_blk = vec![0.0f32; block * out_ch];
    let mut f = 0usize;
    while f < audio.frames {
        let n = (audio.frames - f).min(block);
        audio.decode_frames_f32(f, n, &mut in_blk)?;
        eng.process(&in_blk[..n * in_ch], &mut out_blk[..n * out_ch], n);
        samples[f * out_ch..(f + n) * out_ch].copy_from_slice(&out_blk[..n * out_ch]);
        f += n;
    }
    Ok(DirectRender {
        source: audio.clone(),
        sample_rate: audio.sample_rate,
        channels: out_ch,
        samples,
    })
}

pub fn spatialize_wav(bytes: &[u8], opt: &DirectOptions) -> Result<DirectRender, String> {
    let audio = decode_wav(bytes)?;
    spatialize(&audio, opt)
}

/// Écrit le rendu : f32 à la fréquence native (le DSP est f32), ou PCM source si `keep_pcm`.
pub fn write_render(path: &str, render: &DirectRender, keep_pcm: bool) -> Result<(), String> {
    let bytes = if keep_pcm && !render.source.format.is_float() {
        let pcm = quantize_pcm(&render.samples, render.source.format)?;
        encode_wav_pcm(
            render.channels as u16,
            render.sample_rate,
            render.source.format,
            &pcm,
            0,
        )?
    } else if keep_pcm && render.source.format == SampleFormat::F32 && render.channels == render.source.channels
    {
        // f32 source : le rendu spatialisé n’est plus la source ; on écrit quand même f32 natif.
        encode_wav_f32(render.channels as u16, render.sample_rate, &render.samples)
    } else {
        encode_wav_f32(render.channels as u16, render.sample_rate, &render.samples)
    };
    let mut f = File::create(path).map_err(|e| e.to_string())?;
    f.write_all(&bytes).map_err(|e| e.to_string())?;
    Ok(())
}

pub fn write_native(path: &str, audio: &NativeAudio) -> Result<(), String> {
    let mut f = File::create(path).map_err(|e| e.to_string())?;
    f.write_all(&encode_wav_native(audio)).map_err(|e| e.to_string())?;
    Ok(())
}
