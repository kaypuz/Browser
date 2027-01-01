// Windows'ta sürüm derlemesinde arkada konsol penceresi açılmasın.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod address;
mod adfilter;
mod blocker;
mod browser;
mod config;
mod default_browser;
mod downloads;
mod game;
mod import;
mod launch;
mod library;
mod memory;
mod platform;
mod security;
mod tabs;
mod update;
mod zoom;

use browser::{Browser, UserEvent};
use launch::Launch;
use tao::dpi::LogicalSize;
use tao::event::{Event, StartCause, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tao::window::{Icon, WindowBuilder};

fn main() {
    let launch = Launch::from_args(std::env::args().skip(1));
    // Hafif zaten açıksa istek ona gider; ikinci pencere açılmaz.
    #[cfg(any(windows, target_os = "linux"))]
    let handover = config::Paths::detect().handover;
    #[cfg(any(windows, target_os = "linux"))]
    if launch::hand_over_to_running(&handover, launch.as_ref()) {
        return;
    }

    let mut builder = EventLoopBuilder::<UserEvent>::with_user_event();
    #[cfg(windows)]
    let proxy_slot = {
        use std::cell::RefCell;
        use std::rc::Rc;
        use tao::platform::windows::EventLoopBuilderExtWindows;
        let slot: Rc<RefCell<Option<tao::event_loop::EventLoopProxy<UserEvent>>>> = Rc::default();
        let hook_slot = slot.clone();
        builder.with_msg_hook(move |msg| {
            let Some(launch) = launch::decode_message(&handover, msg) else {
                return false;
            };
            if let (Some(launch), Some(proxy)) = (launch, hook_slot.borrow().as_ref()) {
                let _ = proxy.send_event(UserEvent::Launch(launch));
            }
            true
        });
        slot
    };
    let event_loop = builder.build();
    #[cfg(windows)]
    proxy_slot.borrow_mut().replace(event_loop.create_proxy());
    #[cfg(target_os = "linux")]
    {
        // Ana döngü başka iş parçacığından gelen olayla uyanır.
        let proxy = std::sync::Mutex::new(event_loop.create_proxy());
        launch::listen(&handover, move |launch| {
            if let Ok(proxy) = proxy.lock() {
                let _ = proxy.send_event(UserEvent::Launch(launch));
            }
        });
    }
    let window = WindowBuilder::new();
    // Windows'ta ayrı başlık çubuğu yok: sekmeler en üstte durur, pencere düğmelerini arayüz
    // çizer. Gölge, kenardan boyutlandırma ve ekran kenarına yapıştırma yine sistemindir.
    #[cfg(windows)]
    let window = {
        use tao::platform::windows::WindowBuilderExtWindows;
        window.with_decorations(false).with_undecorated_shadow(true)
    };
    let window = window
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
    if let Some(launch) = launch {
        browser.on_launch(launch);
    }
    #[cfg(windows)]
    launch::set_jump_list();

    event_loop.run(move |event, _, control_flow| {
        match event {
            Event::NewEvents(StartCause::ResumeTimeReached { .. }) => browser.tick(),
            Event::WindowEvent { event, .. } => match event {
                WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => {
                    browser.on_resize()
                }
                // Sistem teması değişti ("Sistem" seçiliyken arayüz ve sitelere yansısın).
                WindowEvent::Focused(true) => browser.on_focus(),
                WindowEvent::ThemeChanged(_) => browser.refresh_theme(),
                WindowEvent::CloseRequested => {
                    browser.shutdown();
                    *control_flow = ControlFlow::Exit;
                    return;
                }
                _ => {}
            },
            Event::UserEvent(UserEvent::Quit) => {
                browser.shutdown();
                *control_flow = ControlFlow::Exit;
                return;
            }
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
