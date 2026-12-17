use super::*;
use crate::{choreo::{bake::bake, validate::validate}, demo, model::*};
use mavlink::{MavHeader, MavlinkReader, MavlinkVersion, dialects::ardupilotmega::*};
use std::{collections::HashMap, net::UdpSocket};

const DT: f64 = 0.02;

fn small(n: usize) -> Project {
    let mut p = demo::project();
    p.drones = n;
    p.scenes.truncate(2);
    p
}

fn loaded(p: &Project) -> Live {
    let show = Arc::new(bake(p));
    let report = validate(&show);
    let mut l = Live::new();
    l.load(show, &report, 1).unwrap();
    l
}

fn run(l: &mut Live, secs: f64) {
    for _ in 0..(secs / DT) as usize {
        l.tick(DT);
    }
}

fn prepare(l: &mut Live) {
    l.command(Command::ApproveVenue { ok: true }).unwrap();
    l.command(Command::Upload).unwrap();
    for (id, _) in CHECKLIST {
        l.command(Command::Check { id: id.into(), ok: true }).unwrap();
    }
    run(l, 4.0);
    l.command(Command::Authorize { ok: true }).unwrap();
}

fn launch(l: &mut Live) {
    prepare(l);
    l.command(Command::Start { countdown: 10.0 }).unwrap();
    run(l, 10.2);
    assert_eq!(l.phase, Phase::Running, "{:?}", l.alerts);
}

/// Jalankan sampai selesai; kembalikan jarak terdekat yang pernah terjadi di udara.
fn finish(l: &mut Live, max: f64) -> f64 {
    let mut near = f64::INFINITY;
    for k in 0..(max / DT) as usize {
        l.tick(DT);
        if k % 5 == 0 {
            let air: Vec<V3> = l.units.iter().map(|u| u.body.as_ref().unwrap().pos).filter(|p| p[2] > 1.0).collect();
            near = near.min(closest_pair(&air).map_or(f64::INFINITY, |c| c.0));
        }
        if l.phase == Phase::Finished {
            return near;
        }
    }
    panic!("tidak selesai: {:?} {:?}", l.phase, l.alerts);
}

#[test]
fn gates_cannot_be_skipped() {
    let mut l = loaded(&small(9));
    assert!(l.command(Command::Start { countdown: 10.0 }).is_err());
    assert!(l.command(Command::Upload).is_err(), "lokasi belum disetujui");
    assert!(l.command(Command::Authorize { ok: true }).is_err());
    prepare(&mut l);
    // Syarat yang gugur mencabut otorisasi.
    l.command(Command::Check { id: "weather".into(), ok: false }).unwrap();
    run(&mut l, 0.1);
    assert!(!l.authorized);
    assert!(l.command(Command::Start { countdown: 10.0 }).is_err());
}

#[test]
fn unsafe_show_is_blocked() {
    let mut p = small(30);
    p.scenes[0].size = Some(6.0);
    let mut l = loaded(&p);
    l.command(Command::ApproveVenue { ok: true }).unwrap();
    l.command(Command::Upload).unwrap();
    for (id, _) in CHECKLIST {
        l.command(Command::Check { id: id.into(), ok: true }).unwrap();
    }
    run(&mut l, 4.0);
    assert!(l.command(Command::Authorize { ok: true }).is_err());
}

#[test]
fn full_simulated_flight() {
    let mut l = loaded(&small(60));
    launch(&mut l);
    let near = finish(&mut l, 400.0);
    assert!(near > 2.7, "jarak {near}");
    assert!(l.units.iter().all(|u| u.task == Task::Landed && !u.tel.armed));
    l.command(Command::Reset).unwrap();
    prepare(&mut l);
}

#[test]
fn fault_during_countdown_stops_launch() {
    let mut l = loaded(&small(9));
    prepare(&mut l);
    l.command(Command::Start { countdown: 10.0 }).unwrap();
    run(&mut l, 7.0);
    assert!(l.units[3].tel.armed);
    l.command(Command::Inject { fault: Fault::Gnss, units: vec![3] }).unwrap();
    run(&mut l, 1.0);
    assert_eq!(l.phase, Phase::Standby);
    assert!(l.units.iter().all(|u| !u.tel.armed));
}

