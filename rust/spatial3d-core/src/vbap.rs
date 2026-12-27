//! VBAP 2D/3D (Pulkki). Gains à puissance constante.

use crate::layout::Layout;
use crate::math::{dir_vec, wrap_deg, Vec3};

struct Pair {
    a: usize,
    b: usize,
    inv: [f32; 4],
}

struct Tri {
    v: [usize; 3],
    inv: [f32; 9],
}

pub struct Panner {
    out_count: usize,
    is_3d: bool,
    surround: bool,
    map: Vec<i32>,
    pos: Vec<Vec3>,
    az: Vec<f32>,
    pairs: Vec<Pair>,
    tris: Vec<Tri>,
    imag_neighbors: Vec<Vec<usize>>,
}

impl Panner {
    pub fn new(out: &Layout) -> Self {
        let out_count = out.speakers.len();
        let mut real = Vec::new();
        for i in 0..out_count {
            if !out.speakers[i].lfe {
                real.push(i);
            }
        }
        let mut p = Self {
            out_count,
            is_3d: false,
            surround: true,
            map: Vec::new(),
            pos: Vec::new(),
            az: Vec::new(),
            pairs: Vec::new(),
            tris: Vec::new(),
            imag_neighbors: Vec::new(),
        };
        if real.is_empty() {
            return p;
        }
        for &i in &real {
            if out.speakers[i].el.abs() > 5.0 {
                p.is_3d = true;
            }
        }
        if real.len() < 3 {
            p.is_3d = false;
        }
        if !p.is_3d {
            real.sort_by(|&a, &b| {
                wrap_deg(out.speakers[a].az)
                    .partial_cmp(&wrap_deg(out.speakers[b].az))
                    .unwrap()
            });
            for &i in &real {
                p.map.push(i as i32);
                p.az.push(wrap_deg(out.speakers[i].az));
                p.pos.push(dir_vec(out.speakers[i].az, 0.0));
            }
            let n = p.map.len();
            p.surround = n >= 3;
            for i in 0..n {
                if n < 2 {
                    break;
                }
                let j = (i + 1) % n;
                let mut gap = p.az[j] - p.az[i];
                if gap <= 0.0 {
                    gap += 360.0;
                }
                if gap >= 179.9 {
                    p.surround = false;
                    continue;
                }
                let a = p.pos[i];
                let b = p.pos[j];
                let det = a.x * b.y - a.y * b.x;
                if det.abs() < 1e-9 {
                    continue;
                }
                p.pairs.push(Pair {
                    a: i,
                    b: j,
                    inv: [b.y / det, -a.y / det, -b.x / det, a.x / det],
                });
            }
            return p;
        }
        let mut min_el = 90.0f32;
        let mut max_el = -90.0f32;
        for &i in &real {
            p.map.push(i as i32);
            p.pos.push(dir_vec(out.speakers[i].az, out.speakers[i].el));
            min_el = min_el.min(out.speakers[i].el);
            max_el = max_el.max(out.speakers[i].el);
        }
        if min_el > -10.0 {
            p.map.push(-1);
            p.pos.push(Vec3::new(0.0, 0.0, -1.0));
        }
        if max_el < 10.0 {
            p.map.push(-1);
            p.pos.push(Vec3::new(0.0, 0.0, 1.0));
        }
        let n = p.pos.len();
        for i in 0..n {
            for j in (i + 1)..n {
                for k in (j + 1)..n {
                    let nrm = p.pos[j]
                        .cross_sub(p.pos[i], p.pos[k]);
                    if nrm.dot(nrm) < 1e-12 {
                        continue;
                    }
                    let d = nrm.dot(p.pos[i]);
                    if d.abs() < 1e-6 {
                        continue;
                    }
                    let mut pos = false;
                    let mut neg = false;
                    for m in 0..n {
                        if m == i || m == j || m == k {
                            continue;
                        }
                        let s = nrm.dot(p.pos[m]) - d;
                        if s > 1e-9 {
                            pos = true;
                        } else if s < -1e-9 {
                            neg = true;
                        }
                    }
                    if pos && neg {
                        continue;
                    }
                    let m9 = [
                        p.pos[i].x, p.pos[i].y, p.pos[i].z, p.pos[j].x, p.pos[j].y, p.pos[j].z,
                        p.pos[k].x, p.pos[k].y, p.pos[k].z,
                    ];
                    if let Some(inv) = invert3(&m9) {
                        p.tris.push(Tri {
                            v: [i, j, k],
                            inv,
                        });
                    }
                }
            }
        }
        p.imag_neighbors = vec![Vec::new(); n];
        for v in 0..n {
            if p.map[v] >= 0 {
                continue;
            }
            let mut nb = Vec::new();
            for t in &p.tris {
                if t.v[0] != v && t.v[1] != v && t.v[2] != v {
                    continue;
                }
                for &u in &t.v {
                    if u != v && p.map[u] >= 0 && !nb.contains(&u) {
                        nb.push(u);
                    }
                }
            }
            p.imag_neighbors[v] = nb;
        }
        p
    }

