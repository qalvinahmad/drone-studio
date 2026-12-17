//! MAVLink FTP client for uploading one file and verifying it.
//!
//! Follows the protocol as ArduPilot implements it in
//! `libraries/GCS_MAVLink/GCS_FTP.cpp`: `CreateFile` opens a session,
//! `WriteFile` writes at an explicit offset, `TerminateSession` closes it and
//! `CalcFileCRC32` returns the CRC-32 (reflected 0xEDB88320, initial value 0,
//! no final XOR) of the whole file as stored. A transfer only counts as done
//! when that CRC equals the CRC of the bytes we meant to send.
//!
//! One request is outstanding at a time and is resent with the same sequence
//! number after a timeout, so a lost request or a lost reply is harmless:
//! every step here is idempotent (writes carry their offset).

use show_core::track::crc32_ardupilot;
use std::sync::Arc;

pub const PAYLOAD: usize = 251;
const DATA: usize = 239;
const TIMEOUT: f64 = 0.4;
const MAX_TRIES: u32 = 12;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Op {
    TerminateSession = 1,
    ResetSessions = 2,
    CreateFile = 6,
    WriteFile = 7,
    CalcFileCrc32 = 14,
    Ack = 128,
    Nak = 129,
}

/// The 251-byte payload of FILE_TRANSFER_PROTOCOL.
#[derive(Clone, Debug, PartialEq)]
pub struct Packet {
    pub seq: u16,
    pub session: u8,
    pub opcode: u8,
    pub req_opcode: u8,
    pub offset: u32,
    pub data: Vec<u8>,
}