#[test]
fn hold_resume_and_safe_return() {
    // Pulang aman harus bebas tabrakan dari titik mana pun, termasuk tengah transisi.
    for at in [2.0, 12.0, 22.0, 45.0] {
        let mut l = loaded(&small(80));
        l.command(Command::Wind { speed: 0.0 }).unwrap();
        launch(&mut l);
        run(&mut l, at);
        l.command(Command::Hold).unwrap();
        run(&mut l, 4.0);
        let t = l.clock;
        run(&mut l, 2.0);
        assert_eq!(l.clock, t, "jam berhenti saat ditahan");
        l.command(Command::Resume).unwrap();
        run(&mut l, 1.0);
        l.command(Command::Return).unwrap();
        let near = finish(&mut l, 200.0);
        assert!(near > 2.1, "pulang dari {at}: jarak {near}");
        assert!(l.units.iter().all(|u| u.task == Task::Landed));
    }
}

#[test]
fn mass_gnss_loss_holds_show_but_single_loss_does_not() {
    let mut l = loaded(&small(40));
    launch(&mut l);
    run(&mut l, 12.0);
    l.command(Command::Inject { fault: Fault::Gnss, units: vec![5] }).unwrap();
    run(&mut l, 1.0);
    assert!(!l.holding);
    l.command(Command::Inject { fault: Fault::Gnss, units: (6..14).collect() }).unwrap();
    run(&mut l, 1.0);
    assert!(l.holding);
    assert!(l.alerts.iter().any(|a| a.text.contains("jamming")));
    assert_eq!(l.alerts.iter().filter(|a| a.text.contains("sinyal GNSS hilang")).count(), 2, "{:?}", l.alerts);
    assert!(l.stages().iter().all(|s| s.status == "ok"), "tahap pra-terbang tidak dinilai ulang di udara");
}

#[test]
fn individual_failures_still_end_the_flight() {
    let mut l = loaded(&small(25));
    launch(&mut l);
    run(&mut l, 10.0);
    l.command(Command::Inject { fault: Fault::Motor, units: vec![0] }).unwrap();
    l.command(Command::Inject { fault: Fault::Link, units: vec![1] }).unwrap();
    l.command(Command::Inject { fault: Fault::Battery, units: vec![2] }).unwrap();
    l.command(Command::Inject { fault: Fault::Spoof, units: vec![3] }).unwrap();
    assert!(l.command(Command::Kill { units: Some(vec![4]), confirm: "".into() }).is_err());
    l.command(Command::Kill { units: Some(vec![4]), confirm: "MATIKAN".into() }).unwrap();
    assert!(l.command(Command::Backend { kind: BackendKind::Sim, bind: String::new(), exec: Exec::Stream }).is_err());
    for _ in 0..(400.0 / DT) as usize {
        l.tick(DT);
        if l.phase == Phase::Finished {
            break;
        }
    }
    assert_eq!(l.phase, Phase::Finished);
    assert_eq!(l.units[0].task, Task::Down);
    assert_eq!(l.units[4].task, Task::Down);
    assert_eq!(l.units[10].task, Task::Landed);
}

// ------------------------------------------------------------- MAVLink tiruan

/// A FAKE autopilot, not ArduPilot or PX4. It imitates the rules of theirs
/// that the engine depends on, as read from their sources: motors only arm
/// in the external-control mode, ArduCopter ignores setpoints on the ground,
/// PX4 refuses OFFBOARD without a setpoint stream, ArduPilot's MAVFTP server
/// (`ftp::fake::Server`). Passing these tests says the engine follows those
/// rules; it says nothing about how the real autopilots fly (that needs SITL
/// or hardware, which these tests do not use).
struct FakeAutopilot {
    sock: UdpSocket,
    sys: u8,
    px4: bool,
    custom: u32,
    armed: bool,
    home: (f64, f64),
    pos: V3,
    goal: Option<V3>,
    takeoff: Option<f64>,
    last_sp: f64,
    peak: f64,
    leds: usize,
    refuse_arm: bool,
    max_gap: f64,
    ftp: crate::live::ftp::fake::Server,
    params: HashMap<String, f32>,
    /// EKF has an absolute position (ArduPilot only).
    ekf: bool,
    /// Answers only the pre-4.7 WPNAV_* names.
    old_names: bool,
    /// The land detector misses the landing: stays armed on the ground.
    stays_armed: bool,
}

