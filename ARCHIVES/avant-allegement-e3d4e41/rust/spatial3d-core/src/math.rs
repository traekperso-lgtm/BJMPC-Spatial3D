//! Géométrie : azimut positif vers la gauche, 0 = devant, élévation positive vers le haut.

pub const PI: f32 = std::f32::consts::PI;
pub const SPEED_OF_SOUND: f32 = 343.0;
pub const HEAD_RADIUS: f32 = 0.0875;

#[derive(Clone, Copy, Debug, Default)]
pub struct Vec3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

impl Vec3 {
    pub fn new(x: f32, y: f32, z: f32) -> Self {
        Self { x, y, z }
    }

    pub fn dot(self, o: Self) -> f32 {
        self.x * o.x + self.y * o.y + self.z * o.z
    }

    pub fn cross(self, o: Self) -> Self {
        Self {
            x: self.y * o.z - self.z * o.y,
            y: self.z * o.x - self.x * o.z,
            z: self.x * o.y - self.y * o.x,
        }
    }

    pub fn norm(self) -> Self {
        let n = self.dot(self).sqrt();
        if n > 0.0 {
            Self {
                x: self.x / n,
                y: self.y / n,
                z: self.z / n,
            }
        } else {
            self
        }
    }
}

pub fn dir_vec(az_deg: f32, el_deg: f32) -> Vec3 {
    let a = az_deg.to_radians();
    let e = el_deg.to_radians();
    Vec3::new(e.cos() * a.cos(), e.cos() * a.sin(), e.sin())
}

pub fn wrap_deg(mut a: f32) -> f32 {
    while a > 180.0 {
        a -= 360.0;
    }
    while a <= -180.0 {
        a += 360.0;
    }
    a
}

pub fn db_to_lin(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}

pub fn lin_to_db(x: f32) -> f32 {
    20.0 * x.max(1e-12).log10()
}
