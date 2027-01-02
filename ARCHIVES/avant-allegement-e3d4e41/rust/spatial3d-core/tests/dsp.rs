use spatial3d_core::engine::{Engine, EngineConfig, OutputKind};
use spatial3d_core::hrtf::{itd_us, HrtfTable};
use spatial3d_core::layout::layout_from_name;
use spatial3d_core::params::ObjectPose;
use spatial3d_core::simd::{fir_dot, fir_dot_scalar};
use spatial3d_core::vbap::{speaker_matrix, Panner};
use spatial3d_core::SpscRing;

fn noise(n: usize, seed: u32) -> Vec<f32> {
    let mut x = seed;
    (0..n)
        .map(|_| {
            x = x.wrapping_mul(1664525).wrapping_add(1013904223);
            ((x >> 8) as f32 / 16_777_216.0) - 0.5
        })
        .collect()
}

fn energy(x: &[f32]) -> f32 {
    x.iter().map(|v| v * v).sum()
}

fn finite(x: &[f32]) -> bool {
    x.iter().all(|v| v.is_finite())
}

fn render_pose(az: f32, el: f32, dist: f32, frames: usize, block: usize) -> Vec<f32> {
    let mut eng = Engine::new(EngineConfig {
        sample_rate: 48_000.0,
        input_channels: 1,
        output: OutputKind::Headphones,
        layout: None,
        max_block: 256,
        ambisonics: false,
    })
    .unwrap();
    eng.set_poses(&[ObjectPose {
        azimuth_deg: az,
        elevation_deg: el,
        distance_m: dist,
        gain: 1.0,
        mute: false,
    }]);
    let input = noise(frames, 1);
    let mut out = vec![0.0f32; frames * 2];
    let mut i = 0;
    while i < frames {
        let n = (frames - i).min(block);
        eng.process(&input[i..i + n], &mut out[i * 2..(i + n) * 2], n);
        i += n;
    }
    out
}

fn ild_db(stereo: &[f32]) -> f32 {
    let mut l = 0.0;
    let mut r = 0.0;
    for n in 0..stereo.len() / 2 {
        l += stereo[n * 2] * stereo[n * 2];
        r += stereo[n * 2 + 1] * stereo[n * 2 + 1];
    }
    10.0 * (l / r.max(1e-20)).log10()
}

fn itd_samples(stereo: &[f32]) -> i32 {
    let n = stereo.len() / 2;
    let mut best = 0;
    let mut best_c = f32::NEG_INFINITY;
    for lag in -40..=40 {
        let mut c = 0.0;
        for i in 80..n - 80 {
            let j = i as i32 + lag;
            if j >= 0 && (j as usize) < n {
                c += stereo[i * 2] * stereo[j as usize * 2 + 1];
            }
        }
        if c > best_c {
            best_c = c;
            best = lag;
        }
    }
    best
}

#[test]
fn kemar_loads_710() {
    let t = HrtfTable::kemar().unwrap();
    assert_eq!(t.count, 710);
    assert_eq!(t.taps, 512);
    let h = t.hrir(0.0, 0.0, 48_000.0);
    let mut d = 0.0;
    let mut e = 0.0;
    for i in 0..h.left.len() {
        d += (h.left[i] - h.right[i]).powi(2);
        e += h.left[i] * h.left[i];
    }
    assert!(d < e * 0.05, "face quasi symétrique");
    let side = t.hrir(90.0, 0.0, 48_000.0);
    let el: f32 = side.left.iter().map(|v| v * v).sum();
    let er: f32 = side.right.iter().map(|v| v * v).sum();
    assert!(el > er * 4.0, "ILD KEMAR 90°");
    let itd = itd_us(&side.left, &side.right, 48_000.0);
    assert!(itd > 400.0, "ITD 90° trop faible: {itd}");
}

