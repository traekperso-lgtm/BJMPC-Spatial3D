//! Énumération des périphériques WASAPI.

use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Media::Audio::{
    eCapture, eConsole, eRender, IAudioClient, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator,
    DEVICE_STATE_ACTIVE,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL, COINIT_MULTITHREADED,
    STGM_READ,
};
use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;

// Clés absentes de certains jeux de features : mêmes valeurs que mmdeviceapi / functiondiscoverykeys.
const PKEY_FORM_FACTOR: windows::Win32::UI::Shell::PropertiesSystem::PROPERTYKEY =
    windows::Win32::UI::Shell::PropertiesSystem::PROPERTYKEY {
        fmtid: windows::core::GUID::from_u128(0x1DA5D803_D492_4EDD_8C23_E0C0FFEE7F0E),
        pid: 0,
    };
const PKEY_PHYSICAL_SPEAKERS: windows::Win32::UI::Shell::PropertiesSystem::PROPERTYKEY =
    windows::Win32::UI::Shell::PropertiesSystem::PROPERTYKEY {
        fmtid: windows::core::GUID::from_u128(0x1DA5D803_D492_4EDD_8C23_E0C0FFEE7F0E),
        pid: 3,
    };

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

struct ComGuard(bool);
impl ComGuard {
    fn new() -> Self {
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        Self(hr.is_ok())
    }
}
impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}

fn utf16_to_string(ptr: *const u16) -> String {
    if ptr.is_null() {
        return String::new();
    }
    unsafe {
        let mut len = 0usize;
        while *ptr.add(len) != 0 {
            len += 1;
        }
        String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len))
    }
}

fn default_mask(channels: i32) -> u32 {
    match channels {
        1 => 0x4,
        2 => 0x3,
        3 => 0x7,
        4 => 0x33,
        6 => 0x60F,
        8 => 0x63F,
        10 => 0x5063F,
        12 => 0x2D63F,
        _ => 0,
    }
}

unsafe fn fill(dev: &IMMDevice, capture: bool, default_id: &str) -> EndpointInfo {
    let mut info = EndpointInfo {
        capture,
        form_factor: -1,
        ..EndpointInfo::default()
    };
    if let Ok(id) = dev.GetId() {
        info.id = utf16_to_string(id.0);
        CoTaskMemFree(Some(id.0 as *const _));
    }
    info.is_default = !default_id.is_empty() && info.id == default_id;
    if let Ok(store) = dev.OpenPropertyStore(STGM_READ) {
        let store: IPropertyStore = store;
        if let Ok(v) = store.GetValue(&PKEY_Device_FriendlyName) {
            info.name = v.to_string();
        }
        if let Ok(v) = store.GetValue(&PKEY_FORM_FACTOR) {
            if let Ok(n) = u32::try_from(&v) {
                info.form_factor = n as i32;
            }
        }
        if let Ok(v) = store.GetValue(&PKEY_PHYSICAL_SPEAKERS) {
            if let Ok(n) = u32::try_from(&v) {
                info.physical_mask = n;
            }
        }
    }
    info.headphones = !capture && (info.form_factor == 3 || info.form_factor == 5);
    if let Ok(client) = dev.Activate::<IAudioClient>(CLSCTX_ALL, None) {
        if let Ok(mix) = client.GetMixFormat() {
            if !mix.is_null() {
                info.mix_channels = (*mix).nChannels as i32;
                info.mix_rate = (*mix).nSamplesPerSec as i32;
                if (*mix).wFormatTag == 0xFFFE && (*mix).cbSize >= 22 {
                    let ext = mix as *const windows::Win32::Media::Audio::WAVEFORMATEXTENSIBLE;
                    info.mix_mask = std::ptr::addr_of!((*ext).dwChannelMask).read_unaligned();
                }
                if info.mix_mask == 0 {
                    info.mix_mask = default_mask(info.mix_channels);
                }
                CoTaskMemFree(Some(mix as *const _));
            }
        }
    }
    info
}

pub fn list_endpoints(capture: bool) -> Result<Vec<EndpointInfo>, String> {
    let _com = ComGuard::new();
    unsafe {
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).map_err(|e| e.to_string())?;
        let flow = if capture { eCapture } else { eRender };
        let default_id = enumerator
            .GetDefaultAudioEndpoint(flow, eConsole)
            .ok()
            .and_then(|dev| dev.GetId().ok())
            .map(|id| {
                let s = utf16_to_string(id.0);
                CoTaskMemFree(Some(id.0 as *const _));
                s
            })
            .unwrap_or_default();
        let collection = enumerator
            .EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE)
            .map_err(|e| e.to_string())?;
        let count = collection.GetCount().map_err(|e| e.to_string())?;
        let mut out = Vec::with_capacity(count as usize);
        for i in 0..count {
            let dev = collection.Item(i).map_err(|e| e.to_string())?;
            out.push(fill(&dev, capture, &default_id));
        }
        Ok(out)
    }
}
