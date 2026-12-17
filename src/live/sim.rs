//! Drone simulasi: titik massa dengan pengendali posisi, baterai, dan gangguan
//! yang bisa dipicu operator untuk latihan.

use crate::model::V3;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Fault {
    /// Sinyal GNSS hilang (jamming).
    Gnss,
    /// Posisi GNSS palsu (spoofing).
    Spoof,
    /// Telemetri dan perintah terputus.
    Link,
    Battery,
    Motor,
}

pub struct Body {
    pub pos: V3,
    pub vel: V3,
    pub battery: f64,
    pub armed: bool,
    /// Galat posisi yang dilaporkan terhadap posisi sebenarnya.
    pub offset: V3,
    pub faults: Vec<Fault>,
    /// Jam onboard saat tautan putus; drone melanjutkan pertunjukan sendiri.
    pub own_clock: Option<f64>,
    seed: u64,
}

impl Body {
    pub fn new(index: usize, home: V3) -> Self {
        let mut b = Self {
            pos: home,
            vel: [0.0; 3],
            battery: 0.0,
            armed: false,
            offset: [0.0; 3],
            faults: vec![],
            own_clock: None,
            seed: index as u64 * 7919 + 17,
        };
        b.pos[0] += b.noise() * 0.08;
        b.pos[1] += b.noise() * 0.08;
        b.battery = 98.0 + b.noise() * 2.0;
        b
    }

    /// Bilangan acak semu -1..1.
    pub fn noise(&mut self) -> f64 {
        self.seed = self.seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.seed >> 33) as f64 / (1u64 << 30) as f64 - 1.0
    }

    pub fn has(&self, f: Fault) -> bool {
        self.faults.contains(&f)
    }

    pub fn inject(&mut self, f: Fault) {
        if self.has(f) {
            return;
        }
        self.faults.push(f);
        match f {
            Fault::Spoof => self.offset = [22.0, 9.0, 0.0],
            Fault::Battery => self.battery = self.battery.min(14.0),
            _ => {}
        }
    }

    pub fn clear(&mut self) {
        self.faults.clear();
        self.offset = [0.0; 3];
        self.own_clock = None;
    }

    pub fn step(&mut self, dt: f64, target: Option<(V3, V3)>, wind: f64) {
        let airborne = self.pos[2] > 0.05;
        let mut acc = [0.0, 0.0, 0.0];
        match target {
            _ if self.has(Fault::Motor) || !self.armed => acc[2] = if airborne { -9.8 } else { 0.0 },
            Some((p, v)) => {
                let blind = self.has(Fault::Gnss);
                for k in 0..3 {
                    let est = self.pos[k] + self.offset[k];
                    acc[k] = 4.0 * (p[k] - est) + 3.6 * (v[k] - self.vel[k]);
                    if k < 2 && blind {
                        // Tanpa GNSS hanya ketinggian yang bisa dipertahankan.
                        acc[k] = -0.6 * self.vel[k];
                    }
                }
                let m = (acc[0] * acc[0] + acc[1] * acc[1] + acc[2] * acc[2]).sqrt();
                if m > 9.0 {
                    acc = acc.map(|a| a * 9.0 / m);
                }
            }
            None => {}
        }
        if airborne {
            acc[0] += wind * (0.05 + 0.05 * self.noise());
            acc[1] += wind * 0.04 * self.noise();
        }
        for k in 0..3 {
            self.vel[k] += acc[k] * dt;
            self.pos[k] += self.vel[k] * dt;
        }
        if self.pos[2] <= 0.0 {
            self.pos[2] = 0.0;
            self.vel = [0.0, 0.0, self.vel[2].max(0.0)];
        }
        if self.armed {
            // Sekitar 25 menit terbang dari penuh, lebih boros saat berangin.
            self.battery = (self.battery - dt * (100.0 / 1500.0) * (1.0 + wind * 0.02)).max(0.0);
        }
    }
}
