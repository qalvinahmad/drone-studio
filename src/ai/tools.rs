//! Alat bersama untuk agen di aplikasi dan klien MCP.
//!
//! Setiap perubahan melewati jalur yang sama dengan editor: `Project::check`,
//! simpan, hitung ulang, lalu validasi penuh. Hasil yang dikembalikan selalu
//! menyertakan laporan keselamatan, jadi AI tidak bisa "lupa" memeriksanya.

use crate::{
    choreo::image_points,
    model::{Light, LightKind, Project, Scene, Shape},
    server::{App, Current, heavy},
};
use serde_json::{Map, Value, json};
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

/// Lampiran gambar dari pil AI (bingkai video sudah diubah jadi gambar di peramban).
pub struct Image {
    pub media_type: String,
    pub bytes: Vec<u8>,
    pub label: String,
}

/// Siapa yang memanggil. Hanya klien MCP lokal yang boleh menyebut jalur berkas;
/// agen di aplikasi hanya boleh memakai lampiran yang diberikan pengguna.
pub enum Caller<'a> {
    Chat(&'a [Image]),
    Mcp,
}

const SHAPES: [&str; 10] = ["grid", "ring", "disc", "sphere", "cube", "helix", "heart", "star", "wave", "text"];

fn scene_schema() -> Value {
    json!({
        "type": "object",
        "description": "Babak. Semua kolom opsional; yang tidak disebut memakai nilai bawaan (bola, 50 m, tahan 8 dtk, cahaya putih).",
        "properties": {
            "name": { "type": "string" },
            "shape": {
                "type": "object",
                "description": "Formasi. heart/star memakai `fill`; text memakai `value` (maks. 40 karakter). Formasi dari gambar dibuat dengan scene_from_image.",
                "properties": {
                    "type": { "type": "string", "enum": SHAPES },
                    "fill": { "type": "boolean" },
                    "value": { "type": "string" }
                },
                "required": ["type"]
            },
            "size": { "type": ["number", "null"], "description": "Sisi terpanjang formasi, meter (1–2000). null: sekecil mungkin yang tetap aman." },
            "altitude": { "type": "number", "description": "Ketinggian pusat formasi, meter." },
            "x": { "type": "number", "description": "Geser ke kanan penonton, meter." },
            "y": { "type": "number", "description": "Geser menjauhi penonton, meter." },
            "yaw": { "type": "number", "description": "Putar mengelilingi sumbu tegak, derajat." },
            "tilt": { "type": "number", "description": "0 tegak menghadap penonton, 90 rebah." },
            "hold": { "type": "number", "description": "Lama formasi ditahan, detik (0–600)." },
            "transition": { "type": ["number", "null"], "description": "Lama perpindahan dari babak sebelumnya, detik (1–300). null: secepat batas gerak." },
            "swirl": { "type": "number", "description": "Putaran bersama selama transisi (-5–5)." },
            "blackout": { "type": "boolean", "description": "Lampu padam selama babak ini." },
            "motion": {
                "type": "object",
                "properties": {
                    "kind": { "type": "string", "enum": ["still", "spin", "wave", "breathe", "drift"] },
                    "amount": { "type": "number", "description": "Putaran untuk spin, meter untuk wave/drift, persen untuk breathe." },
                    "cycles": { "type": "number" }
                }
            },
            "light": {
                "type": "object",
                "properties": {
                    "kind": { "type": "string", "enum": ["solid", "vertical", "horizontal", "radial", "rainbow", "twinkle", "pulse", "chase", "image"] },
                    "a": { "type": "string", "description": "Warna utama, #rrggbb." },
                    "b": { "type": "string", "description": "Warna kedua, #rrggbb." },
                    "speed": { "type": "number", "description": "Siklus per detik (0–10)." }
                }
            }
        }
    })
}

fn project_arg() -> Value {
    json!({ "type": "string", "description": "Id proyek. Kosongkan untuk proyek yang sedang aktif." })
}

