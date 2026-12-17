//! Status snapshot and binary telemetry frames for the UI.

use super::*;

/// Above this many drones the status carries a summary, not every row.
pub const FULL_TABLE: usize = 2000;
pub const FRAME_STRIDE: usize = 17;

impl Live {

    pub(super) fn state_code(&self, u: &Unit) -> u8 {
        if self.now - u.tel.seen > LINK_TIMEOUT {
            return 6;
        }
        match u.task {
            Task::Ground if u.loaded_at.is_some_and(|t| t <= self.now) => 1,
            Task::Ground => 0,
            Task::Show => 2,
            Task::Land(_) => 3,
            Task::Landed => 4,
            Task::Down => 5,
            Task::Manual => 7,
        }
    }

    pub fn snapshot(&self) -> Value {
        let mut slots = vec![None; self.units.len()];
        for (s, u) in self.map.iter().enumerate() {
            if let Some(u) = u {
                slots[*u] = Some(s);
            }
        }
        let problems = matches!(self.phase, Phase::Standby | Phase::Countdown);
        let r1 = |v: f64| (v * 10.0).round() / 10.0;
        // Large fleets: the full table would be megabytes four times a second.
        // Send a summary plus the drones that need attention; positions,
        // states and batteries of all drones travel in the binary frame.
        let partial = self.units.len() > FULL_TABLE;
        let problem = |i: usize, u: &Unit| slots[i].filter(|_| problems && u.loaded_at.is_some()).and_then(|s| self.problem(s));
        let attention = |i: usize, u: &Unit| {
            let st = self.state_code(u);
            st >= 5 || u.tel.battery < 20.0 || u.deviation > 4.0 || (problems && problem(i, u).is_some())
        };
        let mut states = [0usize; 8];
        let mut hist = [0usize; 10];
        let (mut bmin, mut bsum) = (f64::INFINITY, 0.0);
        for u in &self.units {
            states[self.state_code(u) as usize] += 1;
            let b = u.tel.battery.clamp(0.0, 100.0);
            hist[((b / 10.0) as usize).min(9)] += 1;
            bmin = bmin.min(b);
            bsum += b;
        }
        let n = self.units.len().max(1) as f64;
        let units: Vec<Value> = self
            .units
            .iter()
            .enumerate()
            .filter(|(i, u)| !partial || attention(*i, u))
            .take(if partial { 500 } else { usize::MAX })
            .map(|(i, u)| {
                json!({
                    "i": i,
                    "id": u.id,
                    "slot": slots[i].map(|s| s + 1),
                    "state": self.state_code(u),
                    "mode": u.tel.mode,
                    "armed": u.tel.armed,
                    "battery": u.tel.battery.round(),
                    "fix": u.tel.fix,
                    "sats": u.tel.sats,
                    "alt": r1(u.tel.pos[2]),
                    "speed": r1(u.tel.vel.iter().map(|v| v * v).sum::<f64>().sqrt()),
                    "deviation": r1(u.deviation),
                    "problem": problem(i, u),
                })
            })
            .collect();
        let alerts: Vec<&Alert> = self.alerts.iter().rev().take(60).collect();
        json!({
            "type": "status",
            "phase": self.phase,
            "clock": self.clock,
            "rate": self.rate,
            "countdown": self.countdown,
            "holding": self.holding,
            "returning": self.return_pending || self.phase == Phase::Returning,
            "returnLeft": self.plan.as_ref().map(|p| (p.duration() - p.t).max(0.0)),
            "authorized": self.authorized,
            "autoHold": self.auto_hold,
            "wind": self.wind,
            "backend": if self.link.is_some() { "mavlink" } else { "sim" },
            "bind": self.link.as_ref().map(|l| l.bind.clone()),
            "stages": self.stages(),
            "checklist": CHECKLIST.iter().map(|(id, label)| json!({
                "id": id, "label": label, "ok": self.checks.get(*id).copied().unwrap_or(false)
            })).collect::<Vec<_>>(),
            "closest": self.closest.map(|c| r1(c.0)),
            "show": self.show.as_ref().map(|s| json!({
                "name": s.name, "n": s.n, "duration": s.duration(), "revision": self.revision,
                "segments": s.segments, "minDistance": s.limits.min_distance,
                "radius": s.venue.radius, "maxAltitude": s.limits.max_altitude,
            })),
            "units": units,
            "partial": partial,
            "fleet": {
                "n": self.units.len(),
                "states": states,
                "air": self.units.iter().filter(|u| u.tel.pos[2] > 1.0).count(),
                "battery": { "min": if bmin.is_finite() { bmin.round() } else { 0.0 }, "avg": (bsum / n).round(), "hist": hist },
            },
            "clockOffset": self.gps_offset,
            "exec": if self.link.is_none() { "sim" } else if self.exec == Exec::Onboard { "onboard" } else { "stream" },
            "alerts": alerts,
        })
    }

    /// Binary frame: clock f32, then per drone x, y, z (f32), r, g, b, state
    /// and battery percent (u8): 17 bytes.
    pub fn frame(&self) -> Vec<u8> {
        let mut slots = vec![None; self.units.len()];
        for (s, u) in self.map.iter().enumerate() {
            if let Some(u) = u {
                slots[*u] = Some(s);
            }
        }
        use rayon::prelude::*;
        let rows: Vec<[u8; FRAME_STRIDE]> = (0..self.units.len())
            .into_par_iter()
            .map(|i| {
                let u = &self.units[i];
                let mut r = [0u8; FRAME_STRIDE];
                for k in 0..3 {
                    r[k * 4..k * 4 + 4].copy_from_slice(&(u.tel.pos[k] as f32).to_le_bytes());
                }
                let c = match (u.task, slots[i]) {
                    (Task::Show, Some(s)) => self.wanted_color(s),
                    (Task::Land(_) | Task::Manual, _) => [255, 40, 30],
                    _ => [0; 3],
                };
                r[12..15].copy_from_slice(&c);
                r[15] = self.state_code(u);
                r[16] = u.tel.battery.clamp(0.0, 100.0).round() as u8;
                r
            })
            .collect();
        let mut out = Vec::with_capacity(4 + rows.len() * FRAME_STRIDE);
        out.extend((self.clock as f32).to_le_bytes());
        for r in &rows {
            out.extend_from_slice(r);
        }
        out
    }

    pub fn fleet_size(&self) -> usize {
        self.units.len()
    }

    pub fn log(&self) -> Vec<Alert> {
        self.alerts.iter().cloned().collect()
    }
}
