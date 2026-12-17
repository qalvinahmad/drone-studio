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
