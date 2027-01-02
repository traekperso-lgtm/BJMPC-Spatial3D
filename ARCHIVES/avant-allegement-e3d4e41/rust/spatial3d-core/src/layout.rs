//! Dispositions d’enceintes, masques Windows SPEAKER_*.

use crate::math::wrap_deg;

pub const DEFAULT_DIST: f32 = 2.5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum ChannelId {
    Unknown = -1,
    Fl = 0,
    Fr = 1,
    Fc = 2,
    Lfe = 3,
    Bl = 4,
    Br = 5,
    Flc = 6,
    Frc = 7,
    Bc = 8,
    Sl = 9,
    Sr = 10,
    Tc = 11,
    Tfl = 12,
    Tfc = 13,
    Tfr = 14,
    Tbl = 15,
    Tbc = 16,
    Tbr = 17,
}

impl ChannelId {
    pub fn from_i32(v: i32) -> Self {
        match v {
            0 => Self::Fl,
            1 => Self::Fr,
            2 => Self::Fc,
            3 => Self::Lfe,
            4 => Self::Bl,
            5 => Self::Br,
            6 => Self::Flc,
            7 => Self::Frc,
            8 => Self::Bc,
            9 => Self::Sl,
            10 => Self::Sr,
            11 => Self::Tc,
            12 => Self::Tfl,
            13 => Self::Tfc,
            14 => Self::Tfr,
            15 => Self::Tbl,
            16 => Self::Tbc,
            17 => Self::Tbr,
            _ => Self::Unknown,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Speaker {
    pub id: ChannelId,
    pub az: f32,
    pub el: f32,
    pub dist: f32,
    pub lfe: bool,
}

#[derive(Clone, Debug)]
pub struct Layout {
    pub name: String,
    pub speakers: Vec<Speaker>,
    pub headphones: bool,
}

impl Layout {
    pub fn index_of(&self, id: ChannelId) -> Option<usize> {
        self.speakers.iter().position(|s| s.id == id)
    }

    pub fn mask(&self) -> u32 {
        let mut m = 0u32;
        for s in &self.speakers {
            let id = s.id as i32;
            if (0..32).contains(&id) {
                m |= 1 << id;
            }
        }
        m
    }
}

pub fn channel_position(id: ChannelId, ctx: u32) -> Option<(f32, f32, bool)> {
    let has = |c: ChannelId| {
        let i = c as i32;
        i >= 0 && i < 32 && (ctx >> i) & 1 == 1
    };
    let sides = has(ChannelId::Sl) || has(ChannelId::Sr);
    let backs = has(ChannelId::Bl) || has(ChannelId::Br);
    let (az, el, lfe) = match id {
        ChannelId::Fl => (30.0, 0.0, false),
        ChannelId::Fr => (-30.0, 0.0, false),
        ChannelId::Fc => (0.0, 0.0, false),
        ChannelId::Lfe => (0.0, 0.0, true),
        ChannelId::Bl => (if sides { 135.0 } else { 110.0 }, 0.0, false),
        ChannelId::Br => (if sides { -135.0 } else { -110.0 }, 0.0, false),
        ChannelId::Flc => (15.0, 0.0, false),
        ChannelId::Frc => (-15.0, 0.0, false),
        ChannelId::Bc => (180.0, 0.0, false),
        ChannelId::Sl => (if backs { 90.0 } else { 110.0 }, 0.0, false),
        ChannelId::Sr => (if backs { -90.0 } else { -110.0 }, 0.0, false),
        ChannelId::Tc => (0.0, 90.0, false),
        ChannelId::Tfl => (45.0, 45.0, false),
        ChannelId::Tfc => (0.0, 45.0, false),
        ChannelId::Tfr => (-45.0, 45.0, false),
        ChannelId::Tbl => (135.0, 45.0, false),
        ChannelId::Tbc => (180.0, 45.0, false),
        ChannelId::Tbr => (-135.0, 45.0, false),
        ChannelId::Unknown => return None,
    };
    Some((az, el, lfe))
}

fn bit(id: ChannelId) -> u32 {
    1u32 << (id as i32)
}

pub fn layout_from_mask(mask: u32, name: &str) -> Layout {
    let mut speakers = Vec::new();
    for id in 0..32 {
        if (mask >> id) & 1 == 0 {
            continue;
        }
        let cid = ChannelId::from_i32(id);
        if let Some((az, el, lfe)) = channel_position(cid, mask) {
            speakers.push(Speaker {
                id: cid,
                az,
                el,
                dist: DEFAULT_DIST,
                lfe,
            });
        }
    }
    Layout {
        name: name.to_string(),
        speakers,
        headphones: false,
    }
}

pub fn layout_from_name(raw: &str) -> Option<Layout> {
    let n = raw.to_ascii_lowercase();
    if n == "casque" || n == "headphones" || n == "binaural" {
        let mut l = layout_from_mask(bit(ChannelId::Fl) | bit(ChannelId::Fr), "casque (binaural)");
        l.headphones = true;
        return Some(l);
    }
    let n = if n == "stereo" {
        "2.0"
    } else if n == "mono" {
        "1.0"
    } else {
        n.as_str()
    };
    let m20 = bit(ChannelId::Fl) | bit(ChannelId::Fr);
    let m51 = m20 | bit(ChannelId::Fc) | bit(ChannelId::Lfe) | bit(ChannelId::Sl) | bit(ChannelId::Sr);
    let m71 = m51 | bit(ChannelId::Bl) | bit(ChannelId::Br);
    let top2 = bit(ChannelId::Tfl) | bit(ChannelId::Tfr);
    let top4 = top2 | bit(ChannelId::Tbl) | bit(ChannelId::Tbr);
    let mask = match n {
        "1.0" => bit(ChannelId::Fc),
        "2.0" => m20,
        "2.1" => m20 | bit(ChannelId::Lfe),
        "3.0" => m20 | bit(ChannelId::Fc),
        "3.1" => m20 | bit(ChannelId::Fc) | bit(ChannelId::Lfe),
        "quad" => m20 | bit(ChannelId::Bl) | bit(ChannelId::Br),
        "5.0" => m51 & !bit(ChannelId::Lfe),
        "5.1" => m51,
        "7.1" => m71,
        "5.1.2" => m51 | top2,
        "5.1.4" => m51 | top4,
        "7.1.2" => m71 | top2,
        "7.1.4" => m71 | top4,
        _ => return None,
    };
    Some(layout_from_mask(mask, n))
}

pub fn default_mask(channels: usize) -> u32 {
    match channels {
        1 => bit(ChannelId::Fc),
        2 => bit(ChannelId::Fl) | bit(ChannelId::Fr),
        6 => layout_from_name("5.1").unwrap().mask(),
        8 => layout_from_name("7.1").unwrap().mask(),
        12 => layout_from_name("7.1.4").unwrap().mask(),
        _ => 0,
    }
}

pub fn wrap_az(a: f32) -> f32 {
    wrap_deg(a)
}

/// Disposition libre : une enceinte par couple (azimut, élévation), hors LFE.
/// Sert aux layouts qui ne sont pas dans la liste ITU nommée.
pub fn layout_from_speakers(name: &str, speakers: &[(f32, f32)]) -> Result<Layout, String> {
    if speakers.is_empty() || speakers.len() > 32 {
        return Err("disposition libre : 1 à 32 enceintes".into());
    }
    let mut out = Layout {
        name: name.to_string(),
        speakers: Vec::with_capacity(speakers.len()),
        headphones: false,
    };
    for (i, &(az, el)) in speakers.iter().enumerate() {
        if !az.is_finite() || !el.is_finite() {
            return Err("angle d’enceinte non fini".into());
        }
        out.speakers.push(Speaker {
            id: ChannelId::from_i32(i as i32),
            az,
            el,
            dist: DEFAULT_DIST,
            lfe: false,
        });
    }
    Ok(out)
}
