//! Interface C pour l’application Windows. Le moteur reste sans allocation dans `process`.

use crate::engine::{Engine, EngineConfig, OutputKind, MAX_BLOCK};
use crate::layout::{ChannelId, Layout, Speaker, DEFAULT_DIST};
use crate::params::{ObjectPose, MAX_OBJECTS};

pub struct S3dEngine {
    engine: Engine,
}

#[repr(C)]
pub struct S3dPose {
    pub azimuth_deg: f32,
    pub elevation_deg: f32,
    pub distance_m: f32,
    pub gain: f32,
}

#[repr(C)]
pub struct S3dSpeaker {
    pub azimuth_deg: f32,
    pub elevation_deg: f32,
    pub lfe: u8,
}

/// Crée un moteur. `headphones != 0` : sortie binaurale, les enceintes sont ignorées.
/// Sinon `speakers` décrit la disposition, dans l’ordre des canaux de sortie.
/// Retourne un pointeur nul si la configuration est refusée.
#[no_mangle]
pub unsafe extern "C" fn s3d_engine_create(
    sample_rate: f32,
    input_channels: u32,
    headphones: u32,
    speakers: *const S3dSpeaker,
    speaker_count: u32,
    poses: *const S3dPose,
    pose_count: u32,
) -> *mut S3dEngine {
    if !(sample_rate.is_finite()) || sample_rate < 8000.0 || sample_rate > 192_000.0 {
        return std::ptr::null_mut();
    }
    let in_ch = input_channels as usize;
    let npose = pose_count as usize;
    if in_ch == 0 || in_ch > MAX_OBJECTS || npose != in_ch || poses.is_null() {
        return std::ptr::null_mut();
    }
    let headphones = headphones != 0;
    let layout = if headphones {
        None
    } else {
        let n = speaker_count as usize;
        if n == 0 || n > 32 || speakers.is_null() {
            return std::ptr::null_mut();
        }
        let raw = std::slice::from_raw_parts(speakers, n);
        let mut layout = Layout {
            name: "sortie".into(),
            speakers: Vec::with_capacity(n),
            headphones: false,
        };
        for (i, sp) in raw.iter().enumerate() {
            layout.speakers.push(Speaker {
                id: ChannelId::from_i32(i as i32),
                az: sp.azimuth_deg,
                el: sp.elevation_deg,
                dist: DEFAULT_DIST,
                lfe: sp.lfe != 0,
            });
        }
        Some(layout)
    };

    let mut engine = match Engine::new(EngineConfig {
        sample_rate,
        input_channels: in_ch,
        output: if headphones {
            OutputKind::Headphones
        } else {
            OutputKind::Speakers
        },
        layout,
        max_block: MAX_BLOCK,
        ambisonics: false,
    }) {
        Ok(e) => e,
        Err(_) => return std::ptr::null_mut(),
    };
    engine.set_limiter(false);
    let raw_poses = std::slice::from_raw_parts(poses, npose);
    let mut owned = [ObjectPose::default(); MAX_OBJECTS];
    for (i, p) in raw_poses.iter().enumerate() {
        owned[i] = ObjectPose {
            azimuth_deg: p.azimuth_deg,
            elevation_deg: p.elevation_deg,
            distance_m: if p.distance_m.is_finite() {
                p.distance_m
            } else {
                1.5
            },
            gain: if p.gain.is_finite() { p.gain } else { 0.0 },
            mute: false,
        };
    }
    engine.set_poses(&owned[..npose]);
    Box::into_raw(Box::new(S3dEngine { engine }))
}

#[no_mangle]
pub unsafe extern "C" fn s3d_engine_destroy(engine: *mut S3dEngine) {
    if !engine.is_null() {
        drop(Box::from_raw(engine));
    }
}

#[no_mangle]
pub unsafe extern "C" fn s3d_engine_out_channels(engine: *const S3dEngine) -> u32 {
    if engine.is_null() {
        0
    } else {
        (*engine).engine.output_channels() as u32
    }
}

/// Met à jour les poses (azimut, élévation, distance, gain). Hors création, pour l’effet 8D.
#[no_mangle]
pub unsafe extern "C" fn s3d_engine_set_poses(
    engine: *mut S3dEngine,
    poses: *const S3dPose,
    pose_count: u32,
) -> i32 {
    if engine.is_null() || poses.is_null() {
        return -1;
    }
    let n = pose_count as usize;
    if n == 0 || n > MAX_OBJECTS {
        return -1;
    }
    let raw = std::slice::from_raw_parts(poses, n);
    let mut owned = [ObjectPose::default(); MAX_OBJECTS];
    for (i, p) in raw.iter().enumerate() {
        owned[i] = ObjectPose {
            azimuth_deg: p.azimuth_deg,
            elevation_deg: p.elevation_deg,
            distance_m: if p.distance_m.is_finite() {
                p.distance_m
            } else {
                1.5
            },
            gain: if p.gain.is_finite() { p.gain } else { 0.0 },
            mute: false,
        };
    }
    (*engine).engine.set_poses(&owned[..n]);
    0
}

/// Gains VBAP d’une direction vers la disposition. `gains_out` a `speaker_count` cases.
#[no_mangle]
pub unsafe extern "C" fn s3d_speaker_gains(
    speakers: *const S3dSpeaker,
    speaker_count: u32,
    azimuth_deg: f32,
    elevation_deg: f32,
    gains_out: *mut f32,
) -> i32 {
    let n = speaker_count as usize;
    if speakers.is_null() || gains_out.is_null() || n == 0 || n > 32 {
        return -1;
    }
    let raw = std::slice::from_raw_parts(speakers, n);
    let mut layout = Layout {
        name: "sortie".into(),
        speakers: Vec::with_capacity(n),
        headphones: false,
    };
    for (i, sp) in raw.iter().enumerate() {
        layout.speakers.push(Speaker {
            id: ChannelId::from_i32(i as i32),
            az: sp.azimuth_deg,
            el: sp.elevation_deg,
            dist: DEFAULT_DIST,
            lfe: sp.lfe != 0,
        });
    }
    let panner = crate::vbap::Panner::new(&layout);
    let g = panner.gains(azimuth_deg, elevation_deg);
    let out = std::slice::from_raw_parts_mut(gains_out, n);
    for i in 0..n {
        out[i] = g.get(i).copied().unwrap_or(0.0);
    }
    0
}

/// Traite `frames` trames, par blocs d’au plus 256. Aucune allocation.
#[no_mangle]
pub unsafe extern "C" fn s3d_engine_process(
    engine: *mut S3dEngine,
    input: *const f32,
    output: *mut f32,
    frames: u32,
) -> i32 {
    if engine.is_null() || input.is_null() || output.is_null() {
        return -1;
    }
    let eng = &mut *engine;
    let in_ch = eng.engine.input_channels();
    let out_ch = eng.engine.output_channels();
    let mut done = 0usize;
    let frames = frames as usize;
    while done < frames {
        let n = (frames - done).min(MAX_BLOCK);
        let inp = std::slice::from_raw_parts(input.add(done * in_ch), n * in_ch);
        let out = std::slice::from_raw_parts_mut(output.add(done * out_ch), n * out_ch);
        eng.engine.process(inp, out, n);
        done += n;
    }
    0
}
