//! Synchronise le volume de CABLE Input avec la vraie sortie.

use crate::com::{open_device, ComGuard, Event};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use windows::core::implement;
use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
use windows::Win32::Media::Audio::Endpoints::{
    IAudioEndpointVolume, IAudioEndpointVolumeCallback,
};
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolumeCallback_Impl;
use windows::Win32::Media::Audio::{
    ENDPOINT_HARDWARE_SUPPORT_VOLUME, IMMDevice,
};
use windows::Win32::System::Com::CLSCTX_ALL;
use windows::Win32::System::Threading::{SetEvent, WaitForMultipleObjects};

const CONTEXT: windows::core::GUID = windows::core::GUID::from_u128(0x5D3A1C77_2B6E_4F1A_9C31_7E450A52D310);

#[implement(IAudioEndpointVolumeCallback)]
struct Callback {
    event: HANDLE,
}

impl IAudioEndpointVolumeCallback_Impl for Callback_Impl {
    fn OnNotify(
        &self,
        notify: *mut windows::Win32::Media::Audio::AUDIO_VOLUME_NOTIFICATION_DATA,
    ) -> windows::core::Result<()> {
        let ours = if notify.is_null() {
            false
        } else {
            unsafe { std::ptr::addr_of!((*notify).guidEventContext).read_unaligned() == CONTEXT }
        };
        if !ours {
            unsafe {
                let _ = SetEvent(self.event);
            }
        }
        Ok(())
    }
}

struct Shared {
    stop: AtomicBool,
    exclusive: AtomicBool,
    hw_volume: AtomicBool,
    muted: AtomicBool,
    db_bits: AtomicU32,
    pct_bits: AtomicU32,
    wake: Event,
}

impl Shared {
    fn db(&self) -> f32 {
        f32::from_bits(self.db_bits.load(Ordering::Relaxed))
    }
    fn pct(&self) -> f32 {
        f32::from_bits(self.pct_bits.load(Ordering::Relaxed))
    }
}

pub struct VolumeWatch {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

impl VolumeWatch {
    pub fn new() -> Result<Self, String> {
        Ok(Self {
            shared: Arc::new(Shared {
                stop: AtomicBool::new(false),
                exclusive: AtomicBool::new(false),
                hw_volume: AtomicBool::new(true),
                muted: AtomicBool::new(false),
                db_bits: AtomicU32::new(0.0f32.to_bits()),
                pct_bits: AtomicU32::new(100.0f32.to_bits()),
                wake: Event::auto()?,
            }),
            thread: None,
        })
    }

    pub fn set_exclusive(&self, on: bool) {
        self.shared.exclusive.store(on, Ordering::Relaxed);
    }

    pub fn digital(&self) -> bool {
        self.shared.exclusive.load(Ordering::Relaxed) && !self.shared.hw_volume.load(Ordering::Relaxed)
    }

    pub fn muted(&self) -> bool {
        self.shared.muted.load(Ordering::Relaxed)
    }

    pub fn level_db(&self) -> f32 {
        self.shared.db()
    }

    pub fn level_percent(&self) -> f32 {
        self.shared.pct()
    }

    pub fn gain(&self) -> f32 {
        if !self.digital() {
            return 1.0;
        }
        if self.muted() {
            return 0.0;
        }
        10f32.powf(self.level_db().min(0.0) / 20.0)
    }

