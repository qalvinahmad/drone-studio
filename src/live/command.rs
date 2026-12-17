//! Operator commands and the upload stage.

use super::*;

impl Live {

    pub fn command(&mut self, c: Command) -> Result<(), String> {
        let flying = matches!(self.phase, Phase::Running | Phase::Returning);
        match c {
            Command::Backend { kind, bind, exec } => {
                if !self.idle() {
                    return Err("Armada masih aktif. Daratkan dan matikan motor sebelum mengganti koneksi.".into());
                }
                let link = match kind {
                    BackendKind::Sim => None,
                    BackendKind::Mavlink => {
                        self.link = None;
                        Some(Link::open(if bind.is_empty() { "0.0.0.0:14550" } else { &bind })?)
                    }
                };
                self.link = link;
                self.exec = if kind == BackendKind::Mavlink { exec } else { Exec::Stream };
                self.arrivals.clear();
                self.units.clear();
                self.venue_ok = false;
                self.checks.clear();
                self.map.iter_mut().for_each(|m| *m = None);
                self.rewind();
                if kind == BackendKind::Sim {
                    self.spawn();
                }
                let text = match &self.link {
                    Some(l) if self.exec == Exec::Onboard => format!("Menunggu drone ArduPilot di UDP {} (mode onboard)", l.bind),
                    Some(l) => format!("Menunggu drone MAVLink di UDP {} (mode streaming)", l.bind),
                    None => "Armada simulasi aktif".into(),
                };
                self.alert("info", text);
            }
            Command::ApproveVenue { ok } => {
                let show = self.show.as_ref().ok_or("Muat pertunjukan dulu")?;
                if ok && !show.venue.is_set() {
                    return Err("Isi lintang dan bujur lokasi di Studio dulu".into());
                }
                self.venue_ok = ok;
            }
            Command::Upload => self.upload()?,
            Command::Check { id, ok } => {
                if !CHECKLIST.iter().any(|c| c.0 == id) {
                    return Err("Butir pemeriksaan tidak dikenal".into());
                }
                self.checks.insert(id, ok);
            }
            Command::Authorize { ok } => {
                if ok {
                    if self.phase != Phase::Standby {
                        return Err("Otorisasi hanya bisa diberikan saat siaga".into());
                    }
                    if let Some(s) = self.stages().into_iter().find(|s| s.status != "ok" && s.id != "authorize") {
                        return Err(format!("Belum bisa diotorisasi. Selesaikan \"{}\": {}", s.label, s.detail));
                    }
                } else if self.phase == Phase::Countdown {
                    self.abort_countdown("otorisasi dicabut");
                }
                if self.authorized != ok {
                    self.alert("info", if ok { "Pertunjukan diotorisasi" } else { "Otorisasi dicabut" });
                }
                self.authorized = ok;
            }
            Command::Start { countdown } => {
                if self.phase != Phase::Standby {
                    return Err("Pertunjukan sudah berjalan atau belum disiapkan ulang".into());
                }
                if !self.authorized {
                    return Err("Pertunjukan belum diotorisasi".into());
                }
                if !countdown.is_finite() {
                    return Err("Hitung mundur tidak valid".into());
                }
                // Minimal 10 detik: mode dan motor perlu waktu untuk siap.
                self.countdown = countdown.clamp(10.0, 3600.0);
                if self.link.is_some() && self.exec == Exec::Onboard {
                    let start = self.wall() + self.countdown;
                    self.start_wall = Some(start);
                    self.start_gps = Some(gps_time(start));
                }
                self.phase = Phase::Countdown;
                self.alert("info", format!("Hitung mundur {:.0} detik dimulai", self.countdown));
            }
            Command::Cancel => {
                if self.phase != Phase::Countdown {
                    return Err("Tidak ada hitung mundur yang berjalan".into());
                }
                self.abort_countdown("dibatalkan operator");
            }
            Command::Hold => {
                if self.onboard() {
                    return Err("Mode onboard: setiap drone memutar lintasannya sendiri menurut jam GPS, jadi tidak bisa ditahan atau dipulangkan bersama. Gunakan Daratkan.".into());
                }
                if self.phase != Phase::Running || self.return_pending {
                    return Err("Hanya pertunjukan yang sedang berjalan yang bisa ditahan".into());
                }
                if !self.holding {
                    self.holding = true;
                    self.alert("warning", "Pertunjukan ditahan, armada melambat serempak");
                }
            }
            Command::Resume => {
                if self.onboard() {
                    return Err("Mode onboard: setiap drone memutar lintasannya sendiri menurut jam GPS, jadi tidak bisa ditahan atau dipulangkan bersama. Gunakan Daratkan.".into());
                }
                if self.phase != Phase::Running || !self.holding || self.return_pending {
                    return Err("Pertunjukan tidak sedang ditahan".into());
                }
                self.holding = false;
                self.alert("info", "Pertunjukan dilanjutkan");
            }
            Command::Return => {
                if self.onboard() {
                    return Err("Mode onboard: setiap drone memutar lintasannya sendiri menurut jam GPS, jadi tidak bisa ditahan atau dipulangkan bersama. Gunakan Daratkan.".into());
                }
                if self.phase != Phase::Running || self.return_pending {
                    return Err("Armada tidak sedang menjalankan pertunjukan".into());
                }
                self.holding = true;
                self.return_pending = true;
                self.alert("warning", "Pulang aman: armada melambat, lalu kembali ke landasan");
            }
            Command::Land { units } => {
                if !flying {
                    return Err("Armada tidak sedang terbang".into());
                }
                let ids = self.reachable(self.select(units)?);
                for &i in &ids {
                    self.land_unit(i);
                }
                self.alert("critical", format!("{} drone diperintahkan mendarat di tempat", ids.len()));
            }
            Command::Kill { units, confirm } => {
                if confirm != "MATIKAN" {
                    return Err("Mematikan motor memerlukan konfirmasi".into());
                }
                let ids = self.reachable(self.select(units)?);
                for &i in &ids {
                    let u = &mut self.units[i];
                    u.task = Task::Down;
                    if let Some(b) = &mut u.body {
                        b.armed = false;
                    }
                    if let Some(m) = &mut u.mav {
                        m.next_cmd = 0.0;
                    }
                }
                if self.phase == Phase::Countdown {
                    self.abort_countdown("motor dimatikan");
                }
                self.alert("critical", format!("Motor {} drone dimatikan paksa", ids.len()));
            }
            Command::Reset => {
                if !self.idle() {
                    return Err("Masih ada drone yang aktif".into());
                }
                self.venue_ok = false;
                self.checks.clear();
                self.rewind();
                if self.link.is_none() {
                    self.spawn();
                }
                self.alert("info", "Armada disiapkan ulang");
            }
            Command::AckAlerts => self.alerts.clear(),
            Command::Inject { fault, units } => {
                if self.link.is_some() {
                    return Err("Gangguan latihan hanya untuk armada simulasi".into());
                }
                for i in self.select(Some(units))? {
                    let clock = self.clock;
                    if let Some(b) = &mut self.units[i].body {
                        b.inject(fault);
                        if fault == Fault::Link {
                            b.own_clock = Some(clock);
                        }
                    }
                }
            }
            Command::ClearFaults => self.units.iter_mut().filter_map(|u| u.body.as_mut()).for_each(Body::clear),
            Command::Wind { speed } => {
                if !(0.0..=20.0).contains(&speed) {
                    return Err("Kecepatan angin 0 sampai 20 m/dtk".into());
                }
                self.wind = speed;
            }
            Command::Policy { auto_hold } => self.auto_hold = auto_hold,
        }
        Ok(())
    }