/// Definisi alat dalam bentuk Claude API (`input_schema`).
pub fn definitions() -> Vec<Value> {
    vec![
        json!({
            "name": "list_projects",
            "description": "Daftar proyek pertunjukan (id, nama, jumlah drone, jumlah babak) dan mana yang aktif.",
            "input_schema": { "type": "object", "properties": {} }
        }),
        json!({
            "name": "get_project",
            "description": "Isi lengkap sebuah proyek: pengaturan, batas keselamatan, lokasi, dan semua babak beserta id-nya. Titik formasi gambar diringkas.",
            "input_schema": { "type": "object", "properties": { "project": project_arg() } }
        }),
        json!({
            "name": "get_show",
            "description": "Ringkasan pertunjukan aktif hasil perhitungan: durasi, segmen waktu, dan laporan keselamatan (aman atau tidak, jarak terdekat, pelanggaran).",
            "input_schema": { "type": "object", "properties": {} }
        }),
        json!({
            "name": "open_project",
            "description": "Jadikan proyek ini pertunjukan aktif di Studio. Perhitungan ulang bisa makan waktu untuk armada besar.",
            "input_schema": { "type": "object", "properties": { "project": { "type": "string" } }, "required": ["project"] }
        }),
        json!({
            "name": "create_project",
            "description": "Buat proyek baru tanpa babak lalu jadikan aktif. Lokasi wajib diisi sendiri oleh pengguna sebelum terbang.",
            "input_schema": {
                "type": "object",
                "properties": {
                    "name": { "type": "string" },
                    "drones": { "type": "integer", "minimum": 1, "maximum": 60000 }
                },
                "required": ["name"]
            }
        }),
        json!({
            "name": "update_settings",
            "description": "Ubah pengaturan proyek dengan JSON merge patch. Kunci yang boleh: name, drones, pad {spacing, columns, takeoffAltitude}, limits {minDistance, maxAltitude, minAltitude, maxSpeedXy, maxSpeedUp, maxSpeedDown, maxAcceleration, maxFlightTime}, venue {name, lat, lon, heading, radius}, beat {bpm, offset, snap: off|beat|bar}. Melonggarkan batas keselamatan hanya bila pengguna memintanya secara jelas.",
            "input_schema": {
                "type": "object",
                "properties": { "project": project_arg(), "patch": { "type": "object" } },
                "required": ["patch"]
            }
        }),
        json!({
            "name": "add_scene",
            "description": "Tambah babak baru. Tanpa `position`, babak ditaruh di akhir.",
            "input_schema": {
                "type": "object",
                "properties": {
                    "project": project_arg(),
                    "scene": scene_schema(),
                    "position": { "type": "integer", "minimum": 0, "description": "Urutan babak, mulai 0." }
                },
                "required": ["scene"]
            }
        }),
        json!({
            "name": "update_scene",
            "description": "Ubah satu babak dengan JSON merge patch (hanya kolom yang disebut yang berubah; null mengembalikan ke otomatis).",
            "input_schema": {
                "type": "object",
                "properties": { "project": project_arg(), "scene_id": { "type": "string" }, "patch": scene_schema() },
                "required": ["scene_id", "patch"]
            }
        }),
        json!({
            "name": "remove_scene",
            "description": "Hapus satu babak.",
            "input_schema": {
                "type": "object",
                "properties": { "project": project_arg(), "scene_id": { "type": "string" } },
                "required": ["scene_id"]
            }
        }),
        json!({
            "name": "move_scene",
            "description": "Pindahkan babak ke urutan lain.",
            "input_schema": {
                "type": "object",
                "properties": { "project": project_arg(), "scene_id": { "type": "string" }, "position": { "type": "integer", "minimum": 0 } },
                "required": ["scene_id", "position"]
            }
        }),
        json!({
            "name": "scene_from_image",
            "description": "Buat babak dari gambar: bentuk dan warnanya dibaca dari gambar (logo dan siluet paling cocok). Sumber: `attachment` (nomor lampiran di percakapan), `image_base64`, atau `image_path` (hanya klien MCP lokal).",
            "input_schema": {
                "type": "object",
                "properties": {
                    "project": project_arg(),
                    "attachment": { "type": "integer", "minimum": 0 },
                    "image_base64": { "type": "string" },
                    "image_path": { "type": "string" },
                    "invert": { "type": "boolean", "description": "Pakai bagian gelap gambar, bukan yang terang." },
                    "name": { "type": "string" },
                    "size": { "type": "number" },
                    "altitude": { "type": "number" },
                    "hold": { "type": "number" },
                    "position": { "type": "integer", "minimum": 0 }
                }
            }
        }),
        json!({
            "name": "get_live_status",
            "description": "Status armada saat ini (hanya baca): tahap, jumlah di udara, baterai, mode eksekusi, peringatan terbaru, dan drone yang perlu perhatian. Tidak bisa memerintah armada.",
            "input_schema": { "type": "object", "properties": {} }
        }),
    ]
}

