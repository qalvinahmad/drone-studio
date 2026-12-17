//! Show clock, launch, landing bookkeeping and the safe-return plan.

use super::*;

impl Live {

    pub fn tick(&mut self, dt: f64) {
        self.now += dt;
        self.receive();
        self.advance(dt);
        self.drive(dt);
        self.slow += dt;
        if self.slow >= 0.2 {
            self.slow = 0.0;
            self.watch();
        }
    }

    pub(super) fn advance(&mut self, dt: f64) {
        match self.phase {
            Phase::Standby | Phase::Countdown => {
                if self.authorized {
                    let bad = self.stages().into_iter().find(|s| s.status != "ok");
                    if let Some(s) = bad {
                        if self.phase == Phase::Countdown {
                            self.abort_countdown(&format!("{}: {}", s.label, s.detail));
                        } else {
                            self.authorized = false;
                            self.alert("warning", format!("Otorisasi gugur. {}: {}", s.label, s.detail));
                        }
                        return;
                    }
                }
                if self.phase == Phase::Countdown {
                    self.countdown = match self.start_wall {
                        Some(s) => s - self.wall(),
                        None => self.countdown - dt,
                    };
                    if self.countdown <= 5.0 {
                        for u in self.map.clone().into_iter().flatten() {
                            if let Some(b) = &mut self.units[u].body {
                                b.armed = true;
                            }
                        }
                    }
                    if self.countdown <= 0.0 {
                        self.launch();
                    }
                }
            }
            Phase::Running => {
                let goal = if self.holding { 0.0 } else { 1.0 };
                self.rate += (goal - self.rate).clamp(-0.5 * dt, 0.5 * dt);
                self.clock += self.rate * dt;
                if let Some(s) = self.start_wall.filter(|_| !self.holding && !self.return_pending) {
                    // Onboard: the drones fly by GPS time; show where they are.
                    self.clock = (self.wall() - s).max(0.0);
                }
                if self.return_pending && self.rate <= 1e-6 {
                    self.plan_return();
                }
                let end = self.show.as_ref().map_or(0.0, |s| s.duration());
                self.settle(self.clock >= end);
            }
            Phase::Returning => {
                if let Some(p) = &mut self.plan {
                    p.t += dt;
                }
                let done = self.plan.as_ref().is_none_or(|p| p.t >= p.duration());
                self.settle(done);
            }
            Phase::Finished => {}
        }
    }

    pub(super) fn launch(&mut self) {
        let late: Vec<String> = self
            .map
            .iter()
            .flatten()
            .map(|&u| &self.units[u])
            .filter(|u| u.mav.as_ref().is_some_and(|m| !u.tel.armed || !m.guided))
            .map(|u| u.id.clone())
            .collect();
        if !late.is_empty() {
            self.abort_countdown(&format!("drone {} tidak siap lepas landas", late.join(", ")));
            return;
        }
        for u in self.map.clone().into_iter().flatten() {
            self.units[u].task = Task::Show;
        }
        self.phase = Phase::Running;
        self.clock = 0.0;
        self.rate = 1.0;
        self.holding = false;
        self.alert("info", "Lepas landas");
    }

    /// Menutup penerbangan setelah semua drone berada di darat.
    pub(super) fn settle(&mut self, timeline_done: bool) {
        let mut gone = vec![];
        let mut still_armed = vec![];
        for u in &mut self.units {
            let low = u.tel.pos[2] < 0.3;
            // ArduCopter's land detector can miss a landing (seen in SITL with
            // wind and raised position gains); the motors then keep running
            // on the ground, where the crew will walk up to the drone.
            let down = low && u.mav.is_some() && u.tel.armed && (matches!(u.task, Task::Land(_)) || (timeline_done && u.task == Task::Show));
            match (down, u.armed_on_ground) {
                (false, _) => u.armed_on_ground = None,
                (true, None) => u.armed_on_ground = Some(self.now),
                (true, Some(since)) if self.now - since > GROUND_ARMED_S => {
                    u.armed_on_ground = Some(f64::NAN);
                    still_armed.push(u.id.clone());
                }
                _ => {}
            }
            if timeline_done && u.task == Task::Show && self.now - u.tel.seen > 10.0 {
                u.task = Task::Down;
                gone.push(u.id.clone());
                continue;
            }
            let arrived = match u.task {
                Task::Show => timeline_done && low,
                Task::Land(_) => low,
                Task::Manual => !u.tel.armed,
                _ => false,
            };
            if arrived && u.mav.as_ref().is_none_or(|_| !u.tel.armed) {
                u.task = Task::Landed;
                if let Some(b) = &mut u.body {
                    b.armed = false;
                }
            }
            if let Some(b) = u.body.as_mut().filter(|b| b.has(Fault::Motor) && b.pos[2] <= 0.0) {
                b.armed = false;
                u.task = Task::Down;
            }
        }
        for id in still_armed {
            self.alert("critical", format!("Drone {id}: sudah di darat tapi motor masih menyala. Jangan didekati; matikan motornya dulu"));
        }
        for id in gone {
            self.alert("critical", format!("Drone {id}: tidak ada kabar sampai akhir pertunjukan, cek di lapangan"));
        }
        let busy = self.units.iter().any(|u| matches!(u.task, Task::Show | Task::Land(_) | Task::Manual));
        if !busy {
            let lost = self.units.iter().filter(|u| u.task == Task::Down).count();
            self.phase = Phase::Finished;
            self.authorized = false;
            self.plan = None;
            if lost > 0 {
                self.alert("critical", format!("Penerbangan selesai, {lost} drone jatuh atau dimatikan"));
            } else {
                self.alert("info", "Semua drone sudah mendarat");
            }
        }
    }

