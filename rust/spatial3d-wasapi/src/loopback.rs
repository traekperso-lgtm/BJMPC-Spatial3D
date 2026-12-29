//! Capture stéréo du son des autres applications. Windows a déjà mélangé chaque application.

use crate::com::{ComGuard, Event, Mmcss};
use std::sync::{Arc, Mutex};
use windows::core::{implement, Interface, IUnknown, HRESULT};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Media::Audio::{
    IActivateAudioInterfaceAsyncOperation, IActivateAudioInterfaceCompletionHandler,
    IActivateAudioInterfaceCompletionHandler_Impl, IAudioCaptureClient, IAudioClient,
    AUDCLNT_BUFFERFLAGS_DATA_DISCONTINUITY, AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED,
    AUDCLNT_STREAMFLAGS_EVENTCALLBACK, AUDCLNT_STREAMFLAGS_LOOPBACK, AUDIOCLIENT_ACTIVATION_PARAMS,
    AUDIOCLIENT_ACTIVATION_PARAMS_0, AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
    AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS, PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE,
    WAVEFORMATEX,
};
use windows::Win32::System::Com::{IAgileObject, IAgileObject_Impl, CLSCTX_ALL};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW};
use windows::Win32::System::Threading::{GetCurrentProcessId, WaitForSingleObject};

const LOOPBACK_FLAGS: u32 =
    AUDCLNT_STREAMFLAGS_LOOPBACK | AUDCLNT_STREAMFLAGS_EVENTCALLBACK | 0x8000_0000 | 0x0800_0000;

#[repr(C)]
struct OsVersion {
    size: u32,
    major: u32,
    minor: u32,
    build: u32,
    platform: u32,
    csd: [u16; 128],
}

type RtlGetVersionFn = unsafe extern "system" fn(*mut OsVersion) -> i32;
type ActivateFn = unsafe extern "system" fn(
    *const u16,
    *const windows::core::GUID,
    *const core::ffi::c_void,
    *mut core::ffi::c_void,
    *mut *mut core::ffi::c_void,
) -> HRESULT;

fn proc(module: windows::core::PCWSTR, name: &[u8]) -> Option<unsafe extern "system" fn() -> isize> {
    unsafe {
        let mut handle = GetModuleHandleW(module).ok();
        if handle.is_none() {
            handle = LoadLibraryW(module).ok();
        }
        let handle = handle?;
        GetProcAddress(handle, windows::core::PCSTR(name.as_ptr()))
    }
}

fn activate_fn() -> Option<ActivateFn> {
    proc(windows::core::w!("Mmdevapi.dll"), b"ActivateAudioInterfaceAsync\0").map(|f| unsafe { std::mem::transmute(f) })
}

pub fn process_loopback_available() -> bool {
    let Some(rtl) = proc(windows::core::w!("ntdll.dll"), b"RtlGetVersion\0") else {
        return false;
    };
    let rtl: RtlGetVersionFn = unsafe { std::mem::transmute(rtl) };
    let mut info = OsVersion {
        size: std::mem::size_of::<OsVersion>() as u32,
        major: 0,
        minor: 0,
        build: 0,
        platform: 0,
        csd: [0; 128],
    };
    if unsafe { rtl(&mut info) } != 0 {
        return false;
    }
    if info.major > 10 {
        return activate_fn().is_some();
    }
    info.major == 10 && info.build >= 19041 && activate_fn().is_some()
}

#[implement(IActivateAudioInterfaceCompletionHandler, IAgileObject)]
struct Handler {
    done: HANDLE,
    result: Arc<Mutex<Option<(HRESULT, Option<IUnknown>)>>>,
}

impl IActivateAudioInterfaceCompletionHandler_Impl for Handler_Impl {
    fn ActivateCompleted(
        &self,
        operation: Option<&IActivateAudioInterfaceAsyncOperation>,
    ) -> windows::core::Result<()> {
        let mut hr = HRESULT(0x8000_4005u32 as i32);
        let mut unk = None;
        if let Some(operation) = operation {
            unsafe {
                let _ = operation.GetActivateResult(&mut hr, &mut unk);
            }
        }
        *self.result.lock().unwrap() = Some((hr, unk));
        unsafe {
            let _ = windows::Win32::System::Threading::SetEvent(self.done);
        }
        Ok(())
    }
}

impl IAgileObject_Impl for Handler_Impl {}

pub struct Loopback {
    _com: ComGuard,
    client: IAudioClient,
    capture: IAudioCaptureClient,
    event: Event,
    pub channels: i32,
    pub rate: i32,
    pub period_ms: f64,
    pub mode: String,
    conv: Vec<f32>,
}

impl Loopback {
    pub fn open(rate: i32) -> Result<Self, String> {
        if !process_loopback_available() {
            return Err("La capture des autres applications demande Windows 10 version 2004 ou plus recent.".into());
        }
        let activate = activate_fn().ok_or("ActivateAudioInterfaceAsync introuvable")?;
        let com = ComGuard::new();
        unsafe { Self::open_inner(com, activate, rate) }
    }

