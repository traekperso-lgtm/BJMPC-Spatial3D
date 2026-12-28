//! Priorité du processus et exclusion de l'économie d'énergie.

use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::System::Threading::{GetCurrentProcess, SetPriorityClass, ABOVE_NORMAL_PRIORITY_CLASS};

#[repr(C)]
struct PowerThrottling {
    version: u32,
    control: u32,
    state: u32,
}

type SetInfo = unsafe extern "system" fn(
    windows::Win32::Foundation::HANDLE,
    i32,
    *mut core::ffi::c_void,
    u32,
) -> i32;

pub fn prepare() {
    unsafe {
        let _ = SetPriorityClass(GetCurrentProcess(), ABOVE_NORMAL_PRIORITY_CLASS);
        let Ok(kernel) = GetModuleHandleW(windows::core::w!("kernel32.dll")) else {
            return;
        };
        let Some(proc) = GetProcAddress(kernel, windows::core::s!("SetProcessInformation")) else {
            return;
        };
        let set: SetInfo = std::mem::transmute(proc);
        let mut info = PowerThrottling {
            version: 1,
            control: 0x1 | 0x4,
            state: 0,
        };
        let _ = set(
            GetCurrentProcess(),
            4,
            &mut info as *mut _ as *mut core::ffi::c_void,
            std::mem::size_of::<PowerThrottling>() as u32,
        );
    }
}
