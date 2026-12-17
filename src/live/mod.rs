//! Operator: tahap persiapan, jam pertunjukan, kendali armada, dan failsafe.
//!
//! Semua aturan keselamatan ditegakkan di sini, bukan di antarmuka. `tick`
//! hanya bergantung pada `dt` sehingga seluruh alur bisa diuji tanpa menunggu.

pub mod mav;
pub mod sim;

use crate::choreo::{assign::assign, bake::{Show, quickest}, closest_pair, cruise, lerp3, validate::Report};
use crate::model::{Limits, V3};
use mav::{Link, Msg, Pilot};
use mavlink::dialects::ardupilotmega::{GpsFixType, MavAutopilot, MavModeFlag, MavResult, MavSysStatusSensor};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sim::{Body, Fault};
use std::{collections::{BTreeMap, HashMap, VecDeque}, sync::Arc, time::{SystemTime, UNIX_EPOCH}};

pub const CHECKLIST: [(&str, &str); 6] = [
    ("area", "Area landasan dan zona jatuh steril dari orang"),
    ("permit", "Izin terbang dan NOTAM berlaku untuk waktu ini"),
    ("weather", "Angin, hujan, dan jarak pandang dalam batas"),
    ("radio", "Spektrum radio dipindai, tidak ada interferensi"),
    ("hardware", "Baterai terkunci, baling-baling terpasang benar"),
    ("crew", "Pilot keselamatan dan petugas lapangan siaga"),
];
const LINK_TIMEOUT: f64 = 3.0;
const LAND_SPEED: f64 = 1.5;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Phase {
    Standby,
    Countdown,
    Running,
    Returning,
    Finished,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Task {
    Ground,
    Show,
    /// Mendarat lurus ke bawah; berisi titik acuan yang terus diturunkan.
    Land(V3),
    Landed,
    /// Motor dimatikan paksa atau jatuh.
    Down,
    /// Mode diubah dari luar: pilot atau failsafe autopilot memegang kendali.
    Manual,
}

#[derive(Clone, Debug, Default)]
struct Telemetry {
    pos: V3,
    vel: V3,
    battery: f64,
    fix: u8,
    sats: u8,
    armed: bool,
    mode: String,
    seen: f64,
    fault: Option<String>,
}

struct MavUnit {
    sys: u8,
    pilot: Pilot,
    guided: bool,
    was_guided: bool,
    airborne: bool,
    landing: bool,
    has_position: bool,
    next_cmd: f64,
    led: Option<[u8; 3]>,
    led_at: f64,
    /// Parameter di `PARAMS` yang sudah dijawab.
    params: [bool; 2],
    asked_rates: f64,
}

struct Unit {
    id: String,
    tel: Telemetry,
    body: Option<Body>,
    mav: Option<MavUnit>,
    task: Task,
    /// Waktu data pertunjukan selesai dimuat ke unit ini.
    loaded_at: Option<f64>,
    deviation: f64,
    gnss_bad_since: Option<f64>,
    off_since: Option<f64>,
}

struct Return {
    from: Vec<V3>,
    air: Vec<V3>,
    pad: Vec<V3>,
    legs: [(f64, f64); 2],
    t: f64,
}

impl Return {
    fn at(&self, i: usize, t: f64) -> V3 {
        let [(d1, r1), (d2, r2)] = self.legs;
        if t < d1 {
            lerp3(&self.from[i], &self.air[i], cruise(r1, t / d1))
        } else {
            lerp3(&self.air[i], &self.pad[i], cruise(r2, (t - d1) / d2))
        }
    }
    fn duration(&self) -> f64 {
        self.legs[0].0 + self.legs[1].0
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Alert {
    pub id: u64,
    pub time: u64,
    pub show_time: f64,
    pub level: &'static str,
    pub text: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "cmd", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Command {
    Backend { kind: BackendKind, #[serde(default)] bind: String },
    ApproveVenue { ok: bool },
    Upload,
    Check { id: String, ok: bool },
    Authorize { ok: bool },
    Start { countdown: f64 },
    Cancel,
    Hold,
    Resume,
    Return,
    Land { units: Option<Vec<usize>> },
    Kill { units: Option<Vec<usize>>, confirm: String },
    Reset,
    AckAlerts,
    Inject { fault: Fault, units: Vec<usize> },
    ClearFaults,
    Wind { speed: f64 },
    Policy { auto_hold: bool },
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum BackendKind {
    Sim,
    Mavlink,
}

/// Parameter ArduPilot yang menentukan lampu dan perilaku saat tautan putus.
const PARAMS: [&str; 2] = ["NTF_LED_OVERRIDE", "FS_GCS_ENABLE"];
const PX4_LED: &str = "PX4 tidak mengenal perintah lampu MAVLink, warna pertunjukan tidak akan tampil";

struct News {
    kind: &'static str,
    unit: usize,
    level: &'static str,
    text: String,
}

pub struct Live {
    /// Kabar dari drone yang baru terhubung, diringkas tiap detik.
    arrivals: Vec<News>,
    now: f64,
    show: Option<Arc<Show>>,
    show_ok: bool,
    pub revision: u64,
    link: Option<Link>,
    units: Vec<Unit>,
    /// slot pertunjukan -> indeks unit
    map: Vec<Option<usize>>,
    phase: Phase,
    clock: f64,
    rate: f64,
    holding: bool,
    return_pending: bool,
    plan: Option<Return>,
    countdown: f64,
    venue_ok: bool,
    checks: BTreeMap<String, bool>,
    authorized: bool,
    auto_hold: bool,
    wind: f64,
    alerts: VecDeque<Alert>,
    next_alert: u64,
    active: HashMap<String, f64>,
    closest: Option<(f64, usize, usize)>,
    slow: f64,
    stream: f64,
    beat: f64,
}

impl Default for Live {
    fn default() -> Self {
        Self::new()
    }
}

impl Live {
    pub fn new() -> Self {
        Self {
            now: 0.0, show: None, show_ok: false, revision: 0, link: None, units: vec![], map: vec![],
            phase: Phase::Standby, clock: 0.0, rate: 0.0, holding: false, return_pending: false, plan: None,
            countdown: 0.0, venue_ok: false, checks: BTreeMap::new(), authorized: false, auto_hold: true,
            wind: 2.0, alerts: VecDeque::new(), next_alert: 1, arrivals: vec![], active: HashMap::new(), closest: None,
            slow: 0.0, stream: 0.0, beat: 0.0,
        }
    }

    pub fn phase(&self) -> Phase {
        self.phase
    }

    pub fn busy(&self) -> bool {
        !self.idle()
    }

    fn idle(&self) -> bool {
        matches!(self.phase, Phase::Standby | Phase::Finished) && !self.units.iter().any(|u| u.tel.armed)
    }

    fn alert(&mut self, level: &'static str, text: impl Into<String>) {
        let time = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
        self.alerts.push_back(Alert { id: self.next_alert, time, show_time: self.clock, level, text: text.into() });
        self.next_alert += 1;
        if self.alerts.len() > 500 {
            self.alerts.pop_front();
        }
    }

    /// Alert sekali per kejadian; boleh muncul lagi setelah 20 detik.
    fn alert_once(&mut self, key: String, level: &'static str, text: String) {
        if self.active.get(&key).is_none_or(|&t| self.now - t > 20.0) {
            self.active.insert(key, self.now);
            self.alert(level, text);
        }
    }

    /// Menampung peringatan per drone supaya yang sejenis bisa diringkas.
    fn note(&mut self, news: &mut Vec<News>, kind: &'static str, unit: usize, level: &'static str, text: String) {
        let key = format!("{kind}{unit}");
        if self.active.get(&key).is_none_or(|&t| self.now - t > 20.0) {
            self.active.insert(key, self.now);
            news.push(News { kind, unit, level, text });
        }
    }

    /// Gangguan massal tidak boleh menenggelamkan catatan penting lain.
    fn report(&mut self, news: Vec<News>) {
        let mut kinds: Vec<&str> = news.iter().map(|n| n.kind).collect();
        kinds.sort();
        kinds.dedup();
        for kind in kinds {
            let same: Vec<&News> = news.iter().filter(|n| n.kind == kind).collect();
            let ids: Vec<String> = same.iter().map(|n| self.units[n.unit].id.clone()).collect();
            if same.len() > 4 {
                let text = format!("{} drone: {} ({}, dan {} lainnya)", ids.len(), same[0].text, ids[..3].join(", "), ids.len() - 3);
                self.alert(same[0].level, text);
            } else {
                for (n, id) in same.iter().zip(ids) {
                    self.alert(n.level, format!("Drone {id}: {}", n.text));
                }
            }
        }
    }

    pub fn load(&mut self, show: Arc<Show>, report: &Report, revision: u64) -> Result<(), String> {
        if !self.idle() {
            return Err("Pertunjukan masih berjalan. Daratkan armada sebelum memuat yang baru.".into());
        }
        self.show_ok = report.safe;
        self.revision = revision;
        self.venue_ok = false;
        self.checks.clear();
        self.show = Some(show.clone());
        self.map = vec![None; show.n];
        self.rewind();
        if self.link.is_none() {
            self.spawn();
        }
        self.alert("info", format!("\"{}\" dimuat untuk {} drone", show.name, show.n));
        Ok(())
    }

    fn spawn(&mut self) {
        let Some(show) = &self.show else { return };
        self.arrivals.clear();
        self.units = (0..show.n)
            .map(|i| Unit {
                id: format!("{:03}", i + 1),
                tel: Telemetry { pos: show.home(i), seen: self.now, mode: "SIAGA".into(), ..Default::default() },
                body: Some(Body::new(i, show.home(i))),
                mav: None,
                task: Task::Ground,
                loaded_at: None,
                deviation: 0.0,
                gnss_bad_since: None,
                off_since: None,
            })
            .collect();
        self.map = (0..show.n).map(Some).collect();
    }

    fn rewind(&mut self) {
        self.phase = Phase::Standby;
        self.clock = 0.0;
        self.rate = 0.0;
        self.holding = false;
        self.return_pending = false;
        self.plan = None;
        self.authorized = false;
        self.active.clear();
        self.closest = None;
        for u in &mut self.units {
            u.task = Task::Ground;
            u.loaded_at = None;
            u.off_since = None;
            if let Some(m) = &mut u.mav {
                (m.airborne, m.landing, m.was_guided) = (false, false, false);
            }
        }
    }

    // ---------------------------------------------------------------- perintah

    pub fn command(&mut self, c: Command) -> Result<(), String> {
        let flying = matches!(self.phase, Phase::Running | Phase::Returning);
        match c {
            Command::Backend { kind, bind } => {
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
                    Some(l) => format!("Menunggu drone MAVLink di UDP {}", l.bind),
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
                if self.phase != Phase::Running || self.return_pending {
                    return Err("Hanya pertunjukan yang sedang berjalan yang bisa ditahan".into());
                }
                if !self.holding {
                    self.holding = true;
                    self.alert("warning", "Pertunjukan ditahan, armada melambat serempak");
                }
            }
            Command::Resume => {
                if self.phase != Phase::Running || !self.holding || self.return_pending {
                    return Err("Pertunjukan tidak sedang ditahan".into());
                }
                self.holding = false;
                self.alert("info", "Pertunjukan dilanjutkan");
            }
            Command::Return => {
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

    fn select(&self, units: Option<Vec<usize>>) -> Result<Vec<usize>, String> {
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
    fn reachable(&self, ids: Vec<usize>) -> Vec<usize> {
        ids.into_iter().filter(|&i| self.units[i].body.as_ref().is_none_or(|b| !b.has(Fault::Link))).collect()
    }

    fn land_unit(&mut self, i: usize) {
        let u = &mut self.units[i];
        if u.task == Task::Show && u.tel.armed {
            u.task = Task::Land(u.tel.pos);
            if let Some(m) = &mut u.mav {
                m.next_cmd = 0.0;
            }
        }
    }

    fn abort_countdown(&mut self, why: &str) {
        self.phase = Phase::Standby;
        self.authorized = false;
        for u in &mut self.units {
            if let Some(b) = &mut u.body {
                b.armed = false;
            }
            if let (Some(m), Some(l)) = (&mut u.mav, &mut self.link) {
                l.send(m.sys, &mav::arm(m.sys, false, false));
                m.was_guided = false;
            }
            if u.task != Task::Down {
                u.task = Task::Ground;
            }
        }
        self.alert("warning", format!("Hitung mundur dihentikan: {why}"));
    }

    fn upload(&mut self) -> Result<(), String> {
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
        let now = self.now;
        for (s, u) in self.map.clone().into_iter().enumerate() {
            if let Some(u) = u {
                // Simulasi pengiriman bertahap lewat satu kanal radio.
                let wait = if self.link.is_some() { 0.0 } else { 0.5 + 2.5 * s as f64 / show.n as f64 };
                self.units[u].loaded_at = Some(now + wait);
            }
        }
        self.alert("info", format!("Mengirim data pertunjukan ke {} drone", show.n));
        Ok(())
    }

    // ------------------------------------------------------------------ tahap

    fn needed_battery(&self) -> f64 {
        let min = self.show.as_ref().map_or(0.0, |s| s.duration() / 60.0);
        (25.0 + min * 4.5).min(95.0)
    }

    fn problem(&self, slot: usize) -> Option<String> {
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
        let sending = self.map.iter().flatten().any(|&u| self.units[u].loaded_at.is_some());
        add(
            "upload", "Kirim data",
            if loaded == show.n { "ok" } else if sending { "wait" } else { "todo" },
            format!("{loaded} dari {} drone menerima", show.n),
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

    // ------------------------------------------------------------------ putaran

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

    fn advance(&mut self, dt: f64) {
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
                    self.countdown -= dt;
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

    fn launch(&mut self) {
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
    fn settle(&mut self, timeline_done: bool) {
        let mut gone = vec![];
        for u in &mut self.units {
            let low = u.tel.pos[2] < 0.3;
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
    fn plan_return(&mut self) {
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

    /// Posisi, kecepatan, dan warna yang diminta untuk sebuah slot.
    fn wanted(&self, slot: usize) -> (V3, V3, [u8; 3]) {
        let Some(show) = &self.show else { return ([0.0; 3], [0.0; 3], [0; 3]) };
        if let Some(p) = &self.plan {
            let (a, b) = (p.at(slot, p.t), p.at(slot, p.t + 0.1));
            return (a, std::array::from_fn(|k| (b[k] - a[k]) / 0.1), [255, 190, 90]);
        }
        let own = self.map[slot].and_then(|u| self.units[u].body.as_ref()).and_then(|b| b.own_clock);
        let (t, rate) = own.map_or((self.clock, self.rate), |t| (t, 1.0));
        let v = show.velocity(t, slot).map(|v| v * rate);
        (show.sample(t, slot), v, show.color(t, slot))
    }

    fn drive(&mut self, dt: f64) {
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
        for i in 0..self.units.len() {
            let goal = match (self.units[i].task, slot_of[i]) {
                (Task::Show, Some(s)) if flying => {
                    let (p, v, _) = self.wanted(s);
                    Some((p, v))
                }
                (Task::Land(mut p), _) => {
                    p[2] = (p[2] - LAND_SPEED * dt).max(-0.5);
                    self.units[i].task = Task::Land(p);
                    Some((p, [0.0, 0.0, -LAND_SPEED]))
                }
                _ => None,
            };
            let (now, wind) = (self.now, self.wind);
            let u = &mut self.units[i];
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
                Some((p, _)) if u.task == Task::Show => {
                    (0..3).map(|k| (p[k] - u.tel.pos[k]).powi(2)).sum::<f64>().sqrt()
                }
                _ => 0.0,
            };
            if u.mav.is_some() {
                self.drive_mav(i, slot_of[i], send_now);
            }
        }
    }

    fn drive_mav(&mut self, i: usize, slot: Option<usize>, send_now: bool) {
        let wanted = slot.map(|s| self.wanted(s));
        let (now, phase, countdown) = (self.now, self.phase, self.countdown);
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
                if m.was_guided && !m.guided && !m.landing {
                    u.task = Task::Manual;
                    let text = format!("Drone {} keluar dari kendali pertunjukan (mode {})", u.id, u.tel.mode);
                    self.alert("critical", text);
                    return;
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

    fn receive(&mut self) {
        let Some(link) = &mut self.link else { return };
        let inbox = link.poll();
        let now = self.now;
        let venue = self.show.as_ref().map(|s| s.venue.clone());
        let mut notes: Vec<(&'static str, String)> = vec![];
        let mut params: Vec<(usize, &'static str, &'static str)> = vec![];
        for (sys, msg) in inbox {
            let found = self.units.iter().position(|u| u.mav.as_ref().is_some_and(|m| m.sys == sys));
            let i = match (found, &msg) {
                (Some(i), _) => i,
                (None, Msg::HEARTBEAT(h)) if h.autopilot != MavAutopilot::MAV_AUTOPILOT_INVALID => {
                    let pilot = if h.autopilot == MavAutopilot::MAV_AUTOPILOT_PX4 { Pilot::Px4 } else { Pilot::ArduPilot };
                    self.units.push(Unit {
                        id: format!("{sys:03}"),
                        tel: Telemetry { battery: 0.0, ..Default::default() },
                        body: None,
                        mav: Some(MavUnit {
                            sys, pilot, guided: false, was_guided: false, airborne: false, landing: false,
                            has_position: false, next_cmd: 0.0, led: None, led_at: 0.0, params: [false; 2], asked_rates: f64::NEG_INFINITY,
                        }),
                        task: Task::Ground,
                        loaded_at: None,
                        deviation: 0.0,
                        gnss_bad_since: None,
                        off_since: None,
                    });
                    let name = if pilot == Pilot::Px4 { "terhubung (PX4)" } else { "terhubung (ArduPilot)" };
                    params.push((self.units.len() - 1, "join", name));
                    if pilot == Pilot::Px4 {
                        params.push((self.units.len() - 1, "px4led", PX4_LED));
                    }
                    self.units.len() - 1
                }
                _ => continue,
            };
            let u = &mut self.units[i];
            let Some(m) = &mut u.mav else { continue };
            u.tel.seen = now;
            match msg {
                Msg::HEARTBEAT(h) => {
                    u.tel.armed = h.base_mode.contains(MavModeFlag::MAV_MODE_FLAG_SAFETY_ARMED);
                    (u.tel.mode, m.guided) = mav::mode_name(m.pilot, h.custom_mode);
                }
                Msg::GLOBAL_POSITION_INT(g) => {
                    if let Some(v) = venue.as_ref().filter(|v| v.is_set()) {
                        let (x, y) = v.from_gps(g.lat as f64 / 1e7, g.lon as f64 / 1e7);
                        u.tel.pos = [x, y, g.relative_alt as f64 / 1000.0];
                        let h = v.heading.to_radians();
                        let (n, e) = (g.vx as f64 / 100.0, g.vy as f64 / 100.0);
                        u.tel.vel = [e * h.cos() - n * h.sin(), n * h.cos() + e * h.sin(), -(g.vz as f64) / 100.0];
                        m.has_position = true;
                    }
                }
                Msg::GPS_RAW_INT(g) => {
                    u.tel.fix = match g.fix_type {
                        GpsFixType::GPS_FIX_TYPE_NO_GPS => 0,
                        GpsFixType::GPS_FIX_TYPE_NO_FIX => 1,
                        GpsFixType::GPS_FIX_TYPE_2D_FIX => 2,
                        GpsFixType::GPS_FIX_TYPE_3D_FIX => 3,
                        GpsFixType::GPS_FIX_TYPE_DGPS => 4,
                        GpsFixType::GPS_FIX_TYPE_RTK_FLOAT => 5,
                        _ => 6,
                    };
                    u.tel.sats = if g.satellites_visible == 255 { 0 } else { g.satellites_visible };
                }
                Msg::SYS_STATUS(s) => {
                    u.tel.battery = s.battery_remaining.max(0) as f64;
                    let pre = MavSysStatusSensor::MAV_SYS_STATUS_PREARM_CHECK;
                    let failing = s.onboard_control_sensors_enabled.contains(pre)
                        && !s.onboard_control_sensors_health.contains(pre);
                    if !failing {
                        u.tel.fault = None;
                    } else if u.tel.fault.is_none() {
                        u.tel.fault = Some("Pemeriksaan autopilot belum lolos".into());
                    }
                }
                Msg::STATUSTEXT(s) => {
                    let text = s.text.to_str().unwrap_or("").trim().to_string();
                    if text.starts_with("PreArm") || text.starts_with("Preflight") {
                        u.tel.fault = Some(text);
                    } else if (s.severity as u8) <= 3 && !text.is_empty() {
                        notes.push(("warning", format!("Drone {}: {text}", u.id)));
                    }
                }
                Msg::PARAM_VALUE(p) => {
                    let name = p.param_id.to_str().unwrap_or("");
                    if let Some(k) = PARAMS.iter().position(|n| *n == name) {
                        let known = std::mem::replace(&mut m.params[k], true);
                        if !known && k == 0 && p.param_value != 1.0 {
                            params.push((i, "led", "lampu tidak akan menyala, atur NTF_LED_OVERRIDE ke 1"));
                        } else if !known && k == 1 && p.param_value == 0.0 {
                            params.push((i, "gcs", "akan terus melayang bila tautan putus, atur FS_GCS_ENABLE"));
                        }
                    }
                }
                Msg::COMMAND_ACK(a) => {
                    if !matches!(a.result, MavResult::MAV_RESULT_ACCEPTED | MavResult::MAV_RESULT_IN_PROGRESS)
                        && a.command != mavlink::dialects::ardupilotmega::MavCmd::MAV_CMD_SET_MESSAGE_INTERVAL
                    {
                        notes.push(("warning", format!("Drone {} menolak {:?}: {:?}", u.id, a.command, a.result)));
                    }
                }
                _ => {}
            }
        }
        for (level, text) in notes {
            self.alert_once(text.clone(), level, text);
        }
        for (i, kind, text) in params {
            let level = if kind == "join" { "info" } else { "warning" };
            self.arrivals.push(News { kind, unit: i, level, text: text.into() });
        }
    }

    /// Pemantauan 5 kali per detik selama terbang.
    fn watch(&mut self) {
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

    // ------------------------------------------------------------------ laporan

    fn state_code(&self, u: &Unit) -> u8 {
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
        let units: Vec<Value> = self
            .units
            .iter()
            .enumerate()
            .map(|(i, u)| {
                json!({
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
                    "problem": slots[i].filter(|_| problems && u.loaded_at.is_some()).and_then(|s| self.problem(s)),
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
            "alerts": alerts,
        })
    }

    /// Bingkai biner: jam f32, lalu per drone x, y, z (f32) dan r, g, b, status.
    pub fn frame(&self) -> Vec<u8> {
        let mut slots = vec![None; self.units.len()];
        for (s, u) in self.map.iter().enumerate() {
            if let Some(u) = u {
                slots[*u] = Some(s);
            }
        }
        let mut out = Vec::with_capacity(4 + self.units.len() * 16);
        out.extend((self.clock as f32).to_le_bytes());
        for (i, u) in self.units.iter().enumerate() {
            for k in 0..3 {
                out.extend((u.tel.pos[k] as f32).to_le_bytes());
            }
            let c = match (u.task, slots[i]) {
                (Task::Show, Some(s)) => self.wanted(s).2,
                (Task::Land(_) | Task::Manual, _) => [255, 40, 30],
                _ => [0; 3],
            };
            out.extend(c);
            out.push(self.state_code(u));
        }
        out
    }

    pub fn log(&self) -> Vec<Alert> {
        self.alerts.iter().cloned().collect()
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Stage {
    pub id: &'static str,
    pub label: &'static str,
    /// ok | todo | wait | error
    pub status: &'static str,
    pub detail: String,
}

#[cfg(test)]
mod tests;
