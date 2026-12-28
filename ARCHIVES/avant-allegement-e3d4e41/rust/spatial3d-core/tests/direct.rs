use spatial3d_core::decode::{
    decode_wav, encode_wav_native, wrap_wav, NativeAudio, SampleFormat,
};
use spatial3d_core::direct::{restore_wav, spatialize, DirectOptions, DirectSink};
use spatial3d_core::layout::{layout_from_name, layout_from_speakers, ChannelId};
use spatial3d_core::params::ObjectPose;

fn i16_bytes(samples: &[i16]) -> Vec<u8> {
    let mut b = Vec::with_capacity(samples.len() * 2);
    for s in samples {
        b.extend_from_slice(&s.to_le_bytes());
    }
    b
}

fn f32_bytes(samples: &[f32]) -> Vec<u8> {
    let mut b = Vec::with_capacity(samples.len() * 4);
    for s in samples {
        b.extend_from_slice(&s.to_le_bytes());
    }
    b
}

fn noise_i16(n: usize, seed: u32) -> Vec<i16> {
    let mut x = seed;
    (0..n)
        .map(|_| {
            x = x.wrapping_mul(1664525).wrapping_add(1013904223);
            ((x >> 16) as i16).wrapping_shr(1)
        })
        .collect()
}

fn energy(x: &[f32]) -> f32 {
    x.iter().map(|v| v * v).sum()
}

fn channel_energy(interleaved: &[f32], ch: usize, c: usize) -> f32 {
    interleaved.iter().skip(c).step_by(ch).map(|v| v * v).sum()
}

#[test]
fn known_i16_buffer_survives_direct_restore() {
    let known: Vec<i16> = vec![0, 1, -1, 32767, -32768, 1234, -4321, 42];
    let wav = wrap_wav(1, 48_000, SampleFormat::I16, &i16_bytes(&known), 0);
    let restored = restore_wav(&wav).unwrap();
    assert_eq!(restored.format, SampleFormat::I16);
    assert_eq!(restored.sample_rate, 48_000);
    assert_eq!(restored.channels, 1);
    assert_eq!(restored.frames, known.len());
    for (i, expect) in known.iter().enumerate() {
        assert_eq!(restored.sample_i32(i).unwrap(), *expect as i32, "échantillon {i}");
    }
    let again = decode_wav(&encode_wav_native(&restored)).unwrap();
    assert_eq!(again.data, restored.data);
    assert_eq!(again.data, i16_bytes(&known));
}

#[test]
fn known_f32_bits_survive() {
    let known = [0.0f32, 0.5, -0.25, 1.0, -1.0, f32::from_bits(0x3eaaaaab)];
    let wav = wrap_wav(2, 44_100, SampleFormat::F32, &f32_bytes(&known), 0);
    let restored = restore_wav(&wav).unwrap();
    assert_eq!(restored.sample_rate, 44_100);
    assert_eq!(restored.channels, 2);
    for (i, expect) in known.iter().enumerate() {
        let got = restored.sample_f32(i).unwrap();
        assert_eq!(got.to_bits(), expect.to_bits(), "f32 bit {i}");
    }
}

