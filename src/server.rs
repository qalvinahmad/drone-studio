//! Server lokal: API HTTP, WebSocket, dan berkas antarmuka yang ditanam.
//!
//! Hanya perangkat ini yang boleh mengubah atau memerintah. Perangkat lain di
//! jaringan (bila `--lan` dipakai) hanya bisa menonton.

use crate::{choreo::{bake::{Show, bake}, image_points, validate::{Report, validate}}, demo, export, live::{Command, Live}, model::Project};
use axum::{
    Json, Router,
    body::{Body, Bytes},
    extract::{ConnectInfo, DefaultBodyLimit, Path, Query, Request, State, WebSocketUpgrade, ws::{Message, WebSocket}},
    http::{HeaderMap, HeaderValue, Method, StatusCode, Uri, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use rust_embed::RustEmbed;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    net::{IpAddr, SocketAddr},
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard, RwLock},
    time::{Duration, Instant},
};

#[derive(RustEmbed)]
#[folder = "ui/dist"]
#[allow_missing = true]
struct Ui;

pub struct Current {
    pub(crate) show: Arc<Show>,
    pub(crate) report: Report,
    pub(crate) revision: u64,
    /// `None` bila pertunjukan berasal dari berkas impor.
    pub(crate) project: Option<String>,
}

pub struct App {
    dir: PathBuf,
    current: RwLock<Option<Arc<Current>>>,
    revision: std::sync::atomic::AtomicU64,
    live: Mutex<Live>,
    /// Penyimpanan dan kompilasi diurutkan agar hasil lama tidak menimpa yang baru.
    write: tokio::sync::Mutex<()>,
    pub(crate) ai: crate::ai::Chats,
}

pub struct Failure(StatusCode, String);
impl Failure {
    pub fn message(&self) -> &str {
        &self.1
    }
}
impl IntoResponse for Failure {
    fn into_response(self) -> Response {
        (self.0, Json(json!({ "error": self.1 }))).into_response()
    }
}
pub(crate) fn bad(m: impl Into<String>) -> Failure {
    Failure(StatusCode::UNPROCESSABLE_ENTITY, m.into())
}
fn missing(m: &str) -> Failure {
    Failure(StatusCode::NOT_FOUND, m.into())
}
pub(crate) fn internal(e: impl std::fmt::Display) -> Failure {
    Failure(StatusCode::INTERNAL_SERVER_ERROR, e.to_string())
}
pub(crate) type Res<T> = Result<T, Failure>;
pub(crate) type S = State<Arc<App>>;

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

impl App {
    pub fn new(dir: PathBuf) -> anyhow::Result<Arc<Self>> {
        std::fs::create_dir_all(dir.join("projects"))?;
        std::fs::create_dir_all(dir.join("music"))?;
        let app = Self {
            dir,
            current: RwLock::new(None),
            revision: 1.into(),
            live: Mutex::new(Live::new()),
            write: tokio::sync::Mutex::new(()),
            ai: Default::default(),
        };
        if app.list().is_empty() {
            app.save(&demo::project()).map_err(|e| anyhow::anyhow!(e.1))?;
        }
        Ok(Arc::new(app))
    }

    /// Menutup aplikasi saat terbang akan memutus aliran kendali ke armada.
    pub fn busy(&self) -> bool {
        self.live().busy()
    }

    pub(crate) fn live(&self) -> MutexGuard<'_, Live> {
        self.live.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn file(&self, id: &str) -> Res<PathBuf> {
        if valid_id(id) { Ok(self.dir.join("projects").join(format!("{id}.json"))) } else { Err(missing("Proyek tidak ditemukan")) }
    }

    pub(crate) fn read(&self, id: &str) -> Res<Project> {
        let b = std::fs::read(self.file(id)?).map_err(|_| missing("Proyek tidak ditemukan"))?;
        serde_json::from_slice(&b).map_err(|e| bad(format!("Berkas proyek rusak: {e}")))
    }