#[test]
fn binaural_left_right_and_front() {
    let left = render_pose(90.0, 0.0, 1.5, 24_000, 64);
    let front = render_pose(0.0, 0.0, 1.5, 24_000, 64);
    let right = render_pose(-90.0, 0.0, 1.5, 24_000, 64);
    assert!(finite(&left) && finite(&front) && finite(&right));
    let ild_l = ild_db(&left);
    let ild_f = ild_db(&front);
    let ild_r = ild_db(&right);
    assert!(ild_l > 3.0, "gauche ILD {ild_l}");
    assert!(ild_r < -3.0, "droite ILD {ild_r}");
    assert!(ild_f.abs() < 1.5, "face ILD {ild_f}");
    assert!(itd_samples(&left) > 10, "ITD gauche");
    assert!(itd_samples(&right) < -10, "ITD droite");
}

#[test]
fn elevation_changes_spectrum() {
    let horiz = render_pose(0.0, 0.0, 1.5, 16_384, 64);
    let high = render_pose(0.0, 60.0, 1.5, 16_384, 64);
    // différence d’énergie relative : la hauteur n’est pas un simple pan
    let mut diff = 0.0;
    let mut e = 0.0;
    for i in 2000..horiz.len() {
        diff += (horiz[i] - high[i]).powi(2);
        e += horiz[i] * horiz[i];
    }
    assert!(diff > e * 0.02, "élévation inaudible dans le signal, ratio {}", diff / e);
}

#[test]
fn distance_near_louder_than_far() {
    let near = render_pose(30.0, 0.0, 0.6, 16_384, 64);
    let far = render_pose(30.0, 0.0, 6.0, 16_384, 64);
    let en = energy(&near[4000..]);
    let ef = energy(&far[4000..]);
    assert!(en > ef * 2.0, "distance: near {en} far {ef}");
}

#[test]
fn no_nans_sweep() {
    for az in (-180..180).step_by(30) {
        for el in [-30, 0, 45, 80] {
            let y = render_pose(az as f32, el as f32, 1.2, 2048, 64);
            assert!(finite(&y), "NaN az {az} el {el}");
            assert!(energy(&y) > 1e-6);
        }
    }
}

#[test]
fn block_size_invariance() {
    let a = render_pose(40.0, 20.0, 1.5, 8192, 32);
    let b = render_pose(40.0, 20.0, 1.5, 8192, 64);
    let c = render_pose(40.0, 20.0, 1.5, 8192, 128);
    let mut max_ab = 0.0f32;
    let mut max_ac = 0.0f32;
    for i in 0..a.len() {
        max_ab = max_ab.max((a[i] - b[i]).abs());
        max_ac = max_ac.max((a[i] - c[i]).abs());
    }
    assert!(max_ab < 1e-5, "32 vs 64: {max_ab}");
    assert!(max_ac < 1e-5, "32 vs 128: {max_ac}");
}

#[test]
fn simd_matches_scalar() {
    let h: Vec<f32> = (0..512).map(|i| ((i * 13) % 17) as f32 * 0.01 - 0.08).collect();
    let x: Vec<f32> = (0..512).map(|i| ((i * 7) % 11) as f32 * 0.02 - 0.1).collect();
    let a = fir_dot(&h, &x);
    let b = fir_dot_scalar(&h, &x);
    assert!((a - b).abs() < 1e-4, "SIMD {a} scalaire {b}");
}

#[test]
fn vbap_identity_and_heights() {
    let l = layout_from_name("7.1.4").unwrap();
    let p = Panner::new(&l);
    assert!(p.is_3d());
    let g = p.gains(0.0, 90.0);
    let top = ["TFL", "TFR", "TBL", "TBR"];
    let ids = [
        spatial3d_core::layout::ChannelId::Tfl,
        spatial3d_core::layout::ChannelId::Tfr,
        spatial3d_core::layout::ChannelId::Tbl,
        spatial3d_core::layout::ChannelId::Tbr,
    ];
    let mut pw = 0.0;
    for id in ids {
        let i = l.index_of(id).unwrap();
        pw += g[i] * g[i];
    }
    assert!(pw > 0.99, "zénith {pw} {top:?}");
    for az in (-180..180).step_by(15) {
        for el in (-60..=90).step_by(15) {
            let gg = p.gains(az as f32, el as f32);
            let mut pw = 0.0;
            for v in gg {
                assert!(v >= -1e-5 && v.is_finite());
                pw += v * v;
            }
            assert!((pw - 1.0).abs() < 1e-4, "puissance {pw} az {az} el {el}");
        }
    }
}