#[test]
fn pcm_widths_and_extensible_mask() {
    let u8s = [0u8, 128, 255, 64];
    let wav = wrap_wav(1, 48_000, SampleFormat::U8, &u8s, 0);
    let a = restore_wav(&wav).unwrap();
    assert_eq!(a.sample_i32(0).unwrap(), 0);
    assert_eq!(a.sample_i32(1).unwrap(), 128);
    assert!((a.sample_f32(1).unwrap()).abs() < 1e-7);

    let mut i24 = Vec::new();
    for v in [0i32, 1, -1, 8_388_607, -8_388_608] {
        i24.push((v & 0xFF) as u8);
        i24.push(((v >> 8) & 0xFF) as u8);
        i24.push(((v >> 16) & 0xFF) as u8);
    }
    let wav = wrap_wav(1, 48_000, SampleFormat::I24, &i24, 0);
    let a = restore_wav(&wav).unwrap();
    assert_eq!(a.sample_i32(3).unwrap(), 8_388_607);
    assert_eq!(a.sample_i32(4).unwrap(), -8_388_608);

    let i32s: Vec<u8> = [0i32, 2_147_483_647, -2_147_483_648]
        .iter()
        .flat_map(|v| v.to_le_bytes())
        .collect();
    let wav = wrap_wav(1, 96_000, SampleFormat::I32, &i32s, 0);
    let a = restore_wav(&wav).unwrap();
    assert_eq!(a.sample_rate, 96_000);
    assert_eq!(a.sample_i32(1).unwrap(), 2_147_483_647);

    let mut f64b = Vec::new();
    for v in [0.125f64, -0.5, 1.0] {
        f64b.extend_from_slice(&v.to_le_bytes());
    }
    let wav = wrap_wav(1, 48_000, SampleFormat::F64, &f64b, 0);
    let a = restore_wav(&wav).unwrap();
    assert_eq!(a.f64_at(1).unwrap(), -0.5);

    // 5.1 extensible, masque FL FR FC LFE SL SR = 0x60F
    let frames = 4;
    let ch = 6;
    let pcm = vec![0i16; frames * ch];
    let wav = wrap_wav(ch as u16, 48_000, SampleFormat::I16, &i16_bytes(&pcm), 0x60F);
    let a = restore_wav(&wav).unwrap();
    assert_eq!(a.channel_mask, 0x60F);
    assert_eq!(a.channels, 6);
}

#[test]
fn rejects_compressed_and_keeps_native_rate_through_spatial() {
    // tag 2 = ADPCM Microsoft
    let mut bogus = wrap_wav(1, 48_000, SampleFormat::I16, &i16_bytes(&[0, 1]), 0);
    bogus[20] = 2;
    bogus[21] = 0;
    assert!(restore_wav(&bogus).is_err());

    let pcm = noise_i16(800, 7);
    let wav = wrap_wav(1, 44_100, SampleFormat::I16, &i16_bytes(&pcm), 0);
    let src = restore_wav(&wav).unwrap();
    let mut opt = DirectOptions::headphones();
    opt.limiter = false;
    opt.poses = Some(vec![ObjectPose {
        azimuth_deg: 0.0,
        elevation_deg: 0.0,
        distance_m: 1.5,
        gain: 1.0,
        mute: false,
    }]);
    let out = spatialize(&src, &opt).unwrap();
    assert_eq!(out.sample_rate, 44_100, "la fréquence native doit être conservée");
    assert_eq!(out.channels, 2);
    assert_eq!(out.samples.len(), src.frames * 2);
}

fn render_mono(az: f32, el: f32, dist: f32, sink: DirectSink, frames: usize) -> (NativeAudio, Vec<f32>, usize) {
    let pcm = noise_i16(frames, 11);
    let wav = wrap_wav(1, 48_000, SampleFormat::I16, &i16_bytes(&pcm), 0);
    let src = restore_wav(&wav).unwrap();
    let ch = sink.channels();
    let opt = DirectOptions {
        sink,
        poses: Some(vec![ObjectPose {
            azimuth_deg: az,
            elevation_deg: el,
            distance_m: dist,
            gain: 1.0,
            mute: false,
        }]),
        ambisonics: false,
        limiter: false,
        block: 64,
    };
    let out = spatialize(&src, &opt).unwrap();
    (src, out.samples, ch)
}

