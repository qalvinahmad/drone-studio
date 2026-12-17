//! Readiness stages shown to the operator; authorization requires all of them.

use super::*;

impl Live {

    pub(super) fn needed_battery(&self) -> f64 {
        let min = self.show.as_ref().map_or(0.0, |s| s.duration() / 60.0);
        (25.0 + min * 4.5).min(95.0)
    }

    pub(super) fn problem(&self, slot: usize) -> Option<String> {
        let Some(i) = self.map[slot] else { return Some("Landasan belum punya drone".into()) };
        let (u, show) = (&self.units[i], self.show.as_ref()?);
        let t = &u.tel;
        if u.task == Task::Down {
            return Some("Motor dimatikan".into());
        }
        if self.now - t.seen > LINK_TIMEOUT {
            return Some("Tautan terputus".into());
        }
        if t.fix < 3 {
            return Some("GNSS belum mengunci".into());
        }
        if t.sats < 10 {
            return Some(format!("Hanya {} satelit", t.sats));
        }
        if t.battery < self.needed_battery() {
            return Some(format!("Baterai {:.0}%, perlu {:.0}%", t.battery, self.needed_battery()));
        }
        if let Some(f) = &t.fault {
            return Some(f.clone());
        }
        if let Some(m) = u.mav.as_ref().filter(|m| m.pilot == Pilot::ArduPilot) {
            if m.ekf_ok != Some(true) {
                return Some("Autopilot belum punya estimasi posisi (EKF)".into());
            }
            for (k, (new, what, old_scale)) in MOTION_PARAMS.iter().enumerate() {
                let have = if m.params[*new] {
                    m.values[*new] as f64
                } else if m.params[new + 1] {
                    m.values[new + 1] as f64 / old_scale
                } else {
                    return Some(format!("Menunggu parameter {} dari autopilot", PARAMS[*new]));
                };
                let need = self.needs[k];
                if have + 1e-3 < need {
                    let name = if m.params[*new] { PARAMS[*new] } else { PARAMS[new + 1] };
                    return Some(format!("Batas {what} autopilot {have:.1} (parameter {name}) di bawah kebutuhan pertunjukan {need:.1}"));
                }
            }
        }
        if self.onboard() {
            let st = u.mav.as_ref().and_then(|m| m.show_state);
            if st != Some(2) && !matches!(st, Some(3..=4)) {
                return Some(match st {
                    None => "Pemutar onboard belum menjawab (SHOW_STATE)".into(),
                    Some(-1) => "Pemutar onboard tidak menemukan berkas".into(),
                    Some(-2) | Some(-3) => "Pemutar onboard menolak berkas".into(),
                    Some(-4) => "Pemutar onboard: bukan di landasannya".into(),
                    Some(-5) => "Pemutar onboard: posisi belum tersedia".into(),
                    Some(7) => "Pemutar onboard membatalkan pertunjukan; reboot drone sebelum mencoba lagi".into(),
                    Some(s) => format!("Pemutar onboard berstatus {s}"),
                });
            }
        }
        let h = show.home(slot);
        let off = (t.pos[0] - h[0]).hypot(t.pos[1] - h[1]);
        (off > 2.0).then(|| format!("{off:.1} m dari landasannya"))
    }

