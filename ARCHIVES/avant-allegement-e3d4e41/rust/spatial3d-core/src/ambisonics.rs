//! Ambisonique AmbiX ACN/SN3D, ordres 1 et 2, décodage vers 12 directions.

use crate::params::MAX_OBJECTS;

#[derive(Clone, Debug)]
pub struct VirtualDecode {
    pub az: f32,
    pub el: f32,
    pub weights: Vec<f32>,
}

pub fn ambisonic_order(channels: usize) -> Option<usize> {
    for o in 1..=7 {
        if (o + 1) * (o + 1) == channels {
            return Some(o);
        }
    }
    None
}

fn sh_sn3d(az: f32, el: f32) -> [f32; 9] {
    let a = az.to_radians();
    let e = el.to_radians();
    let ce = e.cos();
    let se = e.sin();
    let s3 = 3.0f32.sqrt() / 2.0;
    [
        1.0,
        a.sin() * ce,
        se,
        a.cos() * ce,
        s3 * (2.0 * a).sin() * ce * ce,
        s3 * a.sin() * (2.0 * e).sin(),
        0.5 * (3.0 * se * se - 1.0),
        s3 * a.cos() * (2.0 * e).sin(),
        s3 * (2.0 * a).cos() * ce * ce,
    ]
}

pub fn decode_directions(in_ch: usize, order: usize) -> Vec<VirtualDecode> {
    let order = order.clamp(1, 2);
    let nsh = (order + 1) * (order + 1);
    let phi = (1.0 + 5.0f32.sqrt()) / 2.0;
    let raw = [
        [0.0, 1.0, phi],
        [0.0, -1.0, phi],
        [0.0, 1.0, -phi],
        [0.0, -1.0, -phi],
        [1.0, phi, 0.0],
        [-1.0, phi, 0.0],
        [1.0, -phi, 0.0],
        [-1.0, -phi, 0.0],
        [phi, 0.0, 1.0],
        [-phi, 0.0, 1.0],
        [phi, 0.0, -1.0],
        [-phi, 0.0, -1.0],
    ];
    let re = (137.9 / (order as f32 + 1.51)).to_radians().cos();
    let gw = [1.0, re, if order >= 2 { 0.5 * (3.0 * re * re - 1.0) } else { 0.0 }];
    let ord_of = [0usize, 1, 1, 1, 2, 2, 2, 2, 2];
    let kdir = 12.0f32;
    let mut v = Vec::new();
    for k in 0..12 {
        let x = raw[k][0];
        let y = raw[k][1];
        let z = raw[k][2];
        let r = (x * x + y * y + z * z).sqrt();
        let az = y.atan2(x).to_degrees();
        let el = (z / r).asin().to_degrees();
        let sh = sh_sn3d(az, el);
        let mut w = vec![0.0f32; in_ch];
        for c in 0..nsh.min(in_ch) {
            let n = ord_of[c];
            w[c] = (2 * n + 1) as f32 * gw[n] * sh[c] / kdir;
        }
        v.push(VirtualDecode {
            az,
            el,
            weights: w,
        });
    }
    let b = sh_sn3d(0.0, 0.0);
    let mut e = 0.0;
    for s in &v {
        let mut p = 0.0;
        for c in 0..nsh.min(in_ch) {
            p += s.weights[c] * b[c];
        }
        e += p * p;
    }
    if e > 1e-12 {
        let k = 1.0 / e.sqrt();
        for s in &mut v {
            for w in &mut s.weights {
                *w *= k;
            }
        }
    }
    let _ = MAX_OBJECTS;
    v
}
