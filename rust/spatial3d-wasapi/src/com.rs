//! Aides COM communes à la chaîne WASAPI.

use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Media::Audio::{
    eCapture, eConsole, eRender, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_MULTITHREADED,
};
use windows::Win32::System::Threading::{
    AvRevertMmThreadCharacteristics, AvSetMmThreadCharacteristicsW, CreateEventW,
};

pub struct ComGuard(bool);

impl ComGuard {
    pub fn new() -> Self {
        Self(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok())
    }

    pub fn ok(&self) -> bool {
        self.0
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}

pub struct Event(pub HANDLE);

unsafe impl Send for Event {}
unsafe impl Sync for Event {}

impl Event {
    pub fn auto() -> Result<Self, String> {
        let handle = unsafe { CreateEventW(None, false, false, None) }.map_err(|e| e.to_string())?;
        Ok(Self(handle))
    }

    pub fn manual() -> Result<Self, String> {
        let handle = unsafe { CreateEventW(None, true, false, None) }.map_err(|e| e.to_string())?;
        Ok(Self(handle))
    }
}

impl Drop for Event {
    fn drop(&mut self) {
        if !self.0 .0.is_null() {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

pub struct Mmcss(Option<HANDLE>);

impl Mmcss {
    pub fn pro_audio() -> Self {
        let mut task = 0u32;
        let handle = unsafe { AvSetMmThreadCharacteristicsW(windows::core::w!("Pro Audio"), &mut task) }.ok();
        Self(handle)
    }
}

impl Drop for Mmcss {
    fn drop(&mut self) {
        if let Some(handle) = self.0 {
            unsafe {
                let _ = AvRevertMmThreadCharacteristics(handle);
            }
        }
    }
}

pub fn wide(id: &str) -> Vec<u16> {
    id.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn utf16_to_string(ptr: *const u16) -> String {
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

pub fn default_mask(channels: i32) -> u32 {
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

pub unsafe fn open_device(id: &str, capture: bool) -> windows::core::Result<IMMDevice> {
    let enumerator: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
    if id.is_empty() {
        enumerator.GetDefaultAudioEndpoint(if capture { eCapture } else { eRender }, eConsole)
    } else {
        let w = wide(id);
        enumerator.GetDevice(PCWSTR(w.as_ptr()))
    }
}

pub fn hr_text(what: &str, err: windows::core::Error) -> String {
    format!("{what} (HRESULT 0x{:08X})", err.code().0 as u32)
}