    pub fn stages(&self) -> Vec<Stage> {
        let mut v = vec![];
        let mut add = |id, label, status, detail: String| v.push(Stage { id, label, status, detail });
        let Some(show) = &self.show else {
            add("show", "Pertunjukan", "todo", "Muat dari Studio".into());
            return v;
        };
        if self.show_ok {
            add("show", "Pertunjukan", "ok", format!("{} drone, {:.0} detik", show.n, show.duration()));
        } else {
            add("show", "Pertunjukan", "error", "Ada pelanggaran batas aman. Perbaiki di Studio.".into());
        }
        let venue = match (show.venue.is_set(), self.venue_ok) {
            (false, _) => ("error", "Koordinat lokasi belum diisi di Studio".into()),
            (true, false) => ("todo", format!("{:.5}, {:.5}, periksa lalu setujui", show.venue.lat, show.venue.lon)),
            _ => ("ok", format!("{:.5}, {:.5}, arah {:.0}°", show.venue.lat, show.venue.lon, show.venue.heading)),
        };
        add("venue", "Lokasi", venue.0, venue.1);
        let online = self.units.iter().filter(|u| self.now - u.tel.seen <= LINK_TIMEOUT).count();
        add("fleet", "Armada", if online >= show.n { "ok" } else { "wait" }, format!("{online} dari {} terhubung", show.n));
        let loaded = self.map.iter().flatten().filter(|&&u| self.units[u].loaded_at.is_some_and(|t| t <= self.now)).count();
        let sending = self.map.iter().flatten().any(|&u| {
            self.units[u].loaded_at.is_some() || self.units[u].mav.as_ref().is_some_and(|m| m.upload.is_some())
        });
        let (label, detail) = match (&self.link, self.exec) {
            (None, _) => ("Data onboard (simulasi)", format!("{loaded} dari {} drone (pengiriman disimulasikan)", show.n)),
            (Some(_), Exec::Stream) => (
                "Pasangkan drone",
                format!("{loaded} dari {} landasan punya drone. Mode streaming: setpoint dikirim 10x per detik, tidak ada data di drone", show.n),
            ),
            (Some(_), Exec::Onboard) => {
                let failed = self.map.iter().flatten().filter(|&&u| {
                    self.units[u].mav.as_ref().and_then(|m| m.upload.as_ref()).is_some_and(|up| matches!(up.outcome, ftp::Outcome::Failed(_)))
                }).count();
                let more = if failed > 0 { format!(", {failed} gagal (kirim ulang)") } else { String::new() };
                ("Unggah onboard", format!("{loaded} dari {} drone terverifikasi CRC lewat MAVFTP{more}", show.n))
            }
        };
        let failed = self.onboard() && self.map.iter().flatten().any(|&u| {
            self.units[u].mav.as_ref().and_then(|m| m.upload.as_ref()).is_some_and(|up| matches!(up.outcome, ftp::Outcome::Failed(_)))
        });
        add(
            "upload", label,
            if loaded == show.n { "ok" } else if failed { "error" } else if sending { "wait" } else { "todo" },
            detail,
        );
        let before = matches!(self.phase, Phase::Standby | Phase::Countdown);
        let bad: Vec<(usize, String)> = (0..if before { show.n } else { 0 }).filter_map(|s| self.problem(s).map(|p| (s, p))).collect();
        if loaded < show.n {
            add("preflight", "Pemeriksaan onboard", "todo", "Menunggu data terkirim".into());
        } else if let Some((s, p)) = bad.first() {
            let who = self.map[*s].map_or(format!("Slot {}", s + 1), |u| self.units[u].id.clone());
            let more = if bad.len() > 1 { format!(", dan {} lainnya", bad.len() - 1) } else { String::new() };
            add("preflight", "Pemeriksaan onboard", "error", format!("{who}: {p}{more}"));
        } else {
            add("preflight", "Pemeriksaan onboard", "ok", if before { "Semua drone siap" } else { "Lolos sebelum lepas landas" }.into());
        }
        let done = CHECKLIST.iter().filter(|c| self.checks.get(c.0) == Some(&true)).count();
        add(
            "checklist", "Pemeriksaan lapangan",
            if done == CHECKLIST.len() { "ok" } else { "todo" },
            format!("{done} dari {} selesai", CHECKLIST.len()),
        );
        add(
            "authorize", "Otorisasi",
            if self.authorized { "ok" } else { "todo" },
            if self.authorized { "Siap diluncurkan".into() } else { "Menunggu penanggung jawab".into() },
        );
        v
    }
}