impl FakeAutopilot {
    fn new(sys: u8, px4: bool, to: std::net::SocketAddr, lat: f64, lon: f64) -> Self {
        let sock = UdpSocket::bind("127.0.0.1:0").unwrap();
        sock.connect(("127.0.0.1", to.port())).unwrap();
        sock.set_nonblocking(true).unwrap();
        Self { sock, sys, px4, custom: 0, armed: false, home: (lat, lon), pos: [0.0; 3], goal: None,
            takeoff: None, last_sp: -9.0, peak: 0.0, leds: 0, refuse_arm: false, max_gap: 0.0,
            ftp: Default::default(), params: HashMap::new(), ekf: true, old_names: false, stays_armed: false }
    }
    fn external(&self) -> bool {
        if self.px4 { self.custom >> 16 & 255 == 6 } else { self.custom == 4 }
    }
    fn send(&self, m: MavMessage) {
        let mut b = vec![];
        let h = MavHeader { system_id: self.sys as u32, component_id: 1, sequence: 0 };
        mavlink::write_versioned_msg(&mut b, MavlinkVersion::V2, h, &m).unwrap();
        self.sock.send(&b).unwrap();
    }
    fn step(&mut self, now: f64, dt: f64, report: bool, v: &Venue) {
        let mut buf = [0; 600];
        while let Ok(n) = self.sock.recv(&mut buf) {
            let Ok((h, m)) = MavlinkReader::new(&buf[..n]).read_any_message::<MavMessage>() else { continue };
            assert_eq!(h.system_id, 255);
            match m {
                MavMessage::COMMAND_LONG(c) => {
                    assert_eq!(c.target_system, self.sys);
                    match c.command {
                        MavCmd::MAV_CMD_DO_SET_MODE => {
                            if self.px4 {
                                if now - self.last_sp < 0.5 { self.custom = (c.param2 as u32) << 16; }
                            } else {
                                self.custom = c.param2 as u32;
                            }
                        }
                        MavCmd::MAV_CMD_COMPONENT_ARM_DISARM => {
                            if c.param1 == 1.0 {
                                if self.external() && !self.refuse_arm { self.armed = true; }
                            } else if self.pos[2] < 0.2 || c.param2 == 21196.0 {
                                self.armed = false;
                            }
                        }
                        MavCmd::MAV_CMD_NAV_TAKEOFF if !self.px4 && self.armed => self.takeoff = Some(c.param7 as f64),
                        MavCmd::MAV_CMD_NAV_LAND => {
                            self.custom = if self.px4 { 4 << 16 | 6 << 24 } else { 9 };
                        }
                        _ => {}
                    }
                }
                MavMessage::SET_POSITION_TARGET_GLOBAL_INT(s) => {
                    if self.last_sp > 0.0 && self.pos[2] > 2.0 && self.external() { self.max_gap = self.max_gap.max(now - self.last_sp); }
                    self.last_sp = now;
                    if self.px4 || self.pos[2] > 0.5 {
                        let (x, y) = v.from_gps(s.lat_int as f64 / 1e7, s.lon_int as f64 / 1e7);
                        self.goal = Some([x, y, s.alt as f64]);
                        self.takeoff = None;
                    }
                }
                MavMessage::PARAM_REQUEST_READ(p) => {
                    assert!(!self.px4);
                    let name = p.param_id.to_str().unwrap_or("").to_string();
                    // Stands in for the player: ready once its file is stored.
                    let value = if name == "SHOW_STATE" {
                        if self.ftp.files.contains_key(ONBOARD_PATH) { 2.0 } else { -1.0 }
                    } else {
                        match self.params.get(&name) {
                            Some(v) => *v,
                            // ArduPilot 4.7+ names; older names get no answer, as in real firmware.
                            None if name.starts_with("WPNAV_") || name.starts_with("PSC_JERK_") => return,
                            None if (name.starts_with("WP_") || name.ends_with("_JERK")) && self.old_names => return,
                            None if name.starts_with("WP_") => 10.0,
                            None if name.ends_with("_JERK") => 30.0,
                            None => 0.0,
                        }
                    };
                    self.send(MavMessage::PARAM_VALUE(PARAM_VALUE_DATA { param_id: p.param_id, param_value: value, ..PARAM_VALUE_DATA::DEFAULT }));
                }
                MavMessage::PARAM_SET(p) => {
                    self.params.insert(p.param_id.to_str().unwrap_or("").to_string(), p.param_value);
                }
                MavMessage::FILE_TRANSFER_PROTOCOL(f) => {
                    let req = crate::live::ftp::Packet::decode(&f.payload).unwrap();
                    let reply = self.ftp.handle(&req);
                    self.send(MavMessage::FILE_TRANSFER_PROTOCOL(FILE_TRANSFER_PROTOCOL_DATA {
                        target_network: 0, target_system: 255, target_component: 0, payload: reply.encode(),
                    }));
                }
                MavMessage::LED_CONTROL(l) => {
                    assert_eq!(l.custom_len, 3);
                    self.leds += 1;
                }
                _ => {}
            }
        }
        if self.armed {
            let landing = !self.external();
            let goal = if landing { [self.pos[0], self.pos[1], -1.0] }
                else if let Some(a) = self.takeoff { [self.pos[0], self.pos[1], a] }
                else { self.goal.unwrap_or(self.pos) };
            for k in 0..3 {
                let lim = if k == 2 { if landing { 1.0 } else { 4.0 } } else { 10.0 };
                self.pos[k] += ((goal[k] - self.pos[k]) * 2.5).clamp(-lim, lim) * dt;
            }
            self.pos[2] = self.pos[2].max(0.0);
            self.peak = self.peak.max(self.pos[2]);
            if landing && self.pos[2] < 0.05 && !self.stays_armed { self.armed = false; }
        }
        if report {
            let mut base = MavModeFlag::MAV_MODE_FLAG_CUSTOM_MODE_ENABLED;
            if self.armed { base |= MavModeFlag::MAV_MODE_FLAG_SAFETY_ARMED; }
            self.send(MavMessage::HEARTBEAT(HEARTBEAT_DATA {
                custom_mode: self.custom, mavtype: MavType::MAV_TYPE_QUADROTOR,
                autopilot: if self.px4 { MavAutopilot::MAV_AUTOPILOT_PX4 } else { MavAutopilot::MAV_AUTOPILOT_ARDUPILOTMEGA },
                base_mode: base, system_status: MavState::MAV_STATE_STANDBY, mavlink_version: 3,
            }));
            let (lat, lon) = v.to_gps(self.pos[0], self.pos[1]);
            self.send(MavMessage::GLOBAL_POSITION_INT(GLOBAL_POSITION_INT_DATA {
                lat: (lat * 1e7).round() as i32, lon: (lon * 1e7).round() as i32,
                relative_alt: (self.pos[2] * 1000.0) as i32, ..GLOBAL_POSITION_INT_DATA::DEFAULT
            }));
            self.send(MavMessage::GPS_RAW_INT(GPS_RAW_INT_DATA {
                fix_type: GpsFixType::GPS_FIX_TYPE_RTK_FIXED, satellites_visible: 20, ..GPS_RAW_INT_DATA::DEFAULT
            }));
            self.send(MavMessage::SYS_STATUS(SYS_STATUS_DATA { battery_remaining: 97, ..SYS_STATUS_DATA::DEFAULT }));
            if !self.px4 {
                // ArduPilot reports its EKF; GUIDED arming needs an absolute position.
                self.send(MavMessage::EKF_STATUS_REPORT(EKF_STATUS_REPORT_DATA {
                    flags: if self.ekf {
                        EkfStatusFlags::EKF_ATTITUDE | EkfStatusFlags::EKF_POS_HORIZ_ABS | EkfStatusFlags::EKF_POS_VERT_ABS
                    } else {
                        EkfStatusFlags::EKF_ATTITUDE | EkfStatusFlags::EKF_CONST_POS_MODE
                    },
                    ..EKF_STATUS_REPORT_DATA::DEFAULT
                }));
            }
        }
    }
}