    fn save(&self, p: &Project) -> Res<()> {
        let path = self.file(&p.id)?;
        let tmp = path.with_extension("tmp");
        let body = serde_json::to_vec_pretty(p).map_err(internal)?;
        std::fs::write(&tmp, body).and_then(|_| std::fs::rename(&tmp, &path)).map_err(internal)
    }

    pub(crate) fn list(&self) -> Vec<Value> {
        let mut v: Vec<(std::time::SystemTime, Value)> = std::fs::read_dir(self.dir.join("projects"))
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                let id = e.file_name().to_str()?.strip_suffix(".json")?.to_string();
                let p = self.read(&id).ok()?;
                let t = e.metadata().ok()?.modified().ok()?;
                Some((t, json!({ "id": p.id, "name": p.name, "drones": p.drones, "scenes": p.scenes.len() })))
            })
            .collect();
        v.sort_by_key(|e| std::cmp::Reverse(e.0));
        v.into_iter().map(|e| e.1).collect()
    }

    fn publish(&self, show: Show, project: Option<String>) -> Arc<Current> {
        let report = validate(&show);
        let revision = self.revision.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let c = Arc::new(Current { show: Arc::new(show), report, revision, project });
        *self.current.write().unwrap_or_else(|e| e.into_inner()) = Some(c.clone());
        c
    }

    pub(crate) fn current(&self) -> Res<Arc<Current>> {
        self.current.read().unwrap_or_else(|e| e.into_inner()).clone().ok_or_else(|| missing("Belum ada pertunjukan"))
    }

    /// Revisi pertunjukan aktif; berubah setiap kali sesuatu diterbitkan.
    pub(crate) fn revision(&self) -> u64 {
        self.current.read().unwrap_or_else(|e| e.into_inner()).as_ref().map_or(0, |c| c.revision)
    }

    /// Simpan, hitung ulang, periksa, lalu jadikan aktif. Dipakai editor dan alat AI.
    pub(crate) async fn commit(self: &Arc<Self>, p: Project) -> Res<Arc<Current>> {
        p.check().map_err(bad)?;
        let _g = self.write.lock().await;
        self.save(&p)?;
        let b = self.clone();
        heavy(move || b.publish(bake(&p), Some(p.id.clone()))).await
    }

    pub(crate) async fn open(self: &Arc<Self>, id: &str) -> Res<(Project, Arc<Current>)> {
        let _g = self.write.lock().await;
        let p = self.read(id)?;
        p.check().map_err(bad)?;
        let b = self.clone();
        let c = heavy({ let p = p.clone(); move || b.publish(bake(&p), Some(p.id.clone())) }).await?;
        Ok((p, c))
    }
}

pub(crate) fn describe(c: &Current) -> Value {
    json!({
        "revision": c.revision,
        "project": c.project,
        "name": c.show.name,
        "n": c.show.n,
        "rate": c.show.rate,
        "frames": c.show.frames(),
        "duration": c.show.duration(),
        "segments": c.show.segments,
        "notes": c.show.notes,
        "limits": c.show.limits,
        "venue": c.show.venue,
        "music": c.show.music,
        "report": c.report,
    })
}

pub(crate) async fn heavy<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Res<T> {
    tokio::task::spawn_blocking(f).await.map_err(|_| internal("Perhitungan gagal"))
}

async fn projects(State(a): S) -> Json<Value> {
    Json(json!(a.list()))
}

async fn open_project(State(a): S, Path(id): Path<String>) -> Res<Json<Value>> {
    let (p, c) = a.open(&id).await?;
    Ok(Json(json!({ "project": p, "show": describe(&c) })))
}

/// Membaca tanpa mengganti pertunjukan aktif; dipakai antarmuka untuk
/// mengikuti perubahan dari AI atau klien MCP.
async fn get_project(State(a): S, Path(id): Path<String>) -> Res<Json<Project>> {
    Ok(Json(a.read(&id)?))
}