    /// Menyusun jalur pulang bebas silang dari titik armada berhenti.
    pub(super) fn plan_return(&mut self) {
        let Some(show) = self.show.clone() else { return };
        let active: Vec<usize> = (0..show.n)
            .filter(|&s| self.map[s].is_some_and(|u| self.units[u].task == Task::Show))
            .collect();
        let altitude = show
            .segments
            .first()
            .filter(|s| s.kind == "takeoff")
            .map_or(12.0, |s| show.sample(s.end, 0)[2]);
        let from: Vec<V3> = active.iter().map(|&s| show.sample(self.clock, s)).collect();
        let pads: Vec<V3> = active.iter().map(|&s| show.home(s)).collect();
        let m = assign(&from, &pads);
        let l = Limits { max_speed_down: show.limits.max_speed_down.min(1.8), ..show.limits.clone() };
        // Armada yang masih tepat di atas landasan cukup turun lurus.
        let above = from.iter().zip(&m).all(|(p, &k)| (p[0] - pads[k][0]).hypot(p[1] - pads[k][1]) < 0.5);
        let air: Vec<V3> = from
            .iter()
            .zip(&m)
            .map(|(p, &k)| [pads[k][0], pads[k][1], if above { p[2] } else { altitude }])
            .collect();
        let pad: Vec<V3> = m.iter().map(|&k| pads[k]).collect();
        let n = active.len();
        let (f, a, g) = (&from, &air, &pad);
        let one = quickest(n, &show.limits, |r| move |i: usize, u: f64| lerp3(&f[i], &a[i], cruise(r, u)));
        let two = quickest(n, &l, |r| move |i: usize, u: f64| lerp3(&a[i], &g[i], cruise(r, u)));
        let blank = vec![[0.0; 3]; show.n];
        let mut plan = Return { from: blank.clone(), air: blank.clone(), pad: blank, legs: [one, two], t: 0.0 };
        for (k, &s) in active.iter().enumerate() {
            (plan.from[s], plan.air[s], plan.pad[s]) = (from[k], air[k], pad[k]);
        }
        self.plan = Some(plan);
        self.return_pending = false;
        self.holding = false;
        self.phase = Phase::Returning;
    }

    /// Show time and clock rate a slot follows (its own clock after a
    /// simulated link loss: the drone carries on with its onboard data).
    fn slot_time(&self, slot: usize) -> (f64, f64) {
        let own = self.map[slot].and_then(|u| self.units[u].body.as_ref()).and_then(|b| b.own_clock);
        own.map_or((self.clock, self.rate), |t| (t, 1.0))
    }

    /// Position and velocity asked of a slot.
    pub(super) fn wanted_motion(&self, slot: usize) -> (V3, V3) {
        let Some(show) = &self.show else { return ([0.0; 3], [0.0; 3]) };
        if let Some(p) = &self.plan {
            let (a, b) = (p.at(slot, p.t), p.at(slot, p.t + 0.1));
            return (a, std::array::from_fn(|k| (b[k] - a[k]) / 0.1));
        }
        let (t, rate) = self.slot_time(slot);
        (show.sample(t, slot), show.velocity(t, slot).map(|v| v * rate))
    }

    /// Colour asked of a slot.
    pub(super) fn wanted_color(&self, slot: usize) -> [u8; 3] {
        match &self.show {
            Some(_) if self.plan.is_some() => [255, 190, 90],
            Some(show) => show.color(self.slot_time(slot).0, slot),
            None => [0; 3],
        }
    }

    /// Position, velocity and colour asked of a slot.
    pub(super) fn wanted(&self, slot: usize) -> (V3, V3, [u8; 3]) {
        let (p, v) = self.wanted_motion(slot);
        (p, v, self.wanted_color(slot))
    }
}