struct Field {
    live: Live,
    fleet: Vec<FakeAutopilot>,
    venue: Venue,
    now: f64,
    k: usize,
    fence: UdpSocket,
}

impl Field {
    fn new(n: usize) -> Self {
        Self::with(n, Exec::Stream)
    }
    fn with(n: usize, exec: Exec) -> Self {
        let mut p = small(n);
        p.venue.heading = 40.0;
        let mut live = loaded(&p);
        live.real_time = false;
        live.command(Command::Backend { kind: BackendKind::Mavlink, bind: "127.0.0.1:0".into(), exec }).unwrap();
        let to = live.link.as_ref().unwrap().local_addr().unwrap();
        // Urutan sysid sengaja dibalik terhadap landasan: pemetaan harus dari posisi.
        let pads = p.pads();
        let fleet = (0..n)
            .map(|i| {
                let pad = pads[n - 1 - i];
                let (lat, lon) = p.venue.to_gps(pad[0], pad[1]);
                let px4 = exec == Exec::Stream && i % 2 == 1;
                let mut f = FakeAutopilot::new(i as u8 + 1, px4, to, lat, lon);
                f.pos = [pad[0] + 0.3, pad[1] - 0.2, 0.0];
                f
            })
            .collect();
        let fence = UdpSocket::bind("127.0.0.1:0").unwrap();
        fence.connect(fence.local_addr().unwrap()).unwrap();
        Self { live, fleet, venue: p.venue, now: 0.0, k: 0, fence }
    }
    /// Jam tes jauh lebih cepat dari jam nyata, sedangkan kernel mengantar UDP
    /// loopback secara asinkron tapi berurutan. Begitu penanda tiba, semua
    /// paket sebelumnya pasti sudah tiba.
    fn settle(&self) {
        self.fence.send(&[1]).unwrap();
        self.fence.recv(&mut [0]).unwrap();
    }
    fn run(&mut self, secs: f64) {
        for _ in 0..(secs / DT) as usize {
            self.now += DT;
            self.k += 1;
            for f in &mut self.fleet {
                f.step(self.now, DT, self.k % 10 == 0, &self.venue);
            }
            self.settle();
            self.live.tick(DT);
            self.settle();
        }
    }
    fn launch(&mut self) {
        self.run(1.0);
        self.live.command(Command::ApproveVenue { ok: true }).unwrap();
        self.live.command(Command::Upload).unwrap();
        for (id, _) in CHECKLIST {
            self.live.command(Command::Check { id: id.into(), ok: true }).unwrap();
        }
        self.run(0.5);
        self.live.command(Command::Authorize { ok: true }).unwrap();
        self.live.command(Command::Start { countdown: 10.0 }).unwrap();
        self.run(10.2);
    }
}