/// Ringkasan hasil perhitungan yang cukup kecil untuk dibaca model.
pub fn summary(c: &Current) -> Value {
    let r = &c.report;
    let r2 = |v: f64| (v * 100.0).round() / 100.0;
    let issues: Vec<Value> = r
        .issues
        .iter()
        .take(12)
        .map(|i| json!({ "severity": i.severity, "kind": i.kind, "message": i.message, "from": r2(i.start), "to": r2(i.end) }))
        .collect();
    json!({
        "project": c.project,
        "name": c.show.name,
        "drones": c.show.n,
        "duration": r2(c.show.duration()),
        "segments": c.show.segments.iter().map(|s| json!({ "kind": s.kind, "name": s.name, "from": r2(s.start), "to": r2(s.end) })).collect::<Vec<_>>(),
        "safe": r.safe,
        "minDistance": r.min_distance.map(r2),
        "maxAltitude": r2(r.max_altitude),
        "maxSpeedXy": r2(r.max_speed_xy),
        "issueCount": r.issues.len(),
        "issues": issues,
        "notes": c.show.notes,
    })
}

/// Proyek tanpa ribuan titik gambar.
fn lean(p: &Project) -> Value {
    let mut v = serde_json::to_value(p).unwrap_or(Value::Null);
    if let Some(scenes) = v.get_mut("scenes").and_then(Value::as_array_mut) {
        for (s, orig) in scenes.iter_mut().zip(&p.scenes) {
            if let Shape::Image { points } = &orig.shape {
                s["shape"] = json!({ "type": "image", "points": format!("{} titik dari gambar", points.len()) });
            }
        }
    }
    v
}

/// RFC 7396.
fn merge(target: &mut Value, patch: &Value) {
    match patch {
        Value::Object(p) => {
            if !target.is_object() {
                *target = Value::Object(Map::new());
            }
            let t = target.as_object_mut().expect("objek");
            for (k, v) in p {
                if v.is_null() {
                    t.remove(k);
                } else {
                    merge(t.entry(k.clone()).or_insert(Value::Null), v);
                }
            }
        }
        _ => *target = patch.clone(),
    }
}

fn new_id() -> String {
    static N: AtomicU64 = AtomicU64::new(0);
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64);
    let mut x = t ^ N.fetch_add(1, Ordering::Relaxed).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    x ^= x >> 33;
    x = x.wrapping_mul(0xff51_afd7_ed55_8ccd);
    x ^= x >> 33;
    let mut s = String::new();
    for _ in 0..12 {
        s.push(char::from_digit((x % 36) as u32, 36).unwrap_or('0'));
        x /= 36;
    }
    s
}

fn str_arg<'a>(v: &'a Value, k: &str) -> Option<&'a str> {
    v.get(k).and_then(Value::as_str).filter(|s| !s.is_empty())
}

fn target(app: &App, input: &Value) -> Result<String, String> {
    if let Some(id) = str_arg(input, "project") {
        return Ok(id.to_string());
    }
    app.current()
        .ok()
        .and_then(|c| c.project.clone())
        .ok_or_else(|| "Belum ada proyek aktif. Buka atau buat proyek dulu.".into())
}

fn load(app: &App, input: &Value) -> Result<Project, String> {
    let id = target(app, input)?;
    app.read(&id).map_err(|e| e.message().to_string())
}

async fn commit(app: &Arc<App>, p: Project) -> Result<Value, String> {
    let c = app.commit(p).await.map_err(|e| e.message().to_string())?;
    Ok(summary(&c))
}

fn scene_index(p: &Project, input: &Value) -> Result<usize, String> {
    let id = str_arg(input, "scene_id").ok_or("scene_id wajib diisi")?;
    p.scenes.iter().position(|s| s.id == id).ok_or_else(|| format!("Babak dengan id \"{id}\" tidak ada"))
}

fn position(input: &Value, len: usize) -> usize {
    input.get("position").and_then(Value::as_u64).map_or(len, |v| (v as usize).min(len))
}

