//! Pertunjukan contoh yang dibuat saat aplikasi pertama kali dibuka.

use crate::model::*;

pub fn project() -> Project {
    let light = |kind, a: &str, b: &str, speed| Light { kind, a: a.into(), b: b.into(), speed };
    let scene = |id: &str, name: &str, shape, altitude, hold, motion, light| Scene {
        id: id.into(), name: name.into(), shape, altitude, hold, motion, light, ..Default::default()
    };
    let still = Motion::default();
    Project {
        id: "nusantara".into(),
        name: "Malam Nusantara".into(),
        drones: 150,
        venue: Venue { name: "Contoh: Monas, Jakarta".into(), lat: -6.1754, lon: 106.8272, heading: 0.0, radius: 150.0 },
        scenes: vec![
            scene("s1", "Bola dunia", Shape::Sphere, 50.0, 14.0,
                Motion { kind: MotionKind::Spin, amount: 0.5, cycles: 1.0 },
                light(LightKind::Vertical, "#38d6ff", "#2340ff", 0.2)),
            Scene { swirl: 1.0, ..scene("s2", "Bintang", Shape::Star { fill: false }, 55.0, 8.0, still.clone(),
                light(LightKind::Chase, "#fff2b8", "#ff9d1f", 0.35)) },
            scene("s3", "Salam", Shape::Text { value: "HALO".into() }, 55.0, 10.0, still.clone(),
                light(LightKind::Solid, "#ffffff", "#ffffff", 0.0)),
            scene("s4", "Hati", Shape::Heart { fill: true }, 55.0, 10.0,
                Motion { kind: MotionKind::Breathe, amount: 12.0, cycles: 2.0 },
                light(LightKind::Pulse, "#ff2b55", "#8a1030", 0.5)),
            scene("s5", "Pusaran", Shape::Helix, 55.0, 14.0,
                Motion { kind: MotionKind::Spin, amount: 1.0, cycles: 1.0 },
                light(LightKind::Rainbow, "#ffffff", "#ffffff", 0.15)),
            scene("s6", "Ombak", Shape::Wave, 45.0, 12.0,
                Motion { kind: MotionKind::Wave, amount: 4.0, cycles: 2.0 },
                light(LightKind::Horizontal, "#1fd1a5", "#2a6bff", 0.2)),
        ],
        ..Default::default()
    }
}

/// A very large fleet: `n` drones (designed for 56 000), lying formations
/// tilted towards the audience because at this count a vertical picture
/// would not fit under any legal ceiling. Limits follow what large RTK
/// shows use: 1.5 m separation, pads 2.4 m apart.
pub fn mega(n: usize) -> Project {
    let light = |kind, a: &str, b: &str, speed| Light { kind, a: a.into(), b: b.into(), speed };
    let scene = |id: &str, name: &str, shape, tilt, hold, motion, light| Scene {
        id: id.into(), name: name.into(), shape, altitude: 140.0, tilt, hold, motion, light, ..Default::default()
    };
    Project {
        id: "mega".into(),
        name: format!("Langit {} drone", n),
        drones: n,
        pad: Pad { spacing: 2.4, columns: 0, takeoff_altitude: 10.0 },
        limits: Limits { min_distance: 1.5, max_altitude: 300.0, min_altitude: 5.0, max_flight_time: 1500.0, ..Limits::default() },
        venue: Venue { name: "Contoh: lapangan besar".into(), lat: -6.1754, lon: 106.8272, heading: 0.0, radius: 1200.0 },
        scenes: vec![
            scene("m1", "Karpet", Shape::Grid, 80.0, 10.0, Motion { kind: MotionKind::Wave, amount: 4.0, cycles: 1.0 },
                light(LightKind::Horizontal, "#1fd1a5", "#2a6bff", 0.2)),
            scene("m2", "Cakram", Shape::Disc, 70.0, 10.0, Motion { kind: MotionKind::Spin, amount: 0.25, cycles: 1.0 },
                light(LightKind::Radial, "#ffd166", "#ef476f", 0.3)),
            scene("m3", "Hati", Shape::Heart { fill: true }, 70.0, 10.0, Motion::default(),
                light(LightKind::Pulse, "#ff2b55", "#8a1030", 0.5)),
        ],
        ..Default::default()
    }
}
