//! Spatial3D — chaîne audio Windows en Rust.
//!
//! Les appels passent par WASAPI (`IAudioClient`, `IMMDevice`), sans couche
//! intermédiaire entre l'application et le pilote. Hors Windows, le crate
//! ne expose que des erreurs : la VM d'intégration ne peut pas ouvrir de carte son.

#[cfg(windows)]
mod capture;
#[cfg(windows)]
mod com;
#[cfg(windows)]
mod devices;
#[cfg(windows)]
pub mod ffi;
#[cfg(windows)]
mod hush;
#[cfg(windows)]
mod loopback;
#[cfg(windows)]
mod policy;
#[cfg(windows)]
mod process;
#[cfg(windows)]
mod render;
#[cfg(windows)]
mod volume;

#[cfg(windows)]
pub use capture::Capture;
#[cfg(windows)]
pub use devices::{list_endpoints, EndpointInfo};
#[cfg(windows)]
pub use hush::{restore as restore_hushed, Hush, HUSH_SCALE};
#[cfg(windows)]
pub use loopback::{process_loopback_available, Loopback};
#[cfg(windows)]
pub use policy::set_default_endpoint;
#[cfg(windows)]
pub use process::prepare as prepare_process_for_audio;
#[cfg(windows)]
pub use render::{play, PlayOptions};
#[cfg(windows)]
pub use volume::VolumeWatch;

#[cfg(not(windows))]
#[derive(Clone, Debug, Default)]
pub struct EndpointInfo {
    pub id: String,
    pub name: String,
    pub capture: bool,
    pub is_default: bool,
    pub mix_channels: i32,
    pub mix_rate: i32,
    pub mix_mask: u32,
    pub physical_mask: u32,
    pub form_factor: i32,
    pub headphones: bool,
}

#[cfg(not(windows))]
pub fn list_endpoints(_capture: bool) -> Result<Vec<EndpointInfo>, String> {
    Err("WASAPI n'existe que sous Windows".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hors_windows_la_liste_est_refusee() {
        #[cfg(not(windows))]
        assert!(list_endpoints(false).is_err());
    }
}