    unsafe fn open_inner(com: ComGuard, activate: ActivateFn, rate: i32) -> Result<Self, String> {
        let mut params = AUDIOCLIENT_ACTIVATION_PARAMS {
            ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
            Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 {
                ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
                    TargetProcessId: GetCurrentProcessId(),
                    ProcessLoopbackMode: PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE,
                },
            },
        };
        // PROPVARIANT VT_BLOB pointant vers la pile : ne pas appeler PropVariantClear.
        #[repr(C)]
        struct BlobVariant {
            vt: u16,
            reserved: [u16; 3],
            size: u32,
            pad: u32,
            data: *mut u8,
        }
        let variant = BlobVariant {
            vt: 65,
            reserved: [0; 3],
            size: std::mem::size_of_val(&params) as u32,
            pad: 0,
            data: &mut params as *mut _ as *mut u8,
        };
        let done = Event::manual()?;
        let result = Arc::new(Mutex::new(None));
        let handler: IActivateAudioInterfaceCompletionHandler = Handler {
            done: done.0,
            result: result.clone(),
        }
        .into();
        let path: Vec<u16> = "VAD\\Process_Loopback\0".encode_utf16().collect();
        let mut operation = std::ptr::null_mut();
        let hr = activate(
            path.as_ptr(),
            &IAudioClient::IID,
            &variant as *const _ as *const core::ffi::c_void,
            Interface::as_raw(&handler),
            &mut operation,
        );
        if hr.is_err() {
            return Err(format!("Capture des autres applications refusee (HRESULT 0x{:08X})", hr.0 as u32));
        }
        let _ = WaitForSingleObject(done.0, 5000);
        if !operation.is_null() {
            let _ = IUnknown::from_raw(operation);
        }
        let (activate_hr, unk) = result
            .lock()
            .unwrap()
            .take()
            .unwrap_or((HRESULT(0x8000_4005u32 as i32), None));
        if activate_hr.is_err() || unk.is_none() {
            return Err(format!(
                "Capture des autres applications refusee (HRESULT 0x{:08X})",
                activate_hr.0 as u32
            ));
        }
        let client: IAudioClient = unk
            .unwrap()
            .cast()
            .map_err(|e| crate::com::hr_text("Client de capture indisponible", e))?;
        let rate = if rate > 0 { rate } else { 48000 };
        let format = WAVEFORMATEX {
            wFormatTag: 3,
            nChannels: 2,
            nSamplesPerSec: rate as u32,
            nAvgBytesPerSec: rate as u32 * 8,
            nBlockAlign: 8,
            wBitsPerSample: 32,
            cbSize: 0,
        };
        client
            .Initialize(AUDCLNT_SHAREMODE_SHARED, LOOPBACK_FLAGS, 0, 0, &format, None)
            .map_err(|e| crate::com::hr_text("Initialisation de la capture stereo refusee", e))?;
        let event = Event::auto()?;
        client
            .SetEventHandle(event.0)
            .map_err(|_| "Evenement de capture indisponible".to_string())?;
        let capture: IAudioCaptureClient = client
            .GetService()
            .map_err(|e| crate::com::hr_text("Service de capture indisponible", e))?;
        let _ = CLSCTX_ALL;
        Ok(Self {
            _com: com,
            client,
            capture,
            event,
            channels: 2,
            rate,
            period_ms: 10.0,
            mode: "stereo des autres applications".into(),
            conv: Vec::new(),
        })
    }

    pub fn run<F, S>(&mut self, mut sink: F, stop: S) -> Result<(), String>
    where
        F: FnMut(&[f32], bool, bool),
        S: Fn() -> bool,
    {
        let _com = ComGuard::new();
        let _mmcss = Mmcss::pro_audio();
        unsafe {
            self.client
                .Start()
                .map_err(|_| "Demarrage de la capture impossible".to_string())?;
            let mut err = String::new();
            while !stop() {
                let _ = WaitForSingleObject(self.event.0, 50);
                let mut packet = match self.capture.GetNextPacketSize() {
                    Ok(n) => n,
                    Err(_) => {
                        err = "Capture interrompue".into();
                        break;
                    }
                };
                while packet > 0 {
                    let mut data = std::ptr::null_mut();
                    let mut frames = 0u32;
                    let mut flags = 0u32;
                    if self
                        .capture
                        .GetBuffer(&mut data, &mut frames, &mut flags, None, None)
                        .is_err()
                    {
                        break;
                    }
                    let silent = flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0;
                    let samples = frames as usize * self.channels as usize;
                    self.conv.resize(samples, 0.0);
                    if silent || data.is_null() {
                        self.conv.fill(0.0);
                    } else {
                        std::ptr::copy_nonoverlapping(data as *const f32, self.conv.as_mut_ptr(), samples);
                    }
                    sink(
                        &self.conv,
                        silent,
                        flags & AUDCLNT_BUFFERFLAGS_DATA_DISCONTINUITY.0 as u32 != 0,
                    );
                    let _ = self.capture.ReleaseBuffer(frames);
                    packet = match self.capture.GetNextPacketSize() {
                        Ok(n) => n,
                        Err(_) => break,
                    };
                }
            }
            let _ = self.client.Stop();
            if err.is_empty() {
                Ok(())
            } else {
                Err(err)
            }
        }
    }
}