#[test]
fn vbap_51_identity() {
    let l = layout_from_name("5.1").unwrap();
    let mut sources = Vec::new();
    let mask = l.mask();
    for (i, sp) in l.speakers.iter().enumerate() {
        let mut w = vec![0.0; l.speakers.len()];
        w[i] = 1.0;
        sources.push((sp.az, sp.el, sp.lfe, w));
        let _ = mask;
    }
    let m = speaker_matrix(&sources, l.speakers.len(), &l);
    let c = l.speakers.len();
    for o in 0..c {
        for i in 0..c {
            let expect = if o == i { 1.0 } else { 0.0 };
            let g = m[o * c + i];
            assert!((g - expect).abs() < 1e-3, "5.1 {o},{i} = {g}");
        }
    }
}

#[test]
fn speaker_engine_finite() {
    let layout = layout_from_name("7.1.4").unwrap();
    let ch = layout.speakers.len();
    let mut eng = Engine::new(EngineConfig {
        sample_rate: 48_000.0,
        input_channels: 1,
        output: OutputKind::Speakers,
        layout: Some(layout),
        max_block: 128,
        ambisonics: false,
    })
    .unwrap();
    eng.set_poses(&[ObjectPose {
        azimuth_deg: 45.0,
        elevation_deg: 45.0,
        distance_m: 2.0,
        gain: 1.0,
        mute: false,
    }]);
    let input = noise(1024, 3);
    let mut out = vec![0.0; 1024 * ch];
    eng.process(&input, &mut out, 1024.min(128));
    // process 128 frames
    eng.process(&input[..128], &mut out[..128 * ch], 128);
    assert!(finite(&out[..128 * ch]));
}

#[test]
fn spsc_ring_order() {
    let r = SpscRing::new(64);
    let data: Vec<f32> = (0..32).map(|i| i as f32).collect();
    assert_eq!(r.push(&data, 2), 32);
    let mut out = vec![0.0; 32];
    assert_eq!(r.pop(&mut out), 32);
    assert_eq!(out, data);
}

#[test]
fn foa_left_louder_on_left() {
    let mut eng = Engine::new(EngineConfig {
        sample_rate: 48_000.0,
        input_channels: 4,
        output: OutputKind::Headphones,
        layout: None,
        max_block: 64,
        ambisonics: true,
    })
    .unwrap();
    // onde plane AmbiX depuis la gauche : W=1, Y=1, Z=0, X=0
    let frames = 12_000;
    let mut input = vec![0.0f32; frames * 4];
    let nse = noise(frames, 9);
    for i in 0..frames {
        input[i * 4] = nse[i];
        input[i * 4 + 1] = nse[i];
    }
    let mut out = vec![0.0f32; frames * 2];
    let mut f = 0;
    while f < frames {
        let n = (frames - f).min(64);
        eng.process(&input[f * 4..(f + n) * 4], &mut out[f * 2..(f + n) * 2], n);
        f += n;
    }
    assert!(finite(&out));
    let ild = ild_db(&out);
    assert!(ild > 2.0, "FOA gauche ILD {ild}");
}

#[test]
fn mailbox_lock_free_roundtrip() {
    let m = spatial3d_core::ParamMailbox::new();
    let mut p = spatial3d_core::EngineParams::default();
    p.object_count = 1;
    p.objects[0].azimuth_deg = 33.0;
    p.master_gain = 0.5;
    m.publish(&p);
    let q = m.load();
    assert_eq!(q.object_count, 1);
    assert!((q.objects[0].azimuth_deg - 33.0).abs() < 1e-6);
    assert!((q.master_gain - 0.5).abs() < 1e-6);
}