    pub fn is_3d(&self) -> bool {
        self.is_3d
    }

    pub fn gains(&self, az: f32, el: f32) -> Vec<f32> {
        let mut out = vec![0.0f32; self.out_count];
        let mut tmp = vec![0.0f32; self.pos.len().max(1)];
        self.gains_into(az, el, &mut out, &mut tmp);
        out
    }

    /// Écrit les gains dans `out` (longueur = nombre d’enceintes). `tmp` doit pouvoir
    /// contenir les points internes du panner. Aucune allocation.
    pub fn gains_into(&self, az: f32, el: f32, out: &mut [f32], tmp: &mut [f32]) {
        let n = self.pos.len();
        if tmp.len() < n || out.len() < self.out_count {
            return;
        }
        self.point_gains_into(dir_vec(az, el), &mut tmp[..n]);
        self.finalize_into(&mut tmp[..n], &mut out[..self.out_count]);
    }

    pub fn point_count(&self) -> usize {
        self.pos.len()
    }

    fn gains2d(&self, az: f32, g: &mut [f32]) -> bool {
        let p = dir_vec(az, 0.0);
        for pr in &self.pairs {
            let g0 = p.x * pr.inv[0] + p.y * pr.inv[2];
            let g1 = p.x * pr.inv[1] + p.y * pr.inv[3];
            if g0 >= -1e-6 && g1 >= -1e-6 {
                g[pr.a] += g0.max(0.0);
                g[pr.b] += g1.max(0.0);
                return true;
            }
        }
        false
    }

    fn point_gains_into(&self, p_in: Vec3, g: &mut [f32]) {
        g.fill(0.0);
        if self.pos.is_empty() {
            return;
        }
        if self.pos.len() == 1 {
            g[0] = 1.0;
            return;
        }
        if !self.is_3d {
            let horiz = (p_in.x * p_in.x + p_in.y * p_in.y).sqrt();
            if horiz < 1e-3 {
                g.fill(1.0);
                return;
            }
            let mut az = p_in.y.atan2(p_in.x).to_degrees();
            if self.gains2d(az, g) {
                return;
            }
            if !self.surround {
                if az.abs() > 90.0 {
                    az = if az > 0.0 { 180.0 - az } else { -180.0 - az };
                }
                if self.gains2d(az, g) {
                    return;
                }
                let mut best = 0;
                let mut bd = 1e9f32;
                for i in 0..self.az.len() {
                    let d = wrap_deg(az - self.az[i]).abs();
                    if d < bd {
                        bd = d;
                        best = i;
                    }
                }
                g[best] = 1.0;
            }
            return;
        }
        let p = p_in.norm();
        let mut best = None;
        let mut best_min = -1e9f32;
        let mut bg = [0.0f32; 3];
        for (ti, tr) in self.tris.iter().enumerate() {
            let mut gg = [0.0f32; 3];
            for c in 0..3 {
                gg[c] = p.x * tr.inv[c] + p.y * tr.inv[3 + c] + p.z * tr.inv[6 + c];
            }
            let mn = gg[0].min(gg[1]).min(gg[2]);
            if mn > best_min {
                best_min = mn;
                best = Some(ti);
                bg = gg;
            }
            if mn >= -1e-6 {
                break;
            }
        }
        if let Some(ti) = best {
            for c in 0..3 {
                g[self.tris[ti].v[c]] += bg[c].max(0.0);
            }
        }
    }

