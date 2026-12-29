//! Mixage des sources, appel direct du moteur de spatialisation, LFE et pièce.

use crate::dsp::RoomReverb;
use spatial3d_core::engine::{Engine, EngineConfig, OutputKind, MAX_BLOCK};
use spatial3d_core::layout::{ChannelId, Layout, Speaker, DEFAULT_DIST};
use spatial3d_core::params::ObjectPose;
use spatial3d_core::vbap::Panner;

#[derive(Clone, Debug)]
pub struct Source {
    pub az: f32,
    pub el: f32,
    pub dist: f32,
    pub lfe: bool,
    pub weights: Vec<f32>,
    pub label: String,
}

#[derive(Clone, Debug)]
pub struct RenderOptions {
    pub lfe_to_mains: f32,
    pub room: f32,
    pub rotate_period_sec: f32,
}

impl Default for RenderOptions {
    fn default() -> Self {
        Self {
            lfe_to_mains: 0.5,
            room: 0.0,
            rotate_period_sec: 0.0,
        }
    }
}

pub struct Renderer {
    in_ch: usize,
    out_ch: usize,
    fs: f32,
    headphones: bool,
    layout: Layout,
    opt: RenderOptions,
    sources: Vec<Source>,
    spatial: Vec<usize>,
    lfe: Vec<usize>,
    engine: Option<Engine>,
    poses: Vec<ObjectPose>,
    mix: Vec<f32>,
    mono: Vec<f32>,
    lfe_buf: Vec<f32>,
    room: RoomReverb,
    rotate: bool,
    rot_deg: f32,
    lfe_out: i32,
}

impl Renderer {
    pub fn new(
        sources: Vec<Source>,
        in_ch: usize,
        layout: Layout,
        sample_rate: f32,
        opt: RenderOptions,
    ) -> Result<Self, String> {
        if in_ch == 0 || in_ch > 16 {
            return Err("nombre de canaux d’entrée hors limites".into());
        }
        let headphones = layout.headphones;
        let mut spatial = Vec::new();
        let mut lfe = Vec::new();
        for (i, s) in sources.iter().enumerate() {
            if s.lfe {
                lfe.push(i);
            } else {
                spatial.push(i);
            }
        }
        if spatial.len() > 16 {
            return Err("trop de sources pour le moteur".into());
        }
        let poses: Vec<ObjectPose> = spatial
            .iter()
            .map(|&i| ObjectPose {
                azimuth_deg: sources[i].az,
                elevation_deg: sources[i].el,
                distance_m: sources[i].dist,
                gain: 1.0,
                mute: false,
            })
            .collect();
        let engine = if spatial.is_empty() {
            None
        } else {
            let mut eng = Engine::new(EngineConfig {
                sample_rate,
                input_channels: spatial.len(),
                output: if headphones {
                    OutputKind::Headphones
                } else {
                    OutputKind::Speakers
                },
                layout: if headphones { None } else { Some(layout.clone()) },
                max_block: MAX_BLOCK,
                ambisonics: false,
            })?;
            eng.set_limiter(false);
            eng.set_poses(&poses);
            Some(eng)
        };
        let out_ch = if headphones {
            2
        } else {
            layout.speakers.len()
        };
        if out_ch == 0 {
            return Err("disposition de sortie vide".into());
        }
        let lfe_out = if headphones {
            -1
        } else {
            layout
                .speakers
                .iter()
                .position(|s| s.lfe)
                .map(|i| i as i32)
                .unwrap_or(-1)
        };
        let rotate = headphones && opt.rotate_period_sec > 0.0 && engine.is_some();
        Ok(Self {
            in_ch,
            out_ch,
            fs: sample_rate,
            headphones,
            layout,
            opt: opt.clone(),
            sources,
            spatial,
            lfe,
            engine,
            poses,
            mix: vec![0.0; 64 * 16],
            mono: vec![0.0; 64],
            lfe_buf: vec![0.0; 64],
            room: RoomReverb::new(sample_rate as f64, 0.35, 12.0),
            rotate,
            rot_deg: 0.0,
            lfe_out,
        })
    }

    pub fn in_channels(&self) -> usize {
        self.in_ch
    }
    pub fn out_channels(&self) -> usize {
        self.out_ch
    }
    pub fn latency_frames(&self) -> usize {
        0
    }

    pub fn describe(&self) -> String {
        let mut s = String::new();
        if self.headphones {
            s.push_str(&format!(
                "Rendu casque binaural (moteur Rust, HRTF KEMAR, piece {} %",
                (self.opt.room * 100.0).round() as i32
            ));
            if self.rotate {
                s.push_str(", effet 8D");
            }
            s.push_str(")\n");
        } else {
            s.push_str(&format!("Rendu haut-parleurs ({}, VBAP Rust)\n", self.layout.name));
        }
        for &i in &self.spatial {
            let src = &self.sources[i];
            s.push_str(&format!(
                "  {:<18} -> az {:4.0} el {:3.0}  {:.2} m\n",
                src.label, src.az, src.el, src.dist
            ));
        }
        for &i in &self.lfe {
            s.push_str(&format!("  {} -> LFE\n", self.sources[i].label));
        }
        s
    }

    pub fn set_poses_from_sources(&mut self, sources: &[Source]) {
        self.sources = sources.to_vec();
        for (k, &i) in self.spatial.iter().enumerate() {
            if let Some(src) = self.sources.get(i) {
                self.poses[k].azimuth_deg = src.az;
                self.poses[k].elevation_deg = src.el;
                self.poses[k].distance_m = src.dist;
            }
        }
        if let Some(eng) = self.engine.as_mut() {
            eng.set_poses(&self.poses);
        }
    }

