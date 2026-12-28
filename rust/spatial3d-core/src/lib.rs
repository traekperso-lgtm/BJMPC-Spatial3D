//! Spatial3D — cœur temps réel.
//!
//! Spatialisation native : azimut, élévation, distance.
//! Casque : HRTF KEMAR interpolée. Enceintes : VBAP 2D/3D. Ambisonique : décodage AllRAD.
//!
//! Le chemin `Engine::process` est conçu sans allocation, sans verrou et sans appel système.
//! Les poses passent par un seqlock (`ParamMailbox`).

pub mod ambisonics;
pub mod decode;
pub mod direct;
pub mod engine;
pub mod ffi;
pub mod hrtf;
pub mod layout;
pub mod math;
pub mod params;
pub mod ring;
pub mod simd;
pub mod vbap;

pub use decode::{decode_wav, decode_wav_file, NativeAudio, SampleFormat, HANDLED_FORMATS};
pub use direct::{restore_wav, spatialize, spatialize_wav, DirectOptions, DirectRender, DirectSink};
pub use engine::{Engine, EngineConfig, OutputKind, MAX_BLOCK};
pub use hrtf::{itd_us, HrtfTable};
pub use layout::{layout_from_name, layout_from_speakers, Layout};
pub use params::{EngineParams, ObjectPose, ParamMailbox, MAX_OBJECTS};
pub use ring::SpscRing;
pub use simd::{fir_dot, fir_dot_scalar};
pub use vbap::Panner;
