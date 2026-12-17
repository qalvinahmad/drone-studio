//! Per-tick control: simulated bodies and MAVLink setpoints, mode and LED commands.

use super::*;
use rayon::prelude::*;

impl Live {
    pub(super) fn drive(&mut self, dt: f64) {
        let mut slot_of = vec![None; self.units.len()];
        for (s, u) in self.map.iter().enumerate() {
            if let Some(u) = u {
                slot_of[*u] = Some(s);
            }
        }
        self.stream += dt;
        let send_now = self.stream >= 0.1;
        if send_now {
            self.stream = 0.0;
        }
        self.beat += dt;
        if self.beat >= 1.0 {
            self.beat = 0.0;
            let news = std::mem::take(&mut self.arrivals);
            self.report(news);
            if let Some(l) = &mut self.link {
                l.heartbeat();
            }
        }
        let flying = matches!(self.phase, Phase::Running | Phase::Returning);
        // Goals are read-only evaluations of the show: computed in parallel.
        let goals: Vec<Option<(V3, V3)>> = (0..self.units.len())
            .into_par_iter()
            .map(|i| match (self.units[i].task, slot_of[i]) {
                (Task::Show, Some(s)) if flying => Some(self.wanted_motion(s)),
                (Task::Land(mut p), _) => {
                    p[2] = (p[2] - LAND_SPEED * dt).max(-0.5);
                    Some((p, [0.0, 0.0, -LAND_SPEED]))
                }
                _ => None,
            })
            .collect();
        let (now, wind) = (self.now, self.wind);
        self.units.par_iter_mut().zip(goals.par_iter()).for_each(|(u, &goal)| {
            if let (Task::Land(_), Some((p, _))) = (u.task, goal) {
                u.task = Task::Land(p);
            }
            if let Some(b) = &mut u.body {
                if let Some(t) = &mut b.own_clock {
                    *t += dt;
                }
                b.step(dt, goal, wind);
                if !b.has(Fault::Link) {
                    let jam = b.has(Fault::Gnss);
                    let jitter = [b.noise() * 0.02, b.noise() * 0.02, b.noise() * 0.03];
                    u.tel = Telemetry {
                        pos: std::array::from_fn(|k| (b.pos[k] + b.offset[k] + jitter[k]).max(if k == 2 { 0.0 } else { f64::MIN })),
                        vel: b.vel,
                        battery: b.battery,
                        fix: if jam { 1 } else { 6 },
                        sats: if jam { 3 } else { 22 + (b.noise() * 2.0) as u8 },
                        armed: b.armed,
                        mode: match u.task {
                            _ if jam && b.armed => "ALT_HOLD".into(),
                            Task::Show => "SHOW".into(),
                            Task::Land(_) => "LAND".into(),
                            Task::Down => "MATI".into(),
                            _ => "SIAGA".into(),
                        },
                        seen: now,
                        fault: b.has(Fault::Motor).then(|| "Motor gagal".into()),
                    };
                }
            }
            u.deviation = match goal {
                Some((p, _)) if u.task == Task::Show => (0..3).map(|k| (p[k] - u.tel.pos[k]).powi(2)).sum::<f64>().sqrt(),
                _ => 0.0,
            };
        });
        for i in 0..self.units.len() {
            if self.units[i].mav.is_some() {
                self.drive_mav(i, slot_of[i], send_now);
            }
        }
    }