/// Isi kolom bentuk yang wajib tetapi sering tidak disebut.
fn normalize(scene: &mut Value) {
    if let Some(sh) = scene.get_mut("shape").filter(|v| v.is_object()) {
        let t = sh.get("type").and_then(Value::as_str).unwrap_or("").to_string();
        if (t == "heart" || t == "star") && sh.get("fill").is_none() {
            sh["fill"] = json!(true);
        }
        if t == "text" && sh.get("value").is_none() {
            sh["value"] = json!("HALO");
        }
    }
}

fn scene_from(patch: &Value) -> Result<Scene, String> {
    let mut v = serde_json::to_value(Scene::default()).map_err(|e| e.to_string())?;
    merge(&mut v, patch);
    normalize(&mut v);
    serde_json::from_value(v).map_err(|e| format!("Babak tidak valid: {e}"))
}

pub async fn call(app: &Arc<App>, name: &str, input: &Value, caller: Caller<'_>) -> Result<Value, String> {
    let input = if input.is_object() { input.clone() } else { json!({}) };
    match name {
        "list_projects" => {
            let active = app.current().ok().and_then(|c| c.project.clone());
            Ok(json!({ "active": active, "projects": app.list() }))
        }
        "get_project" => Ok(lean(&load(app, &input)?)),
        "get_show" => Ok(summary(&*app.current().map_err(|e| e.message().to_string())?)),
        "open_project" => {
            let id = str_arg(&input, "project").ok_or("project wajib diisi")?;
            let (_, c) = app.open(id).await.map_err(|e| e.message().to_string())?;
            Ok(summary(&c))
        }
        "create_project" => {
            let mut p = Project { id: new_id(), ..Default::default() };
            if let Some(n) = str_arg(&input, "name") {
                p.name = n.chars().take(80).collect();
            }
            if let Some(n) = input.get("drones").and_then(Value::as_u64) {
                p.drones = n as usize;
            }
            commit(app, p).await
        }
        "update_settings" => {
            let mut p = load(app, &input)?;
            let patch = input.get("patch").and_then(Value::as_object).ok_or("patch harus berupa objek")?;
            const ALLOWED: [&str; 6] = ["name", "drones", "pad", "limits", "venue", "beat"];
            if let Some(k) = patch.keys().find(|k| !ALLOWED.contains(&k.as_str())) {
                return Err(format!("Kunci \"{k}\" tidak bisa diubah lewat update_settings"));
            }
            let mut v = serde_json::to_value(&p).map_err(|e| e.to_string())?;
            merge(&mut v, &Value::Object(patch.clone()));
            let id = p.id.clone();
            p = serde_json::from_value(v).map_err(|e| format!("Pengaturan tidak valid: {e}"))?;
            p.id = id;
            commit(app, p).await
        }
        "add_scene" => {
            let mut p = load(app, &input)?;
            let mut s = scene_from(input.get("scene").unwrap_or(&Value::Null))?;
            if matches!(s.shape, Shape::Image { .. }) {
                return Err("Formasi gambar dibuat dengan scene_from_image".into());
            }
            s.id = new_id();
            let at = position(&input, p.scenes.len());
            p.scenes.insert(at, s);
            let mut out = commit(app, p).await?;
            out["sceneIndex"] = json!(at);
            Ok(out)
        }
        "update_scene" => {
            let mut p = load(app, &input)?;
            let i = scene_index(&p, &input)?;
            let patch = input.get("patch").filter(|v| v.is_object()).ok_or("patch harus berupa objek")?;
            if patch.get("shape").and_then(|s| s.get("type")).and_then(Value::as_str) == Some("image") {
                return Err("Formasi gambar dibuat dengan scene_from_image".into());
            }
            let mut v = serde_json::to_value(&p.scenes[i]).map_err(|e| e.to_string())?;
            merge(&mut v, patch);
            normalize(&mut v);
            let id = p.scenes[i].id.clone();
            let mut s: Scene = serde_json::from_value(v).map_err(|e| format!("Babak tidak valid: {e}"))?;
            s.id = id;
            p.scenes[i] = s;
            commit(app, p).await
        }
        "remove_scene" => {
            let mut p = load(app, &input)?;
            let i = scene_index(&p, &input)?;
            p.scenes.remove(i);
            commit(app, p).await
        }
        "move_scene" => {
            let mut p = load(app, &input)?;
            let i = scene_index(&p, &input)?;
            let s = p.scenes.remove(i);
            let at = position(&input, p.scenes.len());
            p.scenes.insert(at, s);
            commit(app, p).await
        }
        "scene_from_image" => {
            let mut p = load(app, &input)?;
            let bytes = image_bytes(&input, &caller)?;
            let invert = input.get("invert").and_then(Value::as_bool).unwrap_or(false);
            let points = heavy(move || image_points::extract(&bytes, invert))
                .await
                .map_err(|e| e.message().to_string())??;
            let mut s = Scene {
                id: new_id(),
                name: str_arg(&input, "name").unwrap_or("Gambar").chars().take(60).collect(),
                shape: Shape::Image { points },
                light: Light { kind: LightKind::Image, ..Light::default() },
                ..Scene::default()
            };
            if let Some(v) = input.get("size").and_then(Value::as_f64) {
                s.size = Some(v);
            }
            if let Some(v) = input.get("altitude").and_then(Value::as_f64) {
                s.altitude = v;
            }
            if let Some(v) = input.get("hold").and_then(Value::as_f64) {
                s.hold = v;
            }
            let at = position(&input, p.scenes.len());
            p.scenes.insert(at, s);
            let mut out = commit(app, p).await?;
            out["sceneIndex"] = json!(at);
            Ok(out)
        }
        "get_live_status" => {
            let mut s = app.live().snapshot();
            if let Some(u) = s.get_mut("units").and_then(Value::as_array_mut) {
                u.truncate(30);
            }
            if let Some(a) = s.get_mut("alerts").and_then(Value::as_array_mut) {
                a.truncate(15);
            }
            Ok(s)
        }
        _ => Err(format!("Alat \"{name}\" tidak dikenal")),
    }
}

