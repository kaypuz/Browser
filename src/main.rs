// Windows'ta sürüm derlemesinde arkada konsol penceresi açılmasın.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod address;
mod adfilter;
mod blocker;
mod browser;
mod config;
mod library;
mod platform;
mod tabs;

use browser::{Browser, UserEvent};
use tao::dpi::LogicalSize;
use tao::event::{Event, StartCause, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tao::window::{Icon, WindowBuilder};

fn main() {
    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let window = WindowBuilder::new()
        .with_title("Hafif")
        .with_inner_size(LogicalSize::new(1200.0, 800.0))
        .with_min_inner_size(LogicalSize::new(480.0, 320.0))
        .with_window_icon(window_icon())
        .build(&event_loop)
        .expect("pencere açılamadı");

    let mut browser = match Browser::new(window, event_loop.create_proxy()) {
        Ok(browser) => browser,
        Err(err) => {
            eprintln!("hafif: tarayıcı motoru başlatılamadı: {err}");
            #[cfg(windows)]
            eprintln!(
                "Microsoft Edge WebView2 Runtime kurulu olmalı: https://go.microsoft.com/fwlink/p/?LinkId=2124703"
            );
            #[cfg(target_os = "linux")]
            eprintln!(
                "WebKitGTK 4.1 kurulu olmalı (Ubuntu/Debian: sudo apt install libwebkit2gtk-4.1-0)"
            );
            std::process::exit(1);
        }
    };

    event_loop.run(move |event, _, control_flow| {
        match event {
            Event::NewEvents(StartCause::ResumeTimeReached { .. }) => browser.tick(),
            Event::WindowEvent { event, .. } => match event {
                WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => {
                    browser.layout()
                }
                // Sistem teması değişti ("Sistem" seçiliyken arayüz ve sitelere yansısın).
                WindowEvent::ThemeChanged(_) => browser.refresh_theme(),
                WindowEvent::CloseRequested => {
                    browser.shutdown();
                    *control_flow = ControlFlow::Exit;
                    return;
                }
                _ => {}
            },
            Event::UserEvent(event) => browser.handle(event),
            _ => {}
        }
        *control_flow = ControlFlow::WaitUntil(browser.next_tick());
    });
}

/// Pencere ve görev çubuğu simgesi. macOS'ta simgeyi uygulama paketi belirler.
fn window_icon() -> Option<Icon> {
    #[cfg(windows)]
    {
        // build.rs'in .exe'ye gömdüğü simge (1 numaralı kaynak); her boyutu içerir.
        use tao::platform::windows::IconExtWindows;
        Icon::from_resource(1, None).ok()
    }
    #[cfg(target_os = "linux")]
    {
        let rgba = include_bytes!("../assets/hafif-128.rgba");
        Icon::from_rgba(rgba.to_vec(), 128, 128).ok()
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    None
}
