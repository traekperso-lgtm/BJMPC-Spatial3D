//! Spatial3D — cœur temps réel.
//!
//! Spatialisation native : azimut, élévation, distance.
//! Casque : HRTF KEMAR interpolée. Enceintes : VBAP 2D/3D. Ambisonique : décodage AllRAD.
//!
//! Le chemin `Engine::process` est conçu sans allocation, sans verrou et sans appel système.
//! Les poses passent par un seqlock (`ParamMailbox`).

pub mod ambisonics;
pub mod engine;
pub mod ffi;
pub mod hrtf;
pub mod layout;
pub mod math;
pub mod params;
pub mod ring;
pub mod simd;
pub mod vbap;

pub use engine::{Engine, EngineConfig, OutputKind, MAX_BLOCK};
pub use hrtf::{itd_us, HrtfTable};
pub use layout::{layout_from_name, Layout};
pub use params::{EngineParams, ObjectPose, ParamMailbox, MAX_OBJECTS};
pub use ring::SpscRing;
pub use simd::{fir_dot, fir_dot_scalar};
pub use vbap::Panner;
