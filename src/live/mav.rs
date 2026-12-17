//! Tautan MAVLink lewat UDP untuk ArduPilot (GUIDED) dan PX4 (OFFBOARD).

use mavlink::{MavHeader, MavlinkReader, MavlinkVersion, dialects::ardupilotmega::*};
use std::{collections::HashMap, net::{SocketAddr, UdpSocket}};

pub type Msg = MavMessage;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Pilot {
    ArduPilot,
    Px4,
}

pub struct Link {
    socket: UdpSocket,
    peers: HashMap<u8, SocketAddr>,
    sequence: u8,
    pub bind: String,
}

impl Link {
    pub fn open(bind: &str) -> Result<Self, String> {
        let addr: SocketAddr = bind.parse().map_err(|_| "Alamat harus berbentuk 0.0.0.0:14550".to_string())?;
        let socket = UdpSocket::bind(addr).map_err(|e| format!("Port {bind} tidak bisa dibuka: {e}"))?;
        socket.set_nonblocking(true).map_err(|e| e.to_string())?;
        Ok(Self { socket, peers: HashMap::new(), sequence: 0, bind: bind.into() })
    }

    pub fn local_addr(&self) -> Option<SocketAddr> {
        self.socket.local_addr().ok()
    }

    pub fn poll(&mut self) -> Vec<(u8, Msg)> {
        let mut out = vec![];
        let mut buf = [0u8; 2048];
        // Dibatasi supaya banjir paket tidak menahan putaran kendali.
        for _ in 0..4000 {
            let Ok((len, from)) = self.socket.recv_from(&mut buf) else { break };
            let mut reader = MavlinkReader::new(&buf[..len]);
            while let Ok((h, msg)) = reader.read_any_message::<Msg>() {
                let Ok(sys) = u8::try_from(h.system_id) else { continue };
                if sys == 0 || h.component_id != 1 {
                    continue;
                }
                self.peers.insert(sys, from);
                out.push((sys, msg));
            }
        }
        out
    }

    pub fn send(&mut self, sys: u8, msg: &Msg) {
        if let Some(addr) = self.peers.get(&sys).copied() {
            self.send_to(addr, msg);
        }
    }

    pub fn heartbeat(&mut self) {
        let hb = Msg::HEARTBEAT(HEARTBEAT_DATA {
            custom_mode: 0,
            mavtype: MavType::MAV_TYPE_GCS,
            autopilot: MavAutopilot::MAV_AUTOPILOT_INVALID,
            base_mode: MavModeFlag::empty(),
            system_status: MavState::MAV_STATE_ACTIVE,
            mavlink_version: 3,
        });
        let mut addrs: Vec<_> = self.peers.values().copied().collect();
        addrs.sort();
        addrs.dedup();
        for a in addrs {
            self.send_to(a, &hb);
        }
    }

    fn send_to(&mut self, addr: SocketAddr, msg: &Msg) {
        let mut buf = Vec::with_capacity(64);
        let header = MavHeader { system_id: 255, component_id: 190, sequence: self.sequence };
        self.sequence = self.sequence.wrapping_add(1);
        if mavlink::write_versioned_msg(&mut buf, MavlinkVersion::V2, header, msg).is_ok() {
            let _ = self.socket.send_to(&buf, addr);
        }
    }
}

pub fn command(sys: u8, command: MavCmd, p: [f32; 7]) -> Msg {
    Msg::COMMAND_LONG(COMMAND_LONG_DATA {
        param1: p[0], param2: p[1], param3: p[2], param4: p[3], param5: p[4], param6: p[5], param7: p[6],
        command, target_system: sys, target_component: 1, confirmation: 0,
    })
}

pub fn guided(sys: u8, pilot: Pilot) -> Msg {
    let mode = if pilot == Pilot::Px4 { 6.0 } else { 4.0 };
    command(sys, MavCmd::MAV_CMD_DO_SET_MODE, [1.0, mode, 0.0, 0.0, 0.0, 0.0, 0.0])
}

pub fn arm(sys: u8, on: bool, force: bool) -> Msg {
    let p = [on as u8 as f32, if force { 21196.0 } else { 0.0 }, 0.0, 0.0, 0.0, 0.0, 0.0];
    command(sys, MavCmd::MAV_CMD_COMPONENT_ARM_DISARM, p)
}

pub fn takeoff(sys: u8, altitude: f64) -> Msg {
    command(sys, MavCmd::MAV_CMD_NAV_TAKEOFF, [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, altitude as f32])
}