    pub(super) fn drive_mav(&mut self, i: usize, slot: Option<usize>, send_now: bool) {
        let wanted = slot.map(|s| self.wanted(s));
        let (now, phase, countdown) = (self.now, self.phase, self.countdown);
        let (onboard, start_gps) = (self.onboard(), self.start_gps);
        let descending = self.plan.as_ref().map_or_else(
            || self.show.as_ref().is_some_and(|s| s.segment_at(self.clock).is_some_and(|g| g.kind == "landing") || self.clock >= s.duration()),
            |p| p.t > p.legs[0].0,
        );
        let takeoff_alt = self.show.as_ref().zip(slot).map_or(10.0, |(s, k)| {
            s.segments.first().filter(|g| g.kind == "takeoff").map_or(10.0, |g| s.sample(g.end, k)[2])
        });
        let Some(show) = self.show.clone() else { return };
        let Some(link) = &mut self.link else { return };
        let u = &mut self.units[i];
        let Some(m) = &mut u.mav else { return };
        let sys = m.sys;
        let due = now >= m.next_cmd;
        let mut send = |msg: Msg| link.send(sys, &msg);

        if now - m.asked_rates > 10.0 {
            m.asked_rates = now;
            if m.pilot == Pilot::ArduPilot {
                for (known, name) in m.params.iter().zip(PARAMS) {
                    if !known {
                        send(mav::ask_param(sys, name));
                    }
                }
            }
            for (id, hz) in [(33, 5.0), (24, 1.0), (1, 1.0)] {
                send(mav::interval(sys, id, hz));
            }
            if m.pilot == Pilot::ArduPilot {
                // EKF_STATUS_REPORT: arming in GUIDED needs a position estimate.
                send(mav::interval(sys, 193, 1.0));
                // SYSTEM_TIME: the GPS clock the onboard player counts from.
                send(mav::interval(sys, 2, 1.0));
            }
        }
        if let Some(p) = m.upload.as_mut().and_then(|up| up.poll(now)) {
            send(mav::ftp(sys, p.encode()));
        }
        if onboard && now >= m.next_param {
            m.next_param = now + 1.0;
            // Repeated every second: PARAM_SET over UDP may be lost.
            send(mav::ask_param(sys, "SHOW_STATE"));
            match (phase, start_gps) {
                (Phase::Countdown, Some((week, tow))) => {
                    for (name, v) in [
                        ("SHOW_WEEK", week as f32), ("SHOW_TOW_S", (tow / 1000) as f32), ("SHOW_TOW_MS", (tow % 1000) as f32),
                        ("SHOW_AUTH", 1.0), ("SHOW_CMD", 1.0),
                    ] {
                        send(mav::param_set(sys, name, v));
                    }
                }
                (_, _) if matches!(u.task, Task::Land(_) | Task::Down) && u.tel.armed => {
                    send(mav::param_set(sys, "SHOW_CMD", 2.0));
                }
                _ => {}
            }
        }
        let point = |p: V3, v: V3| {
            let (lat, lon) = show.venue.to_gps(p[0], p[1]);
            let (n, e) = show.venue.to_north_east(v[0], v[1]);
            let yaw = (show.venue.heading.to_radians() + std::f64::consts::PI).sin_cos();
            mav::Target { lat, lon, alt: p[2], vel: [n, e, -v[2]], yaw: yaw.0.atan2(yaw.1) }
        };
        let ms = (now * 1000.0) as u32;
        match (phase, u.task) {
            (_, Task::Down) if u.tel.armed && due => {
                send(mav::arm(sys, false, true));
                m.next_cmd = now + 0.3;
            }
            (_, Task::Land(_)) if u.tel.armed && due => {
                m.landing = true;
                send(mav::land(sys));
                m.next_cmd = now + 1.0;
            }
            (Phase::Countdown, Task::Ground) if onboard => {}
            (Phase::Countdown, Task::Ground) if countdown < 8.0 && slot.is_some() => {
                // PX4 hanya mau masuk OFFBOARD bila setpoint sudah mengalir.
                if send_now && m.pilot == Pilot::Px4 {
                    send(mav::setpoint(sys, ms, &point([u.tel.pos[0], u.tel.pos[1], 0.0], [0.0; 3])));
                }
                if due && countdown < 7.0 {
                    if !m.guided {
                        send(mav::guided(sys, m.pilot));
                    } else if countdown < 5.0 && !u.tel.armed {
                        send(mav::arm(sys, true, false));
                    }
                    m.next_cmd = now + 0.7;
                }
            }
            (Phase::Running | Phase::Returning, Task::Show) => {
                m.was_guided |= m.guided;
                if onboard && !m.guided && !m.landing {
                    // The player lands by itself at the end (SHOW_STATE 5, DONE)
                    // and on abort (7); only a takeover (6) or another mode
                    // change before the end is the pilot's or a failsafe's.
                    let end = show.duration();
                    if m.show_state == Some(5) || (u.tel.mode == "LAND" && self.clock >= end - 2.0) {
                        m.landing = true;
                    } else if m.show_state == Some(7) {
                        m.landing = true;
                        let text = format!("Drone {}: pemutar onboard membatalkan pertunjukan dan mendarat", u.id);
                        self.alert("warning", text);
                        return;
                    }
                }
                if m.was_guided && !m.guided && !m.landing {
                    u.task = Task::Manual;
                    let text = format!("Drone {} keluar dari kendali pertunjukan (mode {})", u.id, u.tel.mode);
                    self.alert("critical", text);
                    return;
                }
                if onboard {
                    return; // the onboard player flies and lights the show
                }
                let Some((p, v, c)) = wanted else { return };
                m.airborne |= u.tel.pos[2] > 1.5;
                if m.landing || (descending && p[2] < 1.5) {
                    m.landing = true;
                    if due && u.tel.armed {
                        send(mav::land(sys));
                        m.next_cmd = now + 1.0;
                    }
                } else if m.pilot == Pilot::ArduPilot && !m.airborne {
                    if due {
                        send(mav::takeoff(sys, takeoff_alt));
                        m.next_cmd = now + 1.0;
                    }
                } else if send_now {
                    send(mav::setpoint(sys, ms, &point(p, v)));
                }
                // Diulang tiap detik: paket UDP yang hilang tidak boleh membekukan warna.
                if send_now && (now - m.led_at >= 1.0 || m.led.is_none_or(|l| (0..3).any(|k| l[k].abs_diff(c[k]) > 6))) {
                    m.led = Some(c);
                    m.led_at = now;
                    send(mav::led(sys, c));
                }
            }
            _ => {}
        }
    }
}