#[test]
fn headphones_azimuth_elevation_distance() {
    let (_, left, _) = render_mono(90.0, 0.0, 1.5, DirectSink::Headphones, 16_384);
    let (_, right, _) = render_mono(-90.0, 0.0, 1.5, DirectSink::Headphones, 16_384);
    let (_, front, _) = render_mono(0.0, 0.0, 1.5, DirectSink::Headphones, 16_384);
    let el = channel_energy(&left, 2, 0);
    let er = channel_energy(&left, 2, 1);
    assert!(el > er * 2.0, "casque gauche ILD");
    let el = channel_energy(&right, 2, 0);
    let er = channel_energy(&right, 2, 1);
    assert!(er > el * 2.0, "casque droite ILD");
    let fl = channel_energy(&front, 2, 0);
    let fr = channel_energy(&front, 2, 1);
    let ratio = (fl / fr.max(1e-12)).max(fr / fl.max(1e-12));
    assert!(ratio < 1.4, "casque face {ratio}");

    let (_, horiz, _) = render_mono(0.0, 0.0, 1.5, DirectSink::Headphones, 12_000);
    let (_, high, _) = render_mono(0.0, 60.0, 1.5, DirectSink::Headphones, 12_000);
    let mut diff = 0.0;
    let mut e = 0.0;
    for i in 2000..horiz.len() {
        diff += (horiz[i] - high[i]).powi(2);
        e += horiz[i] * horiz[i];
    }
    assert!(diff > e * 0.02, "hauteur casque ratio {}", diff / e);

    let (_, near, _) = render_mono(30.0, 0.0, 0.6, DirectSink::Headphones, 12_000);
    let (_, far, _) = render_mono(30.0, 0.0, 6.0, DirectSink::Headphones, 12_000);
    assert!(energy(&near[4000..]) > energy(&far[4000..]) * 2.0);
}

#[test]
fn stereo_layout_left_and_right() {
    let sink = DirectSink::from_name("stereo").unwrap();
    assert_eq!(sink.channels(), 2);
    let (_, left, ch) = render_mono(30.0, 0.0, 2.5, sink.clone(), 4096);
    let (_, right, _) = render_mono(-30.0, 0.0, 2.5, sink, 4096);
    assert_eq!(ch, 2);
    let l_fl = channel_energy(&left, 2, 0);
    let l_fr = channel_energy(&left, 2, 1);
    assert!(l_fl > l_fr * 8.0, "stéréo source à +30° : {l_fl} vs {l_fr}");
    let r_fl = channel_energy(&right, 2, 0);
    let r_fr = channel_energy(&right, 2, 1);
    assert!(r_fr > r_fl * 8.0, "stéréo source à −30° : {r_fl} vs {r_fr}");
}

#[test]
fn multi_speaker_714_and_custom_layout() {
    let layout = layout_from_name("7.1.4").unwrap();
    let tfl = layout.index_of(ChannelId::Tfl).unwrap();
    let fl = layout.index_of(ChannelId::Fl).unwrap();
    let sink = DirectSink::Speakers(layout.clone());
    let ch = sink.channels();
    let (_, high, _) = render_mono(45.0, 45.0, 2.5, sink, 4096);
    let e_top = channel_energy(&high, ch, tfl);
    let e_fl = channel_energy(&high, ch, fl);
    assert!(e_top > e_fl, "7.1.4 hauteur : TFL {e_top} FL {e_fl}");
    let mut top_sum = 0.0;
    for id in [ChannelId::Tfl, ChannelId::Tfr, ChannelId::Tbl, ChannelId::Tbr] {
        top_sum += channel_energy(&high, ch, layout.index_of(id).unwrap());
    }
    assert!(top_sum > 0.2 * energy(&high), "énergie trop faible en hauteur");

    let custom = layout_from_speakers("triangle", &[(0.0, 0.0), (120.0, 0.0), (-120.0, 30.0)]).unwrap();
    let sink = DirectSink::Speakers(custom);
    let (_, at_120, ch) = render_mono(120.0, 0.0, 2.5, sink, 4096);
    assert_eq!(ch, 3);
    let e0 = channel_energy(&at_120, 3, 0);
    let e1 = channel_energy(&at_120, 3, 1);
    let e2 = channel_energy(&at_120, 3, 2);
    assert!(e1 > e0 * 4.0 && e1 > e2 * 4.0, "layout libre 120° : {e0} {e1} {e2}");
}
