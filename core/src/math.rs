pub type V3 = [f64; 3];

pub fn dist2(a: &V3, b: &V3) -> f64 {
    (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)
}

pub fn lerp3(a: &V3, b: &V3, s: f64) -> V3 {
    [a[0] + (b[0] - a[0]) * s, a[1] + (b[1] - a[1]) * s, a[2] + (b[2] - a[2]) * s]
}

/// Minimum-jerk profile: zero velocity and acceleration at both ends.
pub fn ease(u: f64) -> f64 {
    let u = u.clamp(0.0, 1.0);
    u * u * u * (10.0 + u * (-15.0 + 6.0 * u))
}

/// Cruise profile: constant speed in the middle and smooth ramps of width
/// `r` (0..0.5) at both ends. Small `r` suits long distances.
pub fn cruise(r: f64, u: f64) -> f64 {
    let u = u.clamp(0.0, 1.0);
    if u > 0.5 {
        return 1.0 - cruise(r, 1.0 - u);
    }
    if u < r {
        let x = u / r;
        r * x * x * x * (1.0 - x / 2.0) / (1.0 - r)
    } else {
        (u - r / 2.0) / (1.0 - r)
    }
}

pub fn rotate_z(p: &V3, a: f64) -> V3 {
    let (s, c) = a.sin_cos();
    [p[0] * c - p[1] * s, p[0] * s + p[1] * c, p[2]]
}

pub fn f32x3(v: &V3) -> [f32; 3] {
    v.map(|x| x as f32)
}
pub fn f64x3(v: &[f32; 3]) -> V3 {
    v.map(|x| x as f64)
}