#[test]
fn fake_autopilots_fly_whole_show_over_mavlink_streaming() {
    let mut f = Field::new(6);
    f.launch();
    assert_eq!(f.live.phase, Phase::Running, "{:?}", f.live.alerts);
    for _ in 0..40 {
        f.run(10.0);
        if f.live.phase == Phase::Finished {
            break;
        }
        for (text, n) in [("NTF_LED_OVERRIDE", 3), ("FS_GCS_ENABLE", 3), ("PX4 tidak mengenal", 3)] {
            assert_eq!(f.live.alerts.iter().filter(|a| a.text.contains(text)).count(), n, "{text}");
        }
        for u in f.live.units.iter().filter(|u| u.tel.pos[2] > 5.0) {
            assert!(u.deviation < 8.0, "{} menyimpang {:.1}", u.id, u.deviation);
        }
    }
    assert_eq!(f.live.phase, Phase::Finished, "{:?}", f.live.alerts);
    for v in &f.fleet {
        assert!(v.peak > 30.0 && !v.armed && v.pos[2] < 0.1, "sys {} puncak {}", v.sys, v.peak);
        assert!(v.leds > 10);
        assert!(v.max_gap < 0.25, "aliran setpoint terputus {:.2} dtk", v.max_gap);
        assert!(v.home.0 != 0.0);
    }
}

