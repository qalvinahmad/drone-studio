//! Model proyek: satu-satunya sumber kebenaran untuk koreografi.
//!
//! Kerangka koordinat pertunjukan: `x` ke kanan dilihat penonton, `y` menjauhi
//! penonton, `z` ke atas. Satuan meter, titik (0, 0, 0) di tengah landasan.

use serde::{Deserialize, Serialize};

pub type V3 = [f64; 3];
pub const MAX_DRONES: usize = 60_000;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Project {
    pub id: String,
    pub name: String,
    pub drones: usize,
    pub pad: Pad,
    pub limits: Limits,
    pub venue: Venue,
    pub beat: Beat,
    pub music: Option<Music>,
    pub scenes: Vec<Scene>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Pad {
    pub spacing: f64,
    /// 0 berarti kolom dihitung otomatis.
    pub columns: usize,
    pub takeoff_altitude: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Limits {
    pub min_distance: f64,
    pub max_altitude: f64,
    pub min_altitude: f64,
    pub max_speed_xy: f64,
    pub max_speed_up: f64,
    pub max_speed_down: f64,
    pub max_acceleration: f64,
    /// Batas lama terbang dalam detik.
    pub max_flight_time: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Venue {
    pub name: String,
    pub lat: f64,
    pub lon: f64,
    /// Azimut kompas dari sumbu `y` (arah pandang penonton), dalam derajat.
    pub heading: f64,
    /// Radius geofence dari tengah landasan.
    pub radius: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Beat {
    pub bpm: f64,
    pub offset: f64,
    pub snap: Snap,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub enum Snap {
    #[default]
    Off,
    Beat,
    Bar,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Music {
    pub file: String,
    pub name: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Scene {
    pub id: String,
    pub name: String,
    pub shape: Shape,
    /// Sisi terpanjang formasi. `None`: sekecil mungkin yang masih aman.
    pub size: Option<f64>,
    pub altitude: f64,
    pub x: f64,
    pub y: f64,
    pub yaw: f64,
    /// 0 tegak menghadap penonton, 90 rebah.
    pub tilt: f64,
    pub hold: f64,
    /// `None`: secepat mungkin dalam batas gerak.
    pub transition: Option<f64>,
    /// Jumlah putaran bersama selama transisi.
    pub swirl: f64,
    pub blackout: bool,
    pub motion: Motion,
    pub light: Light,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Shape {
    Grid,
    Ring,
    Disc,
    Sphere,
    Cube,
    Helix,
    Heart { fill: bool },
    Star { fill: bool },
    Wave,
    Text { value: String },
    /// Titik kandidat `[x, z, r, g, b]` hasil pembacaan gambar, dinormalkan.
    Image { points: Vec<[f32; 5]> },
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Motion {
    pub kind: MotionKind,
    /// Putaran untuk `spin`, meter untuk `wave`/`drift`, persen untuk `breathe`.
    pub amount: f64,
    pub cycles: f64,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub enum MotionKind {
    #[default]
    Still,
    Spin,
    Wave,
    Breathe,
    Drift,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Light {
    pub kind: LightKind,
    pub a: String,
    pub b: String,
    /// Siklus per detik.
    pub speed: f64,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub enum LightKind {
    #[default]
    Solid,
    Vertical,
    Horizontal,
    Radial,
    Rainbow,
    Twinkle,
    Pulse,
    Chase,
    Image,
}

impl Default for Project {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: "Pertunjukan baru".into(),
            drones: 100,
            pad: Pad::default(),
            limits: Limits::default(),
            venue: Venue::default(),
            beat: Beat::default(),
            music: None,
            scenes: vec![],
        }
    }
}
impl Default for Pad {
    fn default() -> Self {
        Self { spacing: 4.5, columns: 0, takeoff_altitude: 12.0 }
    }
}
impl Default for Limits {
    fn default() -> Self {
        Self {
            min_distance: 3.0,
            max_altitude: 120.0,
            min_altitude: 5.0,
            max_speed_xy: 8.0,
            max_speed_up: 3.0,
            max_speed_down: 2.5,
            max_acceleration: 4.0,
            max_flight_time: 720.0,
        }
    }
}
impl Default for Venue {
    fn default() -> Self {
        Self { name: String::new(), lat: 0.0, lon: 0.0, heading: 0.0, radius: 150.0 }
    }
}
impl Default for Beat {
    fn default() -> Self {
        Self { bpm: 0.0, offset: 0.0, snap: Snap::Off }
    }
}
impl Default for Scene {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: "Babak".into(),
            shape: Shape::Sphere,
            size: None,
            altitude: 50.0,
            x: 0.0,
            y: 0.0,
            yaw: 0.0,
            tilt: 0.0,
            hold: 8.0,
            transition: None,
            swirl: 0.0,
            blackout: false,
            motion: Motion::default(),
            light: Light::default(),
        }
    }
}
impl Default for Motion {
    fn default() -> Self {
        Self { kind: MotionKind::Still, amount: 1.0, cycles: 1.0 }
    }
}
impl Default for Light {
    fn default() -> Self {
        Self { kind: LightKind::Solid, a: "#ffffff".into(), b: "#3b7bff".into(), speed: 0.5 }
    }
}

impl Project {
    /// Menolak nilai yang tidak masuk akal sebelum menyentuh mesin koreografi.
    pub fn check(&self) -> Result<(), String> {
        fn range(name: &str, v: f64, lo: f64, hi: f64) -> Result<(), String> {
            if v.is_finite() && v >= lo && v <= hi {
                Ok(())
            } else {
                Err(format!("{name} harus antara {lo} dan {hi}"))
            }
        }
        range("Jumlah drone", self.drones as f64, 1.0, MAX_DRONES as f64)?;
        range("Jarak landasan", self.pad.spacing, 0.3, 50.0)?;
        range("Ketinggian lepas landas", self.pad.takeoff_altitude, 1.0, 100.0)?;
        let l = &self.limits;
        range("Jarak minimum", l.min_distance, 0.2, 30.0)?;
        range("Ketinggian maksimum", l.max_altitude, 2.0, 1000.0)?;
        range("Ketinggian minimum", l.min_altitude, 0.0, 500.0)?;
        range("Kecepatan mendatar", l.max_speed_xy, 0.5, 30.0)?;
        range("Kecepatan naik", l.max_speed_up, 0.2, 15.0)?;
        range("Kecepatan turun", l.max_speed_down, 0.2, 15.0)?;
        range("Percepatan", l.max_acceleration, 0.2, 20.0)?;
        range("Lama terbang", l.max_flight_time, 30.0, 7200.0)?;
        range("Lintang", self.venue.lat, -90.0, 90.0)?;
        range("Bujur", self.venue.lon, -180.0, 180.0)?;
        range("Arah pandang", self.venue.heading, -360.0, 360.0)?;
        range("Radius geofence", self.venue.radius, 5.0, 5000.0)?;
        range("BPM", self.beat.bpm, 0.0, 400.0)?;
        range("Awal ketukan", self.beat.offset, 0.0, 600.0)?;
        if self.beat.bpm > 0.0 && self.beat.bpm < 20.0 {
            return Err("BPM minimal 20, atau 0 untuk menonaktifkan".into());
        }
        if self.scenes.len() > 100 {
            return Err("Maksimal 100 babak".into());
        }
        for s in &self.scenes {
            let at = |m: String| format!("Babak \"{}\": {m}", s.name);
            let all = || -> Result<(), String> {
                if let Some(v) = s.size {
                    range("ukuran", v, 1.0, 2000.0)?;
                }
                if let Some(v) = s.transition {
                    range("transisi", v, 1.0, 300.0)?;
                }
                range("ketinggian", s.altitude, 0.0, 1000.0)?;
                range("geser mendatar", s.x, -2000.0, 2000.0)?;
                range("geser kedalaman", s.y, -2000.0, 2000.0)?;
                range("arah", s.yaw, -3600.0, 3600.0)?;
                range("kemiringan", s.tilt, -360.0, 360.0)?;
                range("durasi", s.hold, 0.0, 600.0)?;
                range("putaran transisi", s.swirl, -5.0, 5.0)?;
                range("besar gerakan", s.motion.amount, -200.0, 200.0)?;
                range("siklus gerakan", s.motion.cycles, 0.0, 50.0)?;
                range("kecepatan cahaya", s.light.speed, 0.0, 10.0)?;
                Ok(())
            };
            all().map_err(at)?;
            match &s.shape {
                Shape::Text { value } if value.chars().count() > 40 => {
                    return Err(at("teks maksimal 40 karakter".into()));
                }
                Shape::Image { points }
                    if points.len() > 20_000 || points.iter().flatten().any(|v| !v.is_finite()) =>
                {
                    return Err(at("data gambar tidak valid".into()));
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// Posisi landasan, dipusatkan di titik asal.
    pub fn pads(&self) -> Vec<V3> {
        let n = self.drones;
        let cols = if self.pad.columns > 0 {
            self.pad.columns.min(n)
        } else {
            (n as f64).sqrt().ceil() as usize
        }
        .max(1);
        let rows = n.div_ceil(cols);
        (0..n)
            .map(|i| {
                let (c, r) = (i % cols, i / cols);
                [
                    (c as f64 - (cols - 1) as f64 / 2.0) * self.pad.spacing,
                    (r as f64 - (rows - 1) as f64 / 2.0) * self.pad.spacing,
                    0.0,
                ]
            })
            .collect()
    }
}

impl Venue {
    pub fn is_set(&self) -> bool {
        self.lat != 0.0 || self.lon != 0.0
    }

    /// Kerangka pertunjukan ke lintang/bujur (bidang datar lokal WGS84).
    pub fn to_gps(&self, x: f64, y: f64) -> (f64, f64) {
        let h = self.heading.to_radians();
        let north = y * h.cos() - x * h.sin();
        let east = y * h.sin() + x * h.cos();
        let (m_lat, m_lon) = self.scale();
        (self.lat + north / m_lat, self.lon + east / m_lon)
    }

    pub fn from_gps(&self, lat: f64, lon: f64) -> (f64, f64) {
        let h = self.heading.to_radians();
        let (m_lat, m_lon) = self.scale();
        let north = (lat - self.lat) * m_lat;
        let east = (lon - self.lon) * m_lon;
        (east * h.cos() - north * h.sin(), north * h.cos() + east * h.sin())
    }

    /// Vektor kecepatan pertunjukan ke (utara, timur).
    pub fn to_north_east(&self, x: f64, y: f64) -> (f64, f64) {
        let h = self.heading.to_radians();
        (y * h.cos() - x * h.sin(), y * h.sin() + x * h.cos())
    }

    /// Meter per derajat lintang dan bujur.
    fn scale(&self) -> (f64, f64) {
        const A: f64 = 6_378_137.0;
        const E2: f64 = 6.694_379_990_14e-3;
        let lat = self.lat.to_radians();
        let w = 1.0 - E2 * lat.sin().powi(2);
        let meridian = A * (1.0 - E2) / w.powf(1.5);
        let normal = A / w.sqrt();
        (meridian.to_radians(), (normal * lat.cos()).to_radians().max(1e-6))
    }
}

pub fn parse_color(hex: &str) -> [f64; 3] {
    let h = hex.trim_start_matches('#');
    if h.len() == 6 && h.is_ascii() {
        if let Ok(v) = u32::from_str_radix(h, 16) {
            return [(v >> 16 & 255) as f64, (v >> 8 & 255) as f64, (v & 255) as f64];
        }
    }
    [255.0; 3]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gps_round_trip_and_axes() {
        let v = Venue { lat: -6.1754, lon: 106.8272, heading: 90.0, ..Default::default() };
        let (lat, lon) = v.to_gps(0.0, 100.0);
        assert!((lat - v.lat).abs() < 1e-9 && lon > v.lon, "heading 90: y mengarah ke timur");
        let (lat, _) = v.to_gps(100.0, 0.0);
        assert!(lat < v.lat, "heading 90: x mengarah ke selatan");
        let (lat, lon) = v.to_gps(37.0, -81.0);
        let (x, y) = v.from_gps(lat, lon);
        assert!((x - 37.0).abs() < 1e-6 && (y + 81.0).abs() < 1e-6);
    }
}