async fn put_project(State(a): S, Path(id): Path<String>, Json(mut p): Json<Project>) -> Res<Json<Value>> {
    p.id = id;
    let c = a.commit(p).await?;
    Ok(Json(describe(&c)))
}

async fn delete_project(State(a): S, Path(id): Path<String>) -> Res<StatusCode> {
    let _g = a.write.lock().await;
    std::fs::remove_file(a.file(&id)?).map_err(|_| missing("Proyek tidak ditemukan"))?;
    Ok(StatusCode::NO_CONTENT)
}

async fn show_info(State(a): S) -> Res<Json<Value>> {
    Ok(Json(describe(&*a.current()?)))
}

/// The show in `show-core`'s binary form, evaluated in the browser by the
/// same code compiled to WebAssembly.
async fn show_data(State(a): S, Path(rev): Path<u64>) -> Res<Response> {
    let c = a.current()?;
    if c.revision != rev {
        return Err(Failure(StatusCode::CONFLICT, "Versi pertunjukan sudah berganti".into()));
    }
    let out = show_core::codec::encode(&c.show.source);
    Ok(([(header::CONTENT_TYPE, "application/octet-stream")], out).into_response())
}

async fn import_show(State(a): S, body: Bytes) -> Res<Json<Value>> {
    let _g = a.write.lock().await;
    let b = a.clone();
    let c = heavy(move || export::import_skyc(body.to_vec()).map(|s| b.publish(s, None))).await?.map_err(bad)?;
    Ok(Json(describe(&c)))
}

#[derive(Deserialize)]
struct Invert {
    #[serde(default)]
    invert: bool,
}

async fn image_to_points(Query(q): Query<Invert>, body: Bytes) -> Res<Json<Value>> {
    let p = heavy(move || image_points::extract(&body, q.invert)).await?.map_err(bad)?;
    Ok(Json(json!({ "points": p })))
}

async fn download(State(a): S, Path(kind): Path<String>) -> Res<Response> {
    let c = a.current()?;
    let base: String = c.show.name.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    let (bytes, name) = match kind.as_str() {
        "skyc" => (heavy(move || export::skyc(&c.show)).await?.map_err(internal)?, format!("{base}.skyc")),
        "csv" => (heavy(move || export::csv(&c.show)).await?.map_err(internal)?, format!("{base}-csv.zip")),
        "log" => (serde_json::to_vec_pretty(&a.live().log()).map_err(internal)?, "catatan-penerbangan.json".into()),
        _ => return Err(missing("Format tidak dikenal")),
    };
    let h = [
        (header::CONTENT_TYPE, "application/octet-stream".to_string()),
        (header::CONTENT_DISPOSITION, format!("attachment; filename=\"{name}\"")),
    ];
    Ok((h, bytes).into_response())
}

#[derive(Deserialize)]
struct Named {
    name: String,
}

async fn put_music(State(a): S, Query(q): Query<Named>, body: Bytes) -> Res<Json<Value>> {
    let ext = q.name.rsplit('.').next().unwrap_or("").to_lowercase();
    if !["mp3", "m4a", "aac", "wav", "ogg", "flac"].contains(&ext.as_str()) {
        return Err(bad("Pakai berkas MP3, M4A, WAV, OGG, atau FLAC"));
    }
    // Nama dari isi: berkas sama tidak disimpan dua kali dan nama asli tidak
    // pernah dipakai sebagai jalur.
    let hash = body.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ *b as u64).wrapping_mul(0x100_0000_01b3));
    let file = format!("{hash:016x}.{ext}");
    tokio::fs::write(a.dir.join("music").join(&file), &body).await.map_err(internal)?;
    Ok(Json(json!({ "file": file, "name": q.name })))
}

