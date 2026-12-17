//! MAVLink telemetry intake: heartbeats, position, GNSS, battery, params, acks.

use super::*;

impl Live {
    pub(super) fn receive(&mut self) {
        let Some(link) = &mut self.link else { return };
        let inbox = link.poll();
        let now = self.now;
        let ours = if self.real_time { unix_now() } else { self.epoch + now };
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
                            has_position: false, next_cmd: 0.0, led: None, led_at: 0.0, params: [false; 16], values: [0.0; 16], asked_rates: f64::NEG_INFINITY,
                            upload: None, show_state: None, next_param: 0.0, ekf_ok: None, clock_offset: None,
                        }),
                        task: Task::Ground,
                        loaded_at: None,
                        deviation: 0.0,
                        gnss_bad_since: None,
                        off_since: None,
                        armed_on_ground: None,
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
                // Before a 3D fix ArduPilot reports a guessed position (found in
                // SITL: a drone was paired with the wrong pad from it).
                Msg::GLOBAL_POSITION_INT(g) if (g.lat, g.lon) != (0, 0) && u.tel.fix >= 3 => {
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
                Msg::SYSTEM_TIME(t) if t.time_unix_usec > 1_600_000_000_000_000 => {
                    m.clock_offset = Some(t.time_unix_usec as f64 / 1e6 - ours);
                }
                Msg::EKF_STATUS_REPORT(e) => {
                    use mavlink::dialects::ardupilotmega::EkfStatusFlags as F;
                    m.ekf_ok = Some(e.flags.contains(F::EKF_POS_HORIZ_ABS) && !e.flags.contains(F::EKF_CONST_POS_MODE));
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
                Msg::FILE_TRANSFER_PROTOCOL(f) => {
                    if let (Some(up), Some(p)) = (&mut m.upload, ftp::Packet::decode(&f.payload)) {
                        let before = up.outcome.clone();
                        up.handle(&p);
                        match (&before, &up.outcome) {
                            (ftp::Outcome::Busy, ftp::Outcome::Verified(_)) => u.loaded_at = Some(now),
                            (ftp::Outcome::Busy, ftp::Outcome::Failed(why)) => {
                                notes.push(("critical", format!("Drone {}: unggah gagal, {why}", u.id)));
                            }
                            _ => {}
                        }
                    }
                }
                Msg::PARAM_VALUE(p) if p.param_id.to_str().unwrap_or("") == "SHOW_STATE" => {
                    m.show_state = Some(p.param_value as i32);
                }
                Msg::PARAM_VALUE(p) => {
                    let name = p.param_id.to_str().unwrap_or("");
                    if let Some(k) = PARAMS.iter().position(|n| *n == name) {
                        let known = std::mem::replace(&mut m.params[k], true);
                        m.values[k] = p.param_value;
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
        let mut offsets: Vec<f64> = self.units.iter().filter_map(|u| u.mav.as_ref()?.clock_offset).collect();
        if !offsets.is_empty() {
            offsets.sort_by(f64::total_cmp);
            self.gps_offset = Some(offsets[offsets.len() / 2]);
        }
        for (level, text) in notes {
            self.alert_once(text.clone(), level, text);
        }
        for (i, kind, text) in params {
            let level = if kind == "join" { "info" } else { "warning" };
            self.arrivals.push(News { kind, unit: i, level, text: text.into() });
        }
    }
}