    pub fn process(&mut self, input: &[f32], output: &mut [f32], frames: usize) {
        let mut done = 0;
        while done < frames {
            let n = (frames - done).min(64);
            self.render_chunk(
                &input[done * self.in_ch..],
                &mut output[done * self.out_ch..],
                n,
            );
            done += n;
        }
    }

    fn render_chunk(&mut self, input: &[f32], output: &mut [f32], frames: usize) {
        output[..frames * self.out_ch].fill(0.0);
        if self.rotate {
            for (k, &i) in self.spatial.iter().enumerate() {
                self.poses[k].azimuth_deg = self.sources[i].az + self.rot_deg;
            }
            if let Some(eng) = self.engine.as_mut() {
                eng.set_poses(&self.poses);
            }
            self.rot_deg += 360.0 * frames as f32 / (self.opt.rotate_period_sec * self.fs);
            if self.rot_deg >= 360.0 {
                self.rot_deg -= 360.0;
            }
        }
        let ns = self.spatial.len();
        if let Some(eng) = self.engine.as_mut() {
            if ns > 0 {
                for n in 0..frames {
                    for (k, &si) in self.spatial.iter().enumerate() {
                        let src = &self.sources[si];
                        let mut acc = 0.0f32;
                        let wch = self.in_ch.min(src.weights.len());
                        for c in 0..wch {
                            acc += src.weights[c] * input[n * self.in_ch + c];
                        }
                        self.mix[n * ns + k] = acc;
                    }
                }
                // Le moteur traite au plus 256 trames ; ici les blocs font 64.
                eng.process(&self.mix[..frames * ns], &mut output[..frames * self.out_ch], frames);
            }
        }
        if !self.lfe.is_empty() {
            self.lfe_buf[..frames].fill(0.0);
            for &i in &self.lfe {
                let src = &self.sources[i];
                for n in 0..frames {
                    let mut acc = 0.0f32;
                    let wch = self.in_ch.min(src.weights.len());
                    for c in 0..wch {
                        acc += src.weights[c] * input[n * self.in_ch + c];
                    }
                    self.lfe_buf[n] += acc;
                }
            }
            let g = self.opt.lfe_to_mains;
            if self.headphones {
                for n in 0..frames {
                    output[2 * n] += g * self.lfe_buf[n];
                    output[2 * n + 1] += g * self.lfe_buf[n];
                }
            } else if self.lfe_out >= 0 {
                let o = self.lfe_out as usize;
                for n in 0..frames {
                    output[n * self.out_ch + o] += self.lfe_buf[n];
                }
            } else if let (Some(fl), Some(fr)) = (
                self.layout.index_of(ChannelId::Fl),
                self.layout.index_of(ChannelId::Fr),
            ) {
                for n in 0..frames {
                    output[n * self.out_ch + fl] += g * self.lfe_buf[n];
                    output[n * self.out_ch + fr] += g * self.lfe_buf[n];
                }
            }
        }
        if self.headphones && self.opt.room > 0.0 && ns > 0 {
            let sn = 1.0 / (ns as f32).sqrt();
            for n in 0..frames {
                let mut acc = 0.0f32;
                for k in 0..ns {
                    acc += self.mix[n * ns + k];
                }
                self.mono[n] = acc * sn;
            }
            self.room
                .process(&self.mono[..frames], &mut output[..frames * 2], self.opt.room);
        }
    }
}

pub fn speaker_matrix(sources: &[Source], in_ch: usize, layout: &Layout, lfe_to_mains: f32) -> Vec<f32> {
    let o = layout.speakers.len();
    let mut m = vec![0.0f32; o * in_ch];
    let panner = Panner::new(layout);
    let lfe_out = layout.speakers.iter().position(|s| s.lfe);
    let fl = layout.index_of(ChannelId::Fl);
    let fr = layout.index_of(ChannelId::Fr);
    let fc = layout.index_of(ChannelId::Fc);
    for src in sources {
        let mut g = vec![0.0f32; o];
        if src.lfe {
            if let Some(i) = lfe_out {
                g[i] = 1.0;
            } else if let (Some(fl), Some(fr)) = (fl, fr) {
                g[fl] = lfe_to_mains;
                g[fr] = lfe_to_mains;
            } else if let Some(fc) = fc {
                g[fc] = lfe_to_mains * 2.0f32.sqrt();
            } else if o > 0 {
                let v = lfe_to_mains / (o as f32).sqrt();
                g.fill(v);
            }
        } else {
            let gains = panner.gains(src.az, src.el);
            for i in 0..o {
                g[i] = gains.get(i).copied().unwrap_or(0.0);
            }
        }
        for out in 0..o {
            for inn in 0..in_ch {
                let w = src.weights.get(inn).copied().unwrap_or(0.0);
                m[out * in_ch + inn] += g[out] * w;
            }
        }
    }
    m
}

pub fn layout_from_c(headphones: bool, speakers: &[(f32, f32, f32, bool)]) -> Layout {
    if headphones {
        let mut l = spatial3d_core::layout_from_name("casque").unwrap();
        l.headphones = true;
        return l;
    }
    Layout {
        name: "sortie".into(),
        headphones: false,
        speakers: speakers
            .iter()
            .enumerate()
            .map(|(i, &(az, el, dist, lfe))| Speaker {
                id: ChannelId::from_i32(i as i32),
                az,
                el,
                dist: if dist.is_finite() { dist } else { DEFAULT_DIST },
                lfe,
            })
            .collect(),
    }
}