    fn finalize_into(&self, g: &mut [f32], out: &mut [f32]) {
        for p in 0..g.len() {
            if self.map.get(p).copied().unwrap_or(-1) >= 0 || g[p] <= 0.0 {
                continue;
            }
            let nb = &self.imag_neighbors[p];
            if !nb.is_empty() {
                let s = 1.0 / (nb.len() as f32).sqrt();
                for &v in nb {
                    g[v] += g[p] * s;
                }
            }
            g[p] = 0.0;
        }
        out.fill(0.0);
        let mut pw = 0.0;
        for p in 0..g.len() {
            if p < self.map.len() && self.map[p] >= 0 {
                out[self.map[p] as usize] += g[p];
            }
        }
        for v in out.iter() {
            pw += v * v;
        }
        if pw > 1e-12 {
            let k = 1.0 / pw.sqrt();
            for v in out.iter_mut() {
                *v *= k;
            }
        }
    }
}

trait CrossSub {
    fn cross_sub(self, i: Vec3, k: Vec3) -> Vec3;
}

impl CrossSub for Vec3 {
    fn cross_sub(self, i: Vec3, k: Vec3) -> Vec3 {
        let a = Vec3::new(self.x - i.x, self.y - i.y, self.z - i.z);
        let b = Vec3::new(k.x - i.x, k.y - i.y, k.z - i.z);
        a.cross(b)
    }
}

fn invert3(m: &[f32; 9]) -> Option<[f32; 9]> {
    let det = m[0] * (m[4] * m[8] - m[5] * m[7]) - m[1] * (m[3] * m[8] - m[5] * m[6])
        + m[2] * (m[3] * m[7] - m[4] * m[6]);
    if det.abs() < 1e-9 {
        return None;
    }
    let id = 1.0 / det;
    Some([
        (m[4] * m[8] - m[5] * m[7]) * id,
        (m[2] * m[7] - m[1] * m[8]) * id,
        (m[1] * m[5] - m[2] * m[4]) * id,
        (m[5] * m[6] - m[3] * m[8]) * id,
        (m[0] * m[8] - m[2] * m[6]) * id,
        (m[2] * m[3] - m[0] * m[5]) * id,
        (m[3] * m[7] - m[4] * m[6]) * id,
        (m[1] * m[6] - m[0] * m[7]) * id,
        (m[0] * m[4] - m[1] * m[3]) * id,
    ])
}

pub fn speaker_matrix(sources: &[(f32, f32, bool, Vec<f32>)], in_ch: usize, out: &Layout) -> Vec<f32> {
    let o = out.speakers.len();
    let mut m = vec![0.0f32; o * in_ch];
    let panner = Panner::new(out);
    let lfe_out = out.speakers.iter().position(|s| s.lfe);
    let fl = out.index_of(crate::layout::ChannelId::Fl);
    let fr = out.index_of(crate::layout::ChannelId::Fr);
    let fc = out.index_of(crate::layout::ChannelId::Fc);
    for (az, el, lfe, w) in sources {
        let mut g = vec![0.0f32; o];
        if *lfe {
            if let Some(i) = lfe_out {
                g[i] = 1.0;
            } else if let (Some(l), Some(r)) = (fl, fr) {
                g[l] = 0.5;
                g[r] = 0.5;
            } else if let Some(c) = fc {
                g[c] = 0.5 * 2.0f32.sqrt();
            }
        } else {
            g = panner.gains(*az, *el);
        }
        for oi in 0..o {
            for i in 0..in_ch.min(w.len()) {
                m[oi * in_ch + i] += g[oi] * w[i];
            }
        }
    }
    m
}