fn image_bytes(input: &Value, caller: &Caller<'_>) -> Result<Vec<u8>, String> {
    use base64::Engine;
    if let Some(i) = input.get("attachment").and_then(Value::as_u64) {
        return match caller {
            Caller::Chat(images) => images.get(i as usize).map(|im| im.bytes.clone()).ok_or_else(|| format!("Lampiran #{i} tidak ada")),
            Caller::Mcp => Err("Klien MCP tidak punya lampiran; pakai image_base64 atau image_path".into()),
        };
    }
    if let Some(b) = str_arg(input, "image_base64") {
        let b = b.split_once("base64,").map_or(b, |(_, d)| d);
        return base64::engine::general_purpose::STANDARD.decode(b.trim()).map_err(|e| format!("image_base64 rusak: {e}"));
    }
    if let Some(path) = str_arg(input, "image_path") {
        if !matches!(caller, Caller::Mcp) {
            return Err("image_path hanya untuk klien MCP lokal".into());
        }
        let ext = path.rsplit('.').next().unwrap_or("").to_lowercase();
        if !["png", "jpg", "jpeg", "webp"].contains(&ext.as_str()) {
            return Err("image_path harus berkas PNG, JPEG, atau WebP".into());
        }
        return std::fs::read(path).map_err(|e| format!("Tidak bisa membaca {path}: {e}"));
    }
    Err("Sebutkan attachment, image_base64, atau image_path".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merge_patch_follows_rfc7396() {
        let mut a = json!({ "a": 1, "b": { "c": 2, "d": 3 }, "e": [1, 2] });
        merge(&mut a, &json!({ "a": null, "b": { "c": 5 }, "e": [9] }));
        assert_eq!(a, json!({ "b": { "c": 5, "d": 3 }, "e": [9] }));
    }

    #[test]
    fn partial_scene_keeps_defaults() {
        let s = scene_from(&json!({ "shape": { "type": "ring" }, "light": { "a": "#ff0000" } })).unwrap();
        assert!(matches!(s.shape, Shape::Ring));
        assert_eq!(s.light.a, "#ff0000");
        assert_eq!(s.light.b, Light::default().b);
        assert_eq!(s.hold, Scene::default().hold);
        assert!(matches!(scene_from(&json!({ "shape": { "type": "heart" } })).unwrap().shape, Shape::Heart { fill: true }));
    }

    #[test]
    fn every_tool_has_an_object_schema() {
        for d in definitions() {
            assert_eq!(d["input_schema"]["type"], "object", "{}", d["name"]);
        }
    }
}