    pub fn start(&mut self, cable_id: &str, output_id: &str) -> Result<(), String> {
        self.stop();
        self.shared.stop.store(false, Ordering::Relaxed);
        let cable_event = Event::auto()?;
        let output_event = Event::auto()?;
        let shared = self.shared.clone();
        let cable = cable_id.to_string();
        let output = output_id.to_string();
        let (ready_tx, ready_rx) = std::sync::mpsc::channel();
        let thread = std::thread::spawn(move || {
            let cable_handle = cable_event.0;
            let output_handle = output_event.0;
            let _keep_cable = cable_event;
            let _keep_output = output_event;
            let _com = ComGuard::new();
            let opened = unsafe { open_volumes(&cable, &output) };
            let (cable_vol, output_vol) = match opened {
                Ok(pair) => pair,
                Err(err) => {
                    let _ = ready_tx.send(Err(err));
                    return;
                }
            };
            unsafe {
                if let Ok(hw) = output_vol.QueryHardwareSupport() {
                    shared
                        .hw_volume
                        .store(hw & ENDPOINT_HARDWARE_SUPPORT_VOLUME != 0, Ordering::Relaxed);
                }
            }
            let cable_cb: IAudioEndpointVolumeCallback = Callback { event: cable_handle }.into();
            let output_cb: IAudioEndpointVolumeCallback = Callback { event: output_handle }.into();
            let registered_cable = unsafe { cable_vol.RegisterControlChangeNotify(&cable_cb).is_ok() };
            let registered_output = unsafe { output_vol.RegisterControlChangeNotify(&output_cb).is_ok() };
            unsafe {
                copy_volume(&output_vol, &cable_vol);
                read_output(&output_vol, &shared);
            }
            let _ = ready_tx.send(Ok(()));
            let handles = [cable_handle, output_handle, shared.wake.0];
            while !shared.stop.load(Ordering::Relaxed) {
                let wait = unsafe { WaitForMultipleObjects(&handles, false, 2000) };
                if shared.stop.load(Ordering::Relaxed) {
                    break;
                }
                unsafe {
                    if wait == WAIT_OBJECT_0 {
                        copy_volume(&cable_vol, &output_vol);
                    } else if wait.0 == WAIT_OBJECT_0.0 + 1 {
                        copy_volume(&output_vol, &cable_vol);
                    }
                    read_output(&output_vol, &shared);
                }
            }
            unsafe {
                if registered_cable {
                    let _ = cable_vol.UnregisterControlChangeNotify(&cable_cb);
                }
                if registered_output {
                    let _ = output_vol.UnregisterControlChangeNotify(&output_cb);
                }
            }
        });
        match ready_rx.recv() {
            Ok(Ok(())) => {
                self.thread = Some(thread);
                Ok(())
            }
            Ok(Err(err)) => {
                let _ = thread.join();
                Err(err)
            }
            Err(_) => {
                let _ = thread.join();
                Err("Volume Windows inaccessible".into())
            }
        }
    }

    pub fn stop(&mut self) {
        if let Some(thread) = self.thread.take() {
            self.shared.stop.store(true, Ordering::Relaxed);
            unsafe {
                let _ = SetEvent(self.shared.wake.0);
            }
            let _ = thread.join();
        }
        self.shared.muted.store(false, Ordering::Relaxed);
        self.shared.db_bits.store(0.0f32.to_bits(), Ordering::Relaxed);
        self.shared.pct_bits.store(100.0f32.to_bits(), Ordering::Relaxed);
        self.shared.exclusive.store(false, Ordering::Relaxed);
        self.shared.hw_volume.store(true, Ordering::Relaxed);
    }
}

impl Drop for VolumeWatch {
    fn drop(&mut self) {
        self.stop();
    }
}

unsafe fn open_volumes(cable: &str, output: &str) -> Result<(IAudioEndpointVolume, IAudioEndpointVolume), String> {
    let cable_dev: IMMDevice = open_device(cable, false).map_err(|e| crate::com::hr_text("Volume Windows inaccessible", e))?;
    let cable_vol = cable_dev
        .Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None)
        .map_err(|e| crate::com::hr_text("Volume Windows inaccessible", e))?;
    let output_dev = open_device(output, false).map_err(|e| crate::com::hr_text("Volume Windows inaccessible", e))?;
    let output_vol = output_dev
        .Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None)
        .map_err(|e| crate::com::hr_text("Volume Windows inaccessible", e))?;
    Ok((cable_vol, output_vol))
}

unsafe fn read_output(volume: &IAudioEndpointVolume, shared: &Shared) {
    let muted = volume.GetMute().map(|m| m.as_bool()).unwrap_or(false);
    let scalar = volume.GetMasterVolumeLevelScalar().unwrap_or(1.0);
    let mut db = volume.GetMasterVolumeLevel().unwrap_or_else(|_| 20.0 * scalar.max(1e-5).powi(2).log10());
    if scalar <= 0.0001 {
        db = -120.0;
    }
    shared.muted.store(muted, Ordering::Relaxed);
    shared.db_bits.store(db.to_bits(), Ordering::Relaxed);
    shared.pct_bits.store((scalar * 100.0).to_bits(), Ordering::Relaxed);
}

unsafe fn copy_volume(from: &IAudioEndpointVolume, to: &IAudioEndpointVolume) {
    let Ok(mute) = from.GetMute() else { return };
    let Ok(scalar) = from.GetMasterVolumeLevelScalar() else { return };
    let other_mute = to.GetMute().unwrap_or(windows::Win32::Foundation::BOOL(0));
    let other = to.GetMasterVolumeLevelScalar().unwrap_or(-1.0);
    if (other - scalar).abs() > 0.002 {
        let _ = to.SetMasterVolumeLevelScalar(scalar, &CONTEXT);
    }
    if other_mute.as_bool() != mute.as_bool() {
        let _ = to.SetMute(mute.as_bool(), &CONTEXT);
    }
}
