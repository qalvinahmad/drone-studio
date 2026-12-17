//! Jendela aplikasi native yang menampilkan antarmuka.

use tao::{
    dpi::LogicalSize,
    event::{Event, WindowEvent},
    event_loop::{ControlFlow, EventLoopBuilder},
    window::WindowBuilder,
};
use wry::WebViewBuilder;

/// Nama yang belum terpakai di folder tujuan.
fn vacant(dir: &std::path::Path, name: &std::ffi::OsStr) -> std::path::PathBuf {
    let p = dir.join(name);
    let (stem, ext) = (p.file_stem().unwrap_or(name).to_string_lossy().into_owned(), p.extension().map(|e| e.to_string_lossy().into_owned()));
    let mut out = p.clone();
    let mut k = 1;
    while out.exists() {
        k += 1;
        out = dir.join(match &ext {
            Some(e) => format!("{stem} {k}.{e}"),
            None => format!("{stem} {k}"),
        });
    }
    out
}

/// Permintaan keluar dari menu aplikasi.
struct Quit;

pub fn open(url: &str, busy: impl Fn() -> bool + 'static) -> anyhow::Result<()> {
    let events = EventLoopBuilder::<Quit>::with_user_event().build();
    #[cfg(target_os = "macos")]
    let _menu = menu(events.create_proxy());
    let window = WindowBuilder::new()
        .with_title("Drone Studio")
        .with_theme(Some(tao::window::Theme::Dark))
        .with_inner_size(LogicalSize::new(1440.0, 900.0))
        .with_min_inner_size(LogicalSize::new(1024.0, 680.0))
        .build(&events)?;
    let home = format!("{url}/");
    let web = WebViewBuilder::new()
        .with_url(url)
        .with_background_color((6, 10, 26, 255))
        .with_navigation_handler(move |u| u.starts_with(&home) || u.starts_with("blob:"))
        .with_autoplay(true)
        .with_download_started_handler(|_, path| {
            let Some(dir) = dirs::download_dir() else { return false };
            let name = path.file_name().map(|n| n.to_owned()).unwrap_or_else(|| "unduhan".into());
            *path = vacant(&dir, &name);
            true
        });
    #[cfg(not(target_os = "linux"))]
    let view = web.build(&window)?;
    #[cfg(target_os = "linux")]
    let view = {
        use tao::platform::unix::WindowExtUnix;
        use wry::WebViewBuilderExtUnix;
        web.build_gtk(window.default_vbox().ok_or_else(|| anyhow::anyhow!("GTK tidak tersedia"))?)?
    };
    events.run(move |event, _, flow| {
        *flow = ControlFlow::Wait;
        if matches!(event, Event::WindowEvent { event: WindowEvent::CloseRequested, .. } | Event::UserEvent(Quit)) {
            if busy() {
                let _ = view.evaluate_script("window.dispatchEvent(new Event('ds-close-refused'))");
            } else {
                *flow = ControlFlow::Exit;
            }
        }
    });
}

/// Tanpa menu Edit, Cmd+C/V/X tidak berfungsi di WebView macOS.
#[cfg(target_os = "macos")]
fn menu(proxy: tao::event_loop::EventLoopProxy<Quit>) -> muda::Menu {
    use muda::{Menu, MenuEvent, MenuItem, PredefinedMenuItem as P, Submenu};
    let app = Submenu::new("Drone Studio", true);
    // Bukan item keluar bawaan: itu langsung mematikan proses tanpa bertanya.
    let quit = MenuItem::new("Keluar dari Drone Studio", true, "Cmd+Q".parse().ok());
    let id = quit.id().clone();
    let proxy = std::sync::Mutex::new(proxy);
    MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |e: MenuEvent| {
        if e.id == id {
            if let Ok(p) = proxy.lock() {
                let _ = p.send_event(Quit);
            }
        }
    })));
    let edit = Submenu::new("Edit", true);
    let _ = app.append_items(&[&P::hide(None), &P::separator(), &quit]);
    let _ = edit.append_items(&[&P::undo(None), &P::redo(None), &P::separator(), &P::cut(None), &P::copy(None), &P::paste(None), &P::select_all(None)]);
    let menu = Menu::new();
    let _ = menu.append_items(&[&app, &edit]);
    menu.init_for_nsapp();
    menu
}
