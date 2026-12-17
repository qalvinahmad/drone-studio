//! In-flight monitoring at 5 Hz: link, GNSS, battery, deviation, geofence, separation.

use super::*;

impl Live {
    /// Pemantauan 5 kali per detik selama terbang.
    pub(super) fn watch(&mut self) {
        let Some(show) = self.show.clone() else { return };
        if !matches!(self.phase, Phase::Running | Phase::Returning) {
            self.closest = None;
            return;
        }
        let l = &show.limits;
        let mut land = vec![];
        let mut news = vec![];
        let lost_text = if self.link.is_some() { "tautan terputus, mengikuti failsafe autopilot" } else { "tautan terputus, melanjutkan sesuai data onboard" };
        let mut gnss_new = 0;
        let mut flying = 0;
        let mut air = vec![];
        for i in 0..self.units.len() {
            let now = self.now;
            let u = &mut self.units[i];
            if !matches!(u.task, Task::Show | Task::Land(_) | Task::Manual) {
                continue;
            }
            flying += 1;
            let t = u.tel.clone();
            let bad = t.fix < 3 || t.sats < 8;
            match (bad, u.gnss_bad_since) {
                (true, None) => u.gnss_bad_since = Some(now),
                (false, _) => u.gnss_bad_since = None,
                _ => {}
            }
            gnss_new += usize::from(u.gnss_bad_since.is_some_and(|s| now - s < 10.0));
            let far = u.deviation > 4.0;
            match (far, u.off_since) {
                (true, None) => u.off_since = Some(now),
                (false, _) => u.off_since = None,
                _ => {}
            }
            let off_for = u.off_since.map_or(0.0, |s| now - s);
            let (dev, task) = (u.deviation, u.task);
            let lost = now - t.seen > LINK_TIMEOUT;
            if t.pos[2] > 1.0 && !lost {
                air.push((t.pos, i));
            }
            if lost {
                self.note(&mut news, "link", i, "critical", lost_text.into());
                continue;
            }
            if bad {
                self.note(&mut news, "gnss", i, "warning", "sinyal GNSS hilang".into());
            }
            if task != Task::Show {
                continue;
            }
            if let Some(f) = &t.fault {
                self.note(&mut news, "fault", i, "critical", f.to_string());
            }
            if t.battery < 10.0 {
                self.note(&mut news, "batland", i, "critical", format!("baterai {:.0}%, didaratkan otomatis", t.battery));
                land.push(i);
            } else if t.battery < 20.0 {
                self.note(&mut news, "bat", i, "warning", format!("baterai {:.0}%", t.battery));
            }
            if off_for > 1.0 {
                self.note(&mut news, "dev", i, "warning", format!("menyimpang {dev:.1} m dari jalurnya"));
            }
            if off_for > 1.0 && dev > 12.0 {
                self.note(&mut news, "devland", i, "critical", "terlalu jauh dari jalur, didaratkan otomatis".into());
                land.push(i);
            }
            if t.pos[0].hypot(t.pos[1]) > show.venue.radius || t.pos[2] > l.max_altitude + 5.0 {
                self.note(&mut news, "fence", i, "critical", "keluar geofence, didaratkan otomatis".into());
                land.push(i);
            }
        }
        self.report(news);
        for i in land {
            self.land_unit(i);
        }
        // Banyak drone kehilangan GNSS hampir bersamaan bukan kerusakan satuan.
        if gnss_new >= 2 && gnss_new * 10 >= flying {
            self.alert_once(
                "jam".into(), "critical",
                format!("Indikasi gangguan GNSS (jamming): {gnss_new} drone kehilangan sinyal bersamaan"),
            );
            if self.auto_hold && self.phase == Phase::Running && !self.holding {
                self.holding = true;
                self.alert("critical", "Pertunjukan ditahan otomatis. Pertimbangkan Pulang aman.");
            }
        }
        let pts: Vec<V3> = air.iter().map(|a| a.0).collect();
        self.closest = closest_pair(&pts).map(|(d, a, b)| (d, air[a].1, air[b].1));
        if let Some((d, a, b)) = self.closest.filter(|c| c.0 < l.min_distance * 0.7) {
            let (a, b) = (self.units[a].id.clone(), self.units[b].id.clone());
            self.alert_once(format!("near{a}-{b}"), "critical", format!("Drone {a} dan {b} hanya berjarak {d:.1} m"));
        }
    }
}