/// Found in ArduPilot SITL: with wind and raised position gains the land
/// detector missed landings and the motors kept running on the ground.
#[test]
fn drone_still_armed_on_the_ground_is_reported_once() {
    let mut f = Field::new(3);
    f.fleet[1].stays_armed = true;
    f.launch();
    assert_eq!(f.live.phase, Phase::Running, "{:?}", f.live.alerts);
    let warned = |f: &Field| f.live.alerts.iter().filter(|a| a.text.contains("motor masih menyala")).count();
    for _ in 0..40 {
        f.run(10.0);
        if warned(&f) > 0 {
            break;
        }
    }
    f.run(30.0);
    assert_eq!(warned(&f), 1, "{:?}", f.live.alerts);
    let id = f.live.units.iter().find(|u| u.mav.as_ref().unwrap().sys == f.fleet[1].sys).unwrap().id.clone();
    let alert = f.live.alerts.iter().find(|a| a.text.contains("motor masih menyala")).unwrap();
    assert!(alert.text.contains(&id) && alert.level == "critical", "{}", alert.text);
    // The others landed and disarmed; the flight is not over while one still runs.
    assert!(f.fleet.iter().enumerate().all(|(i, v)| v.armed == (i == 1)));
    assert_eq!(f.live.phase, Phase::Running);
}

#[test]
fn fake_autopilot_refusing_to_arm_cancels_launch() {
    let mut f = Field::new(3);
    f.fleet[2].refuse_arm = true;
    f.launch();
    f.run(1.0);
    assert_eq!(f.live.phase, Phase::Standby);
    assert!(f.fleet.iter().all(|v| !v.armed && v.peak == 0.0));
}

#[test]
fn fake_autopilot_mode_change_is_treated_as_pilot_takeover() {
    let mut f = Field::new(4);
    f.launch();
    f.run(15.0);
    f.fleet[0].custom = 5; // pilot keselamatan memindahkan ke LOITER
    f.run(3.0);
    assert_eq!(f.live.units.iter().find(|u| u.id == "001").unwrap().task, Task::Manual);
    assert_eq!(f.fleet[0].custom, 5, "aplikasi tidak boleh merebut kembali");
    f.live.command(Command::Kill { units: None, confirm: "MATIKAN".into() }).unwrap();
    f.run(1.0);
    assert!(f.fleet.iter().all(|v| !v.armed));
}

/// Onboard mode against the fake: MAVFTP upload verified by CRC, the file on
/// the "drone" is that slot's own track, Start hands over the GPS start time,
/// and Cancel withdraws it. The flight itself is the Lua player's job and is
/// covered by `tests/lua_player.rs`, not here.
#[test]
fn fake_ardupilot_onboard_upload_and_start_handover() {
    let mut f = Field::with(3, Exec::Onboard);
    f.run(1.0);
    f.live.command(Command::ApproveVenue { ok: true }).unwrap();
    f.live.command(Command::Upload).unwrap();
    let upload = |l: &Live| l.stages().into_iter().find(|s| s.id == "upload").unwrap();
    assert_eq!(upload(&f.live).status, "wait");
    f.run(20.0);
    let st = upload(&f.live);
    assert_eq!(st.status, "ok", "{st:?} {:?}", f.live.alerts);
    assert!(st.detail.contains("CRC"));
    let show = f.live.show.clone().unwrap();
    for v in &f.fleet {
        let file = &v.ftp.files[ONBOARD_PATH];
        let (slot, _, track) = show_core::track::decode_onboard(file).unwrap();
        let unit = f.live.units.iter().position(|u| u.mav.as_ref().unwrap().sys == v.sys).unwrap();
        assert_eq!(f.live.map[slot as usize], Some(unit), "file belongs to the drone on that pad");
        let t = show.duration() * 0.4;
        let p = track.pos(t);
        let want = show.sample(t, slot as usize);
        assert!((0..3).all(|k| (p[k] as f64 - want[k]).abs() < 0.03));
    }
    for (id, _) in CHECKLIST {
        f.live.command(Command::Check { id: id.into(), ok: true }).unwrap();
    }
    f.run(2.0);
    f.live.command(Command::Authorize { ok: true }).unwrap();
    assert!(f.live.command(Command::Hold).is_err());
    f.live.command(Command::Start { countdown: 30.0 }).unwrap();
    f.run(2.0);
    let (week, tow) = f.live.start_gps.unwrap();
    for v in &f.fleet {
        assert_eq!(v.params["SHOW_CMD"], 1.0);
        assert_eq!(v.params["SHOW_AUTH"], 1.0);
        assert_eq!(v.params["SHOW_WEEK"], week as f32);
        // Each value is exact in a float32 parameter; the player combines
        // them in integer arithmetic, as done here.
        assert_eq!(v.params["SHOW_TOW_S"] as u32 * 1000 + v.params["SHOW_TOW_MS"] as u32, tow);
        assert!(!v.armed, "the station must not arm in onboard mode");
    }
    f.live.command(Command::Cancel).unwrap();
    f.run(0.5);
    assert!(f.fleet.iter().all(|v| v.params["SHOW_CMD"] == 0.0 && v.params["SHOW_AUTH"] == 0.0));
}

