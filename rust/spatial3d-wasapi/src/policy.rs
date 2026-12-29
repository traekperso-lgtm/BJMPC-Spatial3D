//! Périphérique par défaut et format 7.1, via IPolicyConfig.

use crate::com::{wide, ComGuard};
use windows::core::{interface, GUID, HRESULT, PCWSTR, PROPVARIANT};
use windows::Win32::Media::Audio::{eConsole, eMultimedia, WAVEFORMATEXTENSIBLE, WAVEFORMATEX};
use windows::Win32::Media::KernelStreaming::KSDATAFORMAT_SUBTYPE_PCM;
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};
use windows::Win32::UI::Shell::PropertiesSystem::PROPERTYKEY;

const CLSID_POLICY: GUID = GUID::from_u128(0x870AF99C_171D_4F9E_AF0D_E63DF40C2BC9);
const PKEY_PHYSICAL_SPEAKERS: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0x1DA5D803_D492_4EDD_8C23_E0C0FFEE7F0E),
    pid: 3,
};

#[interface("f8679f50-850a-41cf-9c72-430f290290c8")]
unsafe trait IPolicyConfig: windows::core::IUnknown {
    unsafe fn get_mix_format(&self, device: PCWSTR, format: *mut *mut WAVEFORMATEX) -> HRESULT;
    unsafe fn get_device_format(&self, device: PCWSTR, default: i32, format: *mut *mut WAVEFORMATEX) -> HRESULT;
    unsafe fn reset_device_format(&self, device: PCWSTR) -> HRESULT;
    unsafe fn set_device_format(&self, device: PCWSTR, endpoint: *mut WAVEFORMATEX, mix: *mut WAVEFORMATEX) -> HRESULT;
    unsafe fn get_processing_period(&self, device: PCWSTR, default: i32, default_period: *mut i64, min_period: *mut i64) -> HRESULT;
    unsafe fn set_processing_period(&self, device: PCWSTR, period: *mut i64) -> HRESULT;
    unsafe fn get_share_mode(&self, device: PCWSTR, mode: *mut core::ffi::c_void) -> HRESULT;
    unsafe fn set_share_mode(&self, device: PCWSTR, mode: *mut core::ffi::c_void) -> HRESULT;
    unsafe fn get_property_value(&self, device: PCWSTR, fx: i32, key: *const PROPERTYKEY, value: *mut PROPVARIANT) -> HRESULT;
    unsafe fn set_property_value(&self, device: PCWSTR, fx: i32, key: *const PROPERTYKEY, value: *const PROPVARIANT) -> HRESULT;
    unsafe fn set_default_endpoint(&self, device: PCWSTR, role: i32) -> HRESULT;
    unsafe fn set_endpoint_visibility(&self, device: PCWSTR, visible: i32) -> HRESULT;
}

fn policy() -> Result<IPolicyConfig, String> {
    unsafe {
        CoCreateInstance(&CLSID_POLICY, None, CLSCTX_ALL)
            .map_err(|e| crate::com::hr_text("Interface de configuration audio indisponible", e))
    }
}

pub fn set_default_endpoint(id: &str) -> Result<(), String> {
    let _com = ComGuard::new();
    let policy = policy()?;
    let wide = wide(id);
    unsafe {
        for role in [eConsole.0, eMultimedia.0] {
            let hr = policy.set_default_endpoint(PCWSTR(wide.as_ptr()), role);
            if hr.is_err() {
                return Err(format!(
                    "Changement du peripherique par defaut refuse (HRESULT 0x{:08X})",
                    hr.0 as u32
                ));
            }
        }
    }
    Ok(())
}

fn pcm_71(rate: i32, bits: u16) -> WAVEFORMATEXTENSIBLE {
    let block = 8 * (bits / 8);
    WAVEFORMATEXTENSIBLE {
        Format: WAVEFORMATEX {
            wFormatTag: 0xFFFE,
            nChannels: 8,
            nSamplesPerSec: rate as u32,
            nAvgBytesPerSec: rate as u32 * block as u32,
            nBlockAlign: block,
            wBitsPerSample: bits,
            cbSize: 22,
        },
        Samples: windows::Win32::Media::Audio::WAVEFORMATEXTENSIBLE_0 {
            wValidBitsPerSample: bits,
        },
        dwChannelMask: 0x63F,
        SubFormat: KSDATAFORMAT_SUBTYPE_PCM,
    }
}

pub fn set_endpoint_71(id: &str, capture: bool, rate: i32) -> Result<(), String> {
    let _com = ComGuard::new();
    let policy = policy()?;
    let wide = wide(id);
    unsafe {
        if !capture {
            let mut value = PROPVARIANT::default();
            // VT_UI4 = 19. On écrit le champ sans passer par un constructeur absent.
            let raw = &mut value as *mut PROPVARIANT as *mut u8;
            std::ptr::write_unaligned(raw as *mut u16, 19);
            std::ptr::write_unaligned(raw.add(8) as *mut u32, 0x63F);
            let hr = policy.set_property_value(PCWSTR(wide.as_ptr()), 0, &PKEY_PHYSICAL_SPEAKERS, &value);
            if hr.is_err() {
                return Err(format!("Configuration 7.1 refusee (HRESULT 0x{:08X})", hr.0 as u32));
            }
        }
        let mut last = HRESULT(0);
        for bits in [24u16, 16] {
            let mut format = pcm_71(rate, bits);
            let hr = policy.set_device_format(
                PCWSTR(wide.as_ptr()),
                &mut format.Format,
                &mut format.Format,
            );
            if hr.is_ok() {
                return Ok(());
            }
            last = hr;
        }
        Err(format!(
            "Format 7.1 refuse par le peripherique (HRESULT 0x{:08X})",
            last.0 as u32
        ))
    }
}
