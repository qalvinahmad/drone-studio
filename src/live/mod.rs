//! Operator: tahap persiapan, jam pertunjukan, kendali armada, dan failsafe.
//!
//! Semua aturan keselamatan ditegakkan di sini, bukan di antarmuka. `tick`
//! hanya bergantung pada `dt` sehingga seluruh alur bisa diuji tanpa menunggu.

pub mod ftp;
pub mod mav;
pub mod sim;

mod command;
mod drive;
mod flight;
mod receive;
mod report;
mod stages;
mod watch;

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
/// How long a MAVLink drone may stay armed on the ground after landing
/// before the operator is warned (ArduCopter disarms in about 2.6 s).
const GROUND_ARMED_S: f64 = 10.0;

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
    params: [bool; 16],
    /// Nilai `PARAMS` yang sudah dijawab.
    values: [f32; 16],
    asked_rates: f64,
    /// MAVFTP transfer of this drone's show file (onboard mode).
    upload: Option<ftp::Upload>,
    /// SHOW_STATE as last reported by the onboard player.
    show_state: Option<i32>,
    next_param: f64,
    /// ArduPilot's EKF has an absolute horizontal position (EKF_STATUS_REPORT).
    /// GUIDED needs it to arm; the PREARM_CHECK bit is judged for the current
    /// mode and can pass without it.
    ekf_ok: Option<bool>,
    /// The drone's GPS clock minus ours, from SYSTEM_TIME, in seconds.
    clock_offset: Option<f64>,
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
    /// Since when a landed drone has stayed armed; NaN once the operator was told.
    armed_on_ground: Option<f64>,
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
    Backend { kind: BackendKind, #[serde(default)] bind: String, #[serde(default)] exec: Exec },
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

/// How a MAVLink fleet executes the show.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Exec {
    /// The station streams a setpoint to every drone 10 times a second.
    /// Needs a link that carries n x 10 messages per second: small fleets.
    #[default]
    Stream,
    /// Each drone plays its own trajectory (`onboard/show_player.lua`) from a
    /// file uploaded over MAVFTP; the station only sets the GPS start time.
    /// ArduPilot only.
    Onboard,
}

/// Where the onboard player looks first (SD card root on ChibiOS boards).
pub const ONBOARD_PATH: &str = "/APM/show.dstr";

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum BackendKind {
    Sim,
    Mavlink,
}

/// Parameter ArduPilot yang menentukan lampu dan perilaku saat tautan putus,
/// lalu batas gerak GUIDED: setiap batas sebagai pasangan (nama baru, nama
/// lama 4.6 ke bawah). ArduCopter membentuk setiap setpoint dengan batas ini;
/// bila lebih rendah dari kebutuhan pertunjukan, drone tertinggal lalu
/// melampaui (terukur di SITL: 3,6 m dengan jerk bawaan 5 m/dtk³).
const PARAMS: [&str; 16] = [
    "NTF_LED_OVERRIDE", "FS_GCS_ENABLE",
    "WP_SPD", "WPNAV_SPEED", "WP_SPD_UP", "WPNAV_SPEED_UP", "WP_SPD_DN", "WPNAV_SPEED_DN",
    "WP_ACC", "WPNAV_ACCEL", "WP_ACC_Z", "WPNAV_ACCEL_Z",
    "PSC_NE_JERK", "PSC_JERK_XY", "PSC_D_JERK", "PSC_JERK_Z",
];
/// (indeks nama baru di `PARAMS`, judul, pembagi nama lama) untuk setiap
/// batas gerak. WPNAV_* lama dalam cm; PSC_JERK_* lama sudah dalam m.
const MOTION_PARAMS: [(usize, &str, f64); 7] = [
    (2, "kecepatan mendatar", 100.0), (4, "kecepatan naik", 100.0), (6, "kecepatan turun", 100.0),
    (8, "percepatan mendatar", 100.0), (10, "percepatan tegak", 100.0),
    (12, "jerk mendatar", 1.0), (14, "jerk tegak", 1.0),
];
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
    exec: Exec,
    /// Start of the show as (GPS week, ms of week), onboard mode.
    start_gps: Option<(u32, u32)>,
    /// The same start as wall-clock seconds; in onboard mode the show clock
    /// follows it, because the drones count from GPS time, not from our ticks.
    start_wall: Option<f64>,
    /// Wall clock source. `false` (tests): derived from ticks only.
    pub(crate) real_time: bool,
    epoch: f64,
    /// Median of the drones' GPS clock offsets: the fleet's time is the
    /// reference, not this computer's clock (which may not be synchronised).
    gps_offset: Option<f64>,
    /// What the loaded show asks of the autopilot, in `MOTION_PARAMS` order.
    needs: [f64; 7],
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
            now: 0.0, show: None, show_ok: false, revision: 0, link: None, exec: Exec::Stream, start_gps: None, start_wall: None, real_time: true, epoch: unix_now(), gps_offset: None, needs: [0.0; 7], units: vec![], map: vec![],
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
        self.needs = [report.max_speed_xy, report.max_speed_z, report.max_speed_z, report.max_acceleration, report.max_acceleration, report.max_jerk, report.max_jerk];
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
                armed_on_ground: None,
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
        self.start_gps = None;
        self.start_wall = None;
        self.active.clear();
        self.closest = None;
        for u in &mut self.units {
            u.task = Task::Ground;
            u.loaded_at = None;
            u.off_since = None;
            if let Some(m) = &mut u.mav {
                (m.airborne, m.landing, m.was_guided) = (false, false, false);
                m.upload = None;
            }
        }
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

/// GPS week and milliseconds of week for a Unix time in seconds.
/// GPS time runs ahead of UTC by the leap seconds since 1980 (18 since 2017).
pub fn gps_time(unix: f64) -> (u32, u32) {
    let gps = unix - 315_964_800.0 + 18.0;
    let week = (gps / 604_800.0).floor();
    (week as u32, ((gps - week * 604_800.0) * 1000.0).round() as u32)
}

impl Live {
    /// Seconds since 1970, from the system clock or, in tests, from ticks.
    pub(super) fn wall(&self) -> f64 {
        let base = if self.real_time { unix_now() } else { self.epoch + self.now };
        base + self.gps_offset.unwrap_or(0.0)
    }
}

fn unix_now() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64())
}