/// Found in ArduPilot SITL: SYS_STATUS's PREARM_CHECK bit is judged for the
/// current mode (STABILIZE) and passes before the EKF has a position, but
/// arming in GUIDED needs one; and GUIDED shapes every setpoint with the WP_
/// and PSC_*_JERK limits, so a show faster than them is flown late and
/// overshoots.
#[test]
fn readiness_needs_ekf_position_and_enough_motion_limits() {
    let mut f = Field::with(2, Exec::Onboard);
    f.fleet[0].ekf = false;
    f.fleet[1].params.insert("WP_ACC_Z".into(), 1.0);
    f.run(1.0);
    f.live.command(Command::ApproveVenue { ok: true }).unwrap();
    f.live.command(Command::Upload).unwrap();
    f.run(20.0);
    let slot_of = |f: &Field, k: usize| f.live.map.iter().position(|m| m.is_some_and(|u| f.live.units[u].mav.as_ref().unwrap().sys == f.fleet[k].sys)).unwrap();
    let (a, b) = (slot_of(&f, 0), slot_of(&f, 1));
    assert_eq!(f.live.problem(a).as_deref(), Some("Autopilot belum punya estimasi posisi (EKF)"));
    let p = f.live.problem(b).unwrap();
    assert!(p.contains("WP_ACC_Z") && p.contains("percepatan tegak"), "{p}");

    // ArduCopter's default jerk, 5 m/s³, is below what the uploaded keys ask.
    f.fleet[1].params.insert("WP_ACC_Z".into(), 10.0);
    f.fleet[1].params.insert("PSC_D_JERK".into(), 5.0);
    let u = f.live.map[b].unwrap();
    f.live.units[u].mav.as_mut().unwrap().params = [false; 16];
    f.run(12.0);
    let p = f.live.problem(b).unwrap();
    assert!(p.contains("PSC_D_JERK") && p.contains("jerk tegak"), "{p}");

    // Firmware 4.6 and older: WPNAV_* in cm/s and PSC_JERK_* in m/s³ answer instead.
    f.fleet[0].ekf = true;
    for name in ["WP_ACC_Z", "PSC_D_JERK"] {
        f.fleet[1].params.remove(name);
    }
    for name in ["WPNAV_SPEED", "WPNAV_SPEED_UP", "WPNAV_SPEED_DN", "WPNAV_ACCEL", "WPNAV_ACCEL_Z"] {
        f.fleet[1].params.insert(name.into(), 1000.0);
    }
    for name in ["PSC_JERK_XY", "PSC_JERK_Z"] {
        f.fleet[1].params.insert(name.into(), 30.0);
    }
    f.fleet[1].old_names = true;
    // Forget what was heard so the station asks again.
    let u = f.live.map[b].unwrap();
    f.live.units[u].mav.as_mut().unwrap().params = [false; 16];
    f.run(12.0);
    assert_eq!(f.live.problem(a), None);
    assert_eq!(f.live.problem(b), None, "10 m/s from WPNAV_* in cm/s and 30 m/s³ from PSC_JERK_* are enough");
}

#[test]
fn gps_time_matches_a_known_instant() {
    // 2026-01-01T00:00:00Z is GPS week 2399, 345 618 s into the week (18 leap seconds).
    assert_eq!(gps_time(1_767_225_600.0), (2399, 345_618_000));
}
