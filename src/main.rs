use drone_studio::server::{App, serve, start_engine};
use std::{net::SocketAddr, path::PathBuf};

const HELP: &str = "Drone Studio: studio, operator, dan viewer pertunjukan drone

  drone-studio [opsi]
  drone-studio mcp [--port <nomor>]   jembatan MCP stdio ke aplikasi yang sedang berjalan

  --headless       tanpa jendela; buka alamat yang dicetak di peramban
  --lan            izinkan perangkat lain di jaringan menonton (tidak bisa memerintah)
  --port <nomor>   port server (bawaan 7788, atau port kosong bila terpakai)
  --data <folder>  tempat menyimpan proyek dan musik

AI di dalam aplikasi memakai ANTHROPIC_API_KEY dari lingkungan.
Klien MCP HTTP: http://127.0.0.1:<port>/mcp";

struct Args {
    headless: bool,
    mcp: bool,
    lan: bool,
    port: Option<u16>,
    data: Option<PathBuf>,
}

fn args() -> Result<Args, String> {
    let mut a = Args { headless: cfg!(not(feature = "desktop")), mcp: false, lan: false, port: None, data: None };
    let mut it = std::env::args().skip(1);
    while let Some(k) = it.next() {
        match k.as_str() {
            "mcp" => a.mcp = true,
            "--headless" => a.headless = true,
            "--lan" => a.lan = true,
            "--port" => a.port = Some(it.next().and_then(|v| v.parse().ok()).ok_or("--port perlu nomor port")?),
            "--data" => a.data = Some(it.next().ok_or("--data perlu nama folder")?.into()),
            "-h" | "--help" => {
                println!("{HELP}");
                std::process::exit(0);
            }
            // Finder di macOS lama menambahkan argumen ini.
            k if k.starts_with("-psn") => {}
            k => return Err(format!("Opsi {k} tidak dikenal\n\n{HELP}")),
        }
    }
    Ok(a)
}

/// Alamat yang dipakai sistem untuk keluar; `connect` UDP tidak mengirim paket.
fn lan_ip() -> Option<std::net::IpAddr> {
    let s = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect("192.0.2.1:9").ok()?;
    s.local_addr().ok().map(|a| a.ip()).filter(|ip| !ip.is_loopback())
}

fn main() -> anyhow::Result<()> {
    let a = args().unwrap_or_else(|e| {
        eprintln!("{e}");
        std::process::exit(2)
    });
    if a.mcp {
        return drone_studio::ai::mcp::bridge(a.port.unwrap_or(7788));
    }
    let dir = a.data.clone().unwrap_or_else(|| dirs::data_dir().unwrap_or_else(|| ".".into()).join("Drone Studio"));
    let app = App::new(dir)?;
    let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build()?;
    let ip = if a.lan { [0, 0, 0, 0] } else { [127, 0, 0, 1] };
    let listener = rt.block_on(async {
        let bind = |p: u16| tokio::net::TcpListener::bind(SocketAddr::from((ip, p)));
        match (bind(a.port.unwrap_or(7788)).await, a.port) {
            (Err(_), None) => bind(0).await,
            (r, _) => r,
        }
    })?;
    let url = format!("http://127.0.0.1:{}", listener.local_addr()?.port());
    println!("Drone Studio berjalan di {url}");
    if a.lan {
        match lan_ip() {
            Some(ip) => println!("Penonton di jaringan yang sama: http://{ip}:{}", listener.local_addr()?.port()),
            None => println!("Komputer ini belum terhubung ke jaringan"),
        }
    }
    start_engine(app.clone());
    if a.headless {
        return rt.block_on(async {
            tokio::select! {
                r = serve(app, listener) => r.map_err(Into::into),
                _ = tokio::signal::ctrl_c() => Ok(()),
            }
        });
    }
    rt.spawn(serve(app.clone(), listener));
    #[cfg(feature = "desktop")]
    drone_studio::window::open(&url, move || app.busy())?;
    Ok(())
}