/// Mendukung `Range` karena pemutar audio WebKit mewajibkannya.
async fn get_music(State(a): S, Path(file): Path<String>, h: HeaderMap) -> Res<Response> {
    let ok = file.split_once('.').is_some_and(|(n, e)| valid_id(n) && valid_id(e));
    if !ok {
        return Err(missing("Musik tidak ditemukan"));
    }
    let data = tokio::fs::read(a.dir.join("music").join(&file)).await.map_err(|_| missing("Musik tidak ditemukan"))?;
    let mime = mime_guess::from_path(&file).first_or_octet_stream().to_string();
    let len = data.len();
    let range = h.get(header::RANGE).and_then(|v| v.to_str().ok()).and_then(|v| v.strip_prefix("bytes=")).and_then(|v| {
        let (s, e) = v.split_once('-')?;
        let (s, e) = if s.is_empty() {
            (len.saturating_sub(e.parse().ok()?), len.checked_sub(1)?)
        } else {
            (s.parse().ok()?, if e.is_empty() { len.checked_sub(1)? } else { e.parse::<usize>().ok()?.min(len.checked_sub(1)?) })
        };
        (s <= e).then_some((s, e))
    });
    let r = Response::builder().header(header::CONTENT_TYPE, mime).header(header::ACCEPT_RANGES, "bytes");
    match range {
        Some((s, e)) => r
            .status(StatusCode::PARTIAL_CONTENT)
            .header(header::CONTENT_RANGE, format!("bytes {s}-{e}/{len}"))
            .body(Body::from(data[s..=e].to_vec())),
        None => r.body(Body::from(data)),
    }
    .map_err(internal)
}

async fn live_load(State(a): S) -> Res<StatusCode> {
    let c = a.current()?;
    a.live().load(c.show.clone(), &c.report, c.revision).map_err(bad)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn live_command(State(a): S, Json(c): Json<Command>) -> Res<StatusCode> {
    a.live().command(c).map_err(bad)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn me(ConnectInfo(from): ConnectInfo<SocketAddr>) -> Json<Value> {
    Json(json!({ "operator": is_local(from.ip()) }))
}

async fn socket(State(a): S, up: WebSocketUpgrade) -> Response {
    up.on_upgrade(move |s| feed(a, s))
}

async fn feed(a: Arc<App>, mut s: WebSocket) {
    let mut tick = tokio::time::interval(Duration::from_millis(66));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut k = 0u32;
    loop {
        tokio::select! {
            _ = tick.tick() => {
                // 15 Hz for small fleets; big ones every third tick (5 Hz),
                // status about once a second.
                let (frame, status) = {
                    let l = a.live();
                    let big = l.fleet_size() > 5000;
                    let skip = big && k % 3 != 0;
                    let every = if big { 15 } else { 4 };
                    (if skip { None } else { Some(l.frame()) }, (k % every == 0).then(|| l.snapshot()))
                };
                k = k.wrapping_add(1);
                if let Some(v) = status {
                    if s.send(Message::Text(v.to_string().into())).await.is_err() { return }
                }
                if let Some(frame) = frame {
                    if s.send(Message::Binary(frame.into())).await.is_err() { return }
                }
            }
            m = s.recv() => match m {
                Some(Ok(Message::Close(_))) | Some(Err(_)) | None => return,
                _ => {}
            }
        }
    }
}

async fn asset(uri: Uri) -> Response {
    let path = uri.path().trim_start_matches('/');
    if path.starts_with("api/") {
        return missing("Alamat tidak dikenal").into_response();
    }
    let (file, name) = match Ui::get(path) {
        Some(f) if !path.is_empty() => (f, path),
        _ => match Ui::get("index.html") {
            Some(f) => (f, "index.html"),
            None => return (StatusCode::NOT_FOUND, "Antarmuka belum dibangun. Jalankan `npm run build` di folder ui.").into_response(),
        },
    };
    let mime = mime_guess::from_path(name).first_or_octet_stream().to_string();
    let cache = if name.starts_with("assets/") { "public, max-age=31536000, immutable" } else { "no-cache" };
    ([(header::CONTENT_TYPE, mime), (header::CACHE_CONTROL, cache.into())], file.data.into_owned()).into_response()
}

fn is_local(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v) => v.is_loopback(),
        IpAddr::V6(v) => v.is_loopback() || v.to_ipv4_mapped().is_some_and(|v| v.is_loopback()),
    }
}

