//! Moteur audio autour de la spatialisation.
//!
//! La HRTF, le VBAP et l’ambisonique restent dans `spatial3d-core`.
//! WASAPI reste dans `spatial3d-wasapi`. Ce crate tient la chaîne :
//! compensation de capture, anneau, dérive, mixage, pièce, distances, limiteur.

pub mod dsp;
pub mod ffi;
pub mod gain;
pub mod live;
pub mod render;
pub mod resample;

pub use dsp::{DistanceAligner, Limiter, RoomReverb};
pub use gain::{capture_gain, HUSH_SCALE};
pub use render::{RenderOptions, Renderer, Source};
pub use resample::{AdaptiveResampler, DriftController, LiveInputStage};

/// Les ponts C++ appellent encore l’interface WASAPI. Ces adresses restent dans
/// la bibliothèque statique du moteur, pour ne lier qu’un seul runtime Rust.
#[cfg(windows)]
#[no_mangle]
pub extern "C" fn s3d_engine_keep_wasapi() {
    use spatial3d_wasapi::ffi as w;
    let _ = w::s3d_wasapi_list as usize;
    let _ = w::s3d_wasapi_play as usize;
    let _ = w::s3d_wasapi_capture_open as usize;
    let _ = w::s3d_wasapi_capture_info as usize;
    let _ = w::s3d_wasapi_capture_run as usize;
    let _ = w::s3d_wasapi_capture_close as usize;
    let _ = w::s3d_process_loopback_available as usize;
    let _ = w::s3d_loopback_open as usize;
    let _ = w::s3d_loopback_info as usize;
    let _ = w::s3d_loopback_run as usize;
    let _ = w::s3d_loopback_close as usize;
    let _ = w::s3d_hush_new as usize;
    let _ = w::s3d_hush_start as usize;
    let _ = w::s3d_hush_stop as usize;
    let _ = w::s3d_hush_gain as usize;
    let _ = w::s3d_hush_free as usize;
    let _ = w::s3d_hush_restore as usize;
    let _ = w::s3d_volume_new as usize;
    let _ = w::s3d_volume_start as usize;
    let _ = w::s3d_volume_stop as usize;
    let _ = w::s3d_volume_set_exclusive as usize;
    let _ = w::s3d_volume_gain as usize;
    let _ = w::s3d_volume_muted as usize;
    let _ = w::s3d_volume_db as usize;
    let _ = w::s3d_volume_percent as usize;
    let _ = w::s3d_volume_digital as usize;
    let _ = w::s3d_volume_free as usize;
    let _ = w::s3d_set_default_endpoint as usize;
    let _ = w::s3d_set_endpoint_71 as usize;
    let _ = w::s3d_prepare_process_for_audio as usize;
}