impl Packet {
    pub fn encode(&self) -> [u8; PAYLOAD] {
        let mut b = [0; PAYLOAD];
        b[0..2].copy_from_slice(&self.seq.to_le_bytes());
        b[2] = self.session;
        b[3] = self.opcode;
        b[4] = self.data.len() as u8;
        b[5] = self.req_opcode;
        b[8..12].copy_from_slice(&self.offset.to_le_bytes());
        b[12..12 + self.data.len()].copy_from_slice(&self.data);
        b
    }
    pub fn decode(b: &[u8]) -> Option<Packet> {
        if b.len() < 12 {
            return None;
        }
        let size = (b[4] as usize).min(DATA).min(b.len() - 12);
        Some(Packet {
            seq: u16::from_le_bytes([b[0], b[1]]),
            session: b[2],
            opcode: b[3],
            req_opcode: b[5],
            offset: u32::from_le_bytes([b[8], b[9], b[10], b[11]]),
            data: b[12..12 + size].to_vec(),
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Reset,
    Create,
    Write,
    Close,
    Verify,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Busy,
    Verified(u32),
    Failed(String),
}

pub struct Upload {
    path: String,
    data: Arc<Vec<u8>>,
    crc: u32,
    step: Step,
    seq: u16,
    session: u8,
    offset: usize,
    sent_at: f64,
    tries: u32,
    pending: bool,
    pub outcome: Outcome,
}

impl Upload {
    pub fn new(path: &str, data: Arc<Vec<u8>>) -> Self {
        let crc = crc32_ardupilot(&data);
        Self {
            path: path.into(), data, crc, step: Step::Reset, seq: 0, session: 0, offset: 0,
            sent_at: f64::NEG_INFINITY, tries: 0, pending: false, outcome: Outcome::Busy,
        }
    }

    /// Fraction of the file acknowledged so far.
    pub fn progress(&self) -> f64 {
        match self.outcome {
            Outcome::Verified(_) => 1.0,
            _ => self.offset as f64 / self.data.len().max(1) as f64,
        }
    }

    fn request(&self) -> Packet {
        let path = || self.path.as_bytes().to_vec();
        let (op, offset, data) = match self.step {
            Step::Reset => (Op::ResetSessions, 0, vec![]),
            Step::Create => (Op::CreateFile, 0, path()),
            Step::Write => {
                let end = (self.offset + DATA).min(self.data.len());
                (Op::WriteFile, self.offset as u32, self.data[self.offset..end].to_vec())
            }
            Step::Close => (Op::TerminateSession, 0, vec![]),
            Step::Verify => (Op::CalcFileCrc32, 0, path()),
        };
        Packet { seq: self.seq, session: self.session, opcode: op as u8, req_opcode: 0, offset, data }
    }

    /// The request to send now, if any: a new one, or the last one again
    /// after a timeout.
    pub fn poll(&mut self, now: f64) -> Option<Packet> {
        if self.outcome != Outcome::Busy {
            return None;
        }
        if self.pending && now - self.sent_at < TIMEOUT {
            return None;
        }
        if self.pending {
            self.tries += 1;
            if self.tries > MAX_TRIES {
                self.outcome = Outcome::Failed(format!("tidak ada jawaban MAVFTP ({:?})", self.step));
                return None;
            }
        }
        self.pending = true;
        self.sent_at = now;
        Some(self.request())
    }

    pub fn handle(&mut self, p: &Packet) {
        if !self.pending || self.outcome != Outcome::Busy || p.seq != self.seq.wrapping_add(1) {
            return; // stale or duplicate reply
        }
        if p.req_opcode != self.request().opcode {
            return;
        }
        self.pending = false;
        self.tries = 0;
        self.seq = self.seq.wrapping_add(2);
        if p.opcode == Op::Nak as u8 {
            // Reset of sessions nobody holds may be refused; that is fine.
            if self.step == Step::Reset {
                self.step = Step::Create;
                return;
            }
            let code = p.data.first().copied().unwrap_or(0);
            self.outcome = Outcome::Failed(format!("MAVFTP menolak {:?} (kode {code})", self.step));
            return;
        }
        match self.step {
            Step::Reset => self.step = Step::Create,
            Step::Create => {
                self.session = p.session;
                self.step = if self.data.is_empty() { Step::Close } else { Step::Write };
            }
            Step::Write => {
                self.offset = (self.offset + DATA).min(self.data.len());
                if self.offset >= self.data.len() {
                    self.step = Step::Close;
                }
            }
            Step::Close => self.step = Step::Verify,
            Step::Verify => {
                let got = p.data.get(..4).map(|b| u32::from_le_bytes(b.try_into().unwrap()));
                self.outcome = match got {
                    Some(c) if c == self.crc => Outcome::Verified(c),
                    Some(c) => Outcome::Failed(format!("CRC berkas di drone {c:08x}, seharusnya {:08x}", self.crc)),
                    None => Outcome::Failed("jawaban CRC kosong".into()),
                };
            }
        }
    }
}

/// A stand-in for ArduPilot's FTP server, for tests only: one session, files
/// in memory, same replies and CRC as `GCS_FTP.cpp`.
#[cfg(test)]
pub mod fake {
    use super::*;
    use std::collections::HashMap;

    #[derive(Default)]
    pub struct Server {
        pub files: HashMap<String, Vec<u8>>,
        open: Option<String>,
        session: u8,
        last: Option<(u16, Packet)>,
        /// Flip a bit in the byte at this offset when it is written.
        pub corrupt_at: Option<usize>,
    }

    impl Server {
        pub fn handle(&mut self, r: &Packet) -> Packet {
            // A resent request gets the same reply again.
            if let Some((seq, reply)) = &self.last {
                if *seq == r.seq {
                    return reply.clone();
                }
            }
            let mut reply = Packet { seq: r.seq.wrapping_add(1), session: r.session, opcode: Op::Ack as u8, req_opcode: r.opcode, offset: 0, data: vec![] };
            let nak = |reply: &mut Packet, code: u8| {
                reply.opcode = Op::Nak as u8;
                reply.data = vec![code];
            };
            let name = || String::from_utf8_lossy(&r.data).trim_end_matches('\0').to_string();
            match r.opcode {
                2 => self.open = None,
                1 => self.open = None,
                6 => {
                    if self.open.is_some() {
                        nak(&mut reply, 1);
                    } else {
                        self.session = self.session.wrapping_add(1);
                        reply.session = self.session;
                        self.files.insert(name(), vec![]);
                        self.open = Some(name());
                    }
                }
                7 => match &self.open {
                    Some(f) if r.session == self.session => {
                        let file = self.files.get_mut(f).unwrap();
                        let end = r.offset as usize + r.data.len();
                        if file.len() < end {
                            file.resize(end, 0);
                        }
                        file[r.offset as usize..end].copy_from_slice(&r.data);
                        if let Some(k) = self.corrupt_at.filter(|k| (r.offset as usize..end).contains(k)) {
                            file[k] ^= 1;
                        }
                        reply.offset = r.offset;
                    }
                    _ => nak(&mut reply, 4),
                },
                14 => match self.files.get(&name()) {
                    Some(f) => reply.data = crc32_ardupilot(f).to_le_bytes().to_vec(),
                    None => nak(&mut reply, 10),
                },
                _ => nak(&mut reply, 8),
            }
            self.last = Some((r.seq, reply.clone()));
            reply
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{fake::Server, *};

    fn run(server: &mut Server, data: Vec<u8>, drop_every: usize) -> Outcome {
        let mut up = Upload::new("/APM/show.dstr", Arc::new(data));
        let (mut now, mut k) = (0.0, 0);
        while up.outcome == Outcome::Busy && now < 600.0 {
            now += 0.05;
            if let Some(req) = up.poll(now) {
                k += 1;
                // Requests and replies are lost now and then.
                if drop_every > 0 && k % drop_every == 0 {
                    continue;
                }
                let reply = server.handle(&Packet::decode(&req.encode()).unwrap());
                if drop_every > 0 && k % (drop_every + 2) == 0 {
                    continue;
                }
                up.handle(&Packet::decode(&reply.encode()).unwrap());
            }
        }
        up.outcome
    }

    #[test]
    fn upload_is_verified_by_crc_even_with_packet_loss() {
        let data: Vec<u8> = (0..13_000u32).map(|i| (i * 7 + i / 251) as u8).collect();
        let mut s = Server::default();
        let out = run(&mut s, data.clone(), 5);
        assert_eq!(out, Outcome::Verified(crc32_ardupilot(&data)));
        assert_eq!(s.files["/APM/show.dstr"], data);
    }

    #[test]
    fn corrupted_file_is_reported() {
        let data = vec![42u8; 2000];
        let mut s = Server::default();
        s.corrupt_at = Some(1234);
        assert!(matches!(run(&mut s, data, 0), Outcome::Failed(t) if t.contains("CRC")));
    }

    #[test]
    fn silent_drone_times_out() {
        let mut up = Upload::new("/x", Arc::new(vec![1, 2, 3]));
        let mut now = 0.0;
        while up.outcome == Outcome::Busy && now < 100.0 {
            now += 0.05;
            up.poll(now);
        }
        assert!(matches!(up.outcome, Outcome::Failed(_)));
    }
}