/// Nama host tanpa port.
fn host_name(h: &str) -> &str {
    match h.strip_prefix('[') {
        Some(r) => r.split(']').next().unwrap_or(""),
        None => h.split(':').next().unwrap_or(""),
    }
}

/// Tiga lapis: hanya host berupa alamat IP/localhost (menangkal DNS rebinding),
/// asal permintaan harus sama dengan host (menangkal situs lain yang menyusup
/// lewat peramban), dan perubahan hanya dari perangkat ini.
fn refuse(from: IpAddr, req: &Request) -> Option<&'static str> {
    let h = |k| req.headers().get(k).and_then(|v: &HeaderValue| v.to_str().ok());
    let host = h(header::HOST).unwrap_or("");
    let name = host_name(host);
    if name != "localhost" && name.parse::<IpAddr>().is_err() {
        return Some("Host tidak dikenal");
    }
    if let Some(o) = h(header::ORIGIN) {
        let o = o.strip_prefix("http://").unwrap_or("");
        let dev = cfg!(debug_assertions) && o == "localhost:5173";
        if o != host && !dev {
            return Some("Permintaan dari situs lain ditolak");
        }
    }
    if !matches!(*req.method(), Method::GET | Method::HEAD) && !is_local(from) {
        return Some("Perangkat ini hanya bisa menonton");
    }
    None
}

async fn guard(ConnectInfo(from): ConnectInfo<SocketAddr>, req: Request, next: Next) -> Response {
    if let Some(why) = refuse(from.ip(), &req) {
        return Failure(StatusCode::FORBIDDEN, why.into()).into_response();
    }
    let mut r = next.run(req).await;
    let hs = r.headers_mut();
    hs.insert("x-content-type-options", HeaderValue::from_static("nosniff"));
    hs.insert("x-frame-options", HeaderValue::from_static("DENY"));
    hs.insert("cross-origin-resource-policy", HeaderValue::from_static("same-origin"));
    r
}

pub fn router(app: Arc<App>) -> Router {
    Router::new()
        .route("/api/me", get(me))
        .route("/api/projects", get(projects))
        // POST karena membuka proyek mengganti pertunjukan aktif.
        .route("/api/projects/{id}", get(get_project).post(open_project).put(put_project).delete(delete_project))
        .route("/api/show", get(show_info).post(import_show))
        .route("/api/show/{rev}/data", get(show_data))
        .route("/api/image", post(image_to_points))
        .route("/api/export/{kind}", get(download))
        .route("/api/music", post(put_music))
        .route("/api/music/{file}", get(get_music))
        .route("/api/live/load", post(live_load))
        .route("/api/live", post(live_command))
        .route("/api/ws", get(socket))
        .route("/api/ai", get(crate::ai::chat::status).post(crate::ai::chat::send))
        .route("/mcp", post(crate::ai::mcp::post).get(crate::ai::mcp::stream).delete(crate::ai::mcp::stream))
        .fallback(asset)
        .layer(DefaultBodyLimit::max(200 << 20))
        .layer(middleware::from_fn(guard))
        .with_state(app)
}

/// Putaran kendali 50 Hz di utas sendiri agar tidak terganggu beban server.
pub fn start_engine(app: Arc<App>) {
    std::thread::Builder::new()
        .name("kendali".into())
        .spawn(move || {
            let step = Duration::from_millis(20);
            let mut last = Instant::now();
            loop {
                std::thread::sleep(step.saturating_sub(last.elapsed()));
                let now = Instant::now();
                // Setelah laptop tertidur, jangan melompat jauh dalam satu langkah.
                let dt = (now - last).as_secs_f64().min(0.1);
                last = now;
                app.live().tick(dt);
            }
        })
        .expect("utas kendali");
}

pub async fn serve(app: Arc<App>, l: tokio::net::TcpListener) -> std::io::Result<()> {
    axum::serve(l, router(app).into_make_service_with_connect_info::<SocketAddr>()).await
}