    pub(super) fn select(&self, units: Option<Vec<usize>>) -> Result<Vec<usize>, String> {
        let ids = units.unwrap_or_else(|| (0..self.units.len()).collect());
        if ids.is_empty() {
            return Err("Pilih drone dulu".into());
        }
        if ids.iter().any(|&i| i >= self.units.len()) {
            return Err("Drone tidak ditemukan".into());
        }
        Ok(ids)
    }

    /// Drone simulasi yang tautannya putus tidak menerima perintah, sama seperti
    /// kenyataannya. Drone asli tetap dicoba.
    pub(super) fn reachable(&self, ids: Vec<usize>) -> Vec<usize> {
        ids.into_iter().filter(|&i| self.units[i].body.as_ref().is_none_or(|b| !b.has(Fault::Link))).collect()
    }

    pub(super) fn land_unit(&mut self, i: usize) {
        let u = &mut self.units[i];
        if u.task == Task::Show && u.tel.armed {
            u.task = Task::Land(u.tel.pos);
            if let Some(m) = &mut u.mav {
                m.next_cmd = 0.0;
            }
        }
    }

    pub(super) fn onboard(&self) -> bool {
        self.link.is_some() && self.exec == Exec::Onboard
    }

    pub(super) fn abort_countdown(&mut self, why: &str) {
        self.phase = Phase::Standby;
        self.start_gps = None;
        self.start_wall = None;
        self.authorized = false;
        for u in &mut self.units {
            if let Some(b) = &mut u.body {
                b.armed = false;
            }
            if let (Some(m), Some(l)) = (&mut u.mav, &mut self.link) {
                if self.exec == Exec::Onboard {
                    l.send(m.sys, &mav::param_set(m.sys, "SHOW_CMD", 0.0));
                    l.send(m.sys, &mav::param_set(m.sys, "SHOW_AUTH", 0.0));
                }
                l.send(m.sys, &mav::arm(m.sys, false, false));
                m.was_guided = false;
            }
            if u.task != Task::Down {
                u.task = Task::Ground;
            }
        }
        self.alert("warning", format!("Hitung mundur dihentikan: {why}"));
    }

