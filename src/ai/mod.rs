//! AI: satu daftar alat untuk dua pintu.
//!
//! - `mcp`: server Model Context Protocol di `/mcp` (dan jembatan stdio di
//!   `drone-studio mcp`), agar asisten AI mana pun bisa merancang pertunjukan.
//! - `chat`: agen Claude di dalam aplikasi, dipanggil dari pil AI.
//!
//! Keduanya memakai `tools`, yang hanya berisi desain Studio dan status yang
//! bisa dibaca. Tidak ada alat untuk lepas landas, mendarat, atau memerintah
//! armada: itu tetap di tangan operator, di balik tahapan yang terkunci.

pub mod chat;
pub mod mcp;
pub mod tools;

pub use chat::Chats;