pub fn land(sys: u8) -> Msg {
    // NaN: mendarat di posisi saat ini dengan arah saat ini.
    command(sys, MavCmd::MAV_CMD_NAV_LAND, [0.0, 0.0, 0.0, f32::NAN, f32::NAN, f32::NAN, 0.0])
}

pub fn interval(sys: u8, id: u32, hz: f32) -> Msg {
    command(sys, MavCmd::MAV_CMD_SET_MESSAGE_INTERVAL, [id as f32, 1e6 / hz, 0.0, 0.0, 0.0, 0.0, 0.0])
}

pub fn ask_param(sys: u8, name: &str) -> Msg {
    Msg::PARAM_REQUEST_READ(PARAM_REQUEST_READ_DATA {
        param_index: -1, target_system: sys, target_component: 1, param_id: name.into(),
    })
}

pub struct Target {
    pub lat: f64,
    pub lon: f64,
    pub alt: f64,
    /// Utara, timur, bawah.
    pub vel: [f64; 3],
    pub yaw: f64,
}

// Nama lama dipertahankan karena firmware lama hanya mengenal frame ini.
#[allow(deprecated)]
pub fn setpoint(sys: u8, boot_ms: u32, t: &Target) -> Msg {
    type M = PositionTargetTypemask;
    Msg::SET_POSITION_TARGET_GLOBAL_INT(SET_POSITION_TARGET_GLOBAL_INT_DATA {
        time_boot_ms: boot_ms,
        lat_int: (t.lat * 1e7).round() as i32,
        lon_int: (t.lon * 1e7).round() as i32,
        alt: t.alt as f32,
        vx: t.vel[0] as f32,
        vy: t.vel[1] as f32,
        vz: t.vel[2] as f32,
        afx: 0.0, afy: 0.0, afz: 0.0,
        yaw: t.yaw as f32,
        yaw_rate: 0.0,
        type_mask: M::POSITION_TARGET_TYPEMASK_AX_IGNORE
            | M::POSITION_TARGET_TYPEMASK_AY_IGNORE
            | M::POSITION_TARGET_TYPEMASK_AZ_IGNORE
            | M::POSITION_TARGET_TYPEMASK_YAW_RATE_IGNORE,
        target_system: sys,
        target_component: 1,
        coordinate_frame: MavFrame::MAV_FRAME_GLOBAL_RELATIVE_ALT_INT,
    })
}

pub fn led(sys: u8, c: [u8; 3]) -> Msg {
    let mut custom_bytes = [0u8; 24];
    custom_bytes[..3].copy_from_slice(&c);
    Msg::LED_CONTROL(LED_CONTROL_DATA {
        target_system: sys, target_component: 1, instance: 255, pattern: 255, custom_len: 3, custom_bytes,
    })
}

/// (nama mode, sedang menerima kendali eksternal)
pub fn mode_name(pilot: Pilot, custom: u32) -> (String, bool) {
    if pilot == Pilot::Px4 {
        let (main, sub) = (custom >> 16 & 255, custom >> 24);
        let name = match (main, sub) {
            (6, _) => "OFFBOARD",
            (4, 2) => "TAKEOFF",
            (4, 3) => "HOLD",
            (4, 4) => "MISSION",
            (4, 5) => "RTL",
            (4, 6) => "LAND",
            (3, _) => "POSITION",
            (2, _) => "ALTITUDE",
            (1, _) => "MANUAL",
            _ => "LAINNYA",
        };
        (name.into(), main == 6)
    } else {
        let name = match custom {
            0 => "STABILIZE",
            2 => "ALT_HOLD",
            3 => "AUTO",
            4 => "GUIDED",
            5 => "LOITER",
            6 => "RTL",
            9 => "LAND",
            16 => "POSHOLD",
            17 => "BRAKE",
            _ => "LAINNYA",
        };
        (name.into(), custom == 4)
    }
}

pub fn param_set(sys: u8, name: &str, value: f32) -> Msg {
    Msg::PARAM_SET(PARAM_SET_DATA {
        param_value: value, target_system: sys, target_component: 1, param_id: name.into(),
        param_type: MavParamType::MAV_PARAM_TYPE_REAL32,
    })
}

pub fn ftp(sys: u8, payload: [u8; super::ftp::PAYLOAD]) -> Msg {
    Msg::FILE_TRANSFER_PROTOCOL(FILE_TRANSFER_PROTOCOL_DATA { target_network: 0, target_system: sys, target_component: 1, payload })
}