    pub(super) fn upload(&mut self) -> Result<(), String> {
        let show = self.show.clone().ok_or("Muat pertunjukan dulu")?;
        if self.phase != Phase::Standby {
            return Err("Data hanya bisa dikirim saat siaga".into());
        }
        if !self.venue_ok {
            return Err("Setujui lokasi dulu".into());
        }
        if self.link.is_some() {
            let ready: Vec<usize> =
                (0..self.units.len()).filter(|&i| self.units[i].mav.as_ref().is_some_and(|m| m.has_position)).collect();
            if ready.len() < show.n {
                return Err(format!("Perlu {} drone dengan posisi GNSS, baru ada {}", show.n, ready.len()));
            }
            // Setiap landasan mendapat drone terdekat yang belum terpakai.
            let mut pairs: Vec<(f64, usize, usize)> = vec![];
            for s in 0..show.n {
                let h = show.home(s);
                for &u in &ready {
                    let p = self.units[u].tel.pos;
                    pairs.push(((p[0] - h[0]).hypot(p[1] - h[1]), s, u));
                }
            }
            pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut taken = vec![false; self.units.len()];
            self.map = vec![None; show.n];
            for (_, s, u) in pairs {
                if self.map[s].is_none() && !taken[u] {
                    self.map[s] = Some(u);
                    taken[u] = true;
                }
            }
        }
        if self.onboard() {
            return self.upload_onboard(&show);
        }
        let now = self.now;
        for (s, u) in self.map.clone().into_iter().enumerate() {
            if let Some(u) = u {
                // Sim: a staged transfer is pretended. Streaming: nothing is
                // stored on the drone; the slot is only paired with it.
                let wait = if self.link.is_some() { 0.0 } else { 0.5 + 2.5 * s as f64 / show.n as f64 };
                self.units[u].loaded_at = Some(now + wait);
            }
        }
        let text = if self.link.is_some() {
            format!("{} drone dipasangkan ke landasannya (mode streaming: tidak ada data yang disimpan di drone)", show.n)
        } else {
            format!("Simulasi pengiriman data ke {} drone", show.n)
        };
        self.alert("info", text);
        Ok(())
    }

    /// Writes every drone's own show file over MAVFTP. A drone counts as
    /// loaded only after the autopilot's CRC of the stored file matches.
    fn upload_onboard(&mut self, show: &Arc<Show>) -> Result<(), String> {
        use rayon::prelude::*;
        let px4: Vec<String> = self.map.iter().flatten().filter_map(|&u| {
            let m = self.units[u].mav.as_ref()?;
            (m.pilot == Pilot::Px4).then(|| self.units[u].id.clone())
        }).collect();
        if !px4.is_empty() {
            return Err(format!("Mode onboard butuh ArduPilot dengan pemutar Lua; drone {} memakai PX4", px4.join(", ")));
        }
        let anchor = show_core::track::Anchor {
            lat_e7: (show.venue.lat * 1e7).round() as i32,
            lon_e7: (show.venue.lon * 1e7).round() as i32,
            heading: show.venue.heading as f32,
        };
        let files: Vec<(usize, Vec<u8>, [f64; 2])> = (0..show.n)
            .into_par_iter()
            .map(|s| {
                let (track, _) = crate::export::track_of(show, s, 0.02);
                (s, show_core::track::encode_onboard(s as u32, &anchor, &track), track.max_jerk())
            })
            .collect();
        // The player flies the fitted keys, whose jerk can exceed the design's.
        for (_, _, j) in &files {
            self.needs[5] = self.needs[5].max((j[0] * 10.0).ceil() / 10.0);
            self.needs[6] = self.needs[6].max((j[1] * 10.0).ceil() / 10.0);
        }
        let bytes: usize = files.iter().map(|f| f.1.len()).sum();
        for (s, file, _) in files {
            if let Some(u) = self.map[s] {
                let unit = &mut self.units[u];
                unit.loaded_at = None;
                if let Some(m) = &mut unit.mav {
                    m.upload = Some(ftp::Upload::new(ONBOARD_PATH, Arc::new(file)));
                }
            }
        }
        self.alert("info", format!("Mengunggah berkas pertunjukan lewat MAVFTP ke {} drone ({:.1} MB)", show.n, bytes as f64 / 1e6));
        Ok(())
    }
}
