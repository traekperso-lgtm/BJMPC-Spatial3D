//! Interface C pour l'hôte Windows, le temps que toute la chaîne soit appelée depuis Rust.

use crate::devices::{list_endpoints, EndpointInfo};
use std::ffi::c_char;

const ID_CAP: usize = 128;
const NAME_CAP: usize = 128;

#[repr(C)]
pub struct S3dEndpoint {
    pub id: [u16; ID_CAP],
    pub name: [c_char; NAME_CAP],
    pub capture: u8,
    pub is_default: u8,
    pub headphones: u8,
    pub mix_channels: i32,
    pub mix_rate: i32,
    pub mix_mask: u32,
    pub physical_mask: u32,
    pub form_factor: i32,
}

fn copy_utf16(dst: &mut [u16], src: &str) {
    dst.fill(0);
    for (i, unit) in src.encode_utf16().take(dst.len() - 1).enumerate() {
        dst[i] = unit;
    }
}

fn copy_utf8(dst: &mut [c_char], src: &str) {
    dst.fill(0);
    let bytes = src.as_bytes();
    let n = bytes.len().min(dst.len() - 1);
    for i in 0..n {
        dst[i] = bytes[i] as c_char;
    }
}

fn write_endpoint(dst: &mut S3dEndpoint, src: &EndpointInfo) {
    copy_utf16(&mut dst.id, &src.id);
    copy_utf8(&mut dst.name, &src.name);
    dst.capture = src.capture as u8;
    dst.is_default = src.is_default as u8;
    dst.headphones = src.headphones as u8;
    dst.mix_channels = src.mix_channels;
    dst.mix_rate = src.mix_rate;
    dst.mix_mask = src.mix_mask;
    dst.physical_mask = src.physical_mask;
    dst.form_factor = src.form_factor;
}

/// Remplit `out` et renvoie le nombre d'entrées écrites, ou un code négatif.
#[no_mangle]
pub unsafe extern "C" fn s3d_wasapi_list(capture: u8, out: *mut S3dEndpoint, cap: u32) -> i32 {
    if out.is_null() || cap == 0 {
        return -1;
    }
    match list_endpoints(capture != 0) {
        Ok(list) => {
            let n = list.len().min(cap as usize);
            for i in 0..n {
                write_endpoint(&mut *out.add(i), &list[i]);
            }
            n as i32
        }
        Err(_) => -2,
    }
}
