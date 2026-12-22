#![windows_subsystem = "windows"]

mod input;

use input::{Edge, Rumble};
use std::path::PathBuf;
use tao::{
    dpi::{LogicalSize, PhysicalPosition, PhysicalSize},
    event::{Event, WindowEvent},
    event_loop::{ControlFlow, EventLoopBuilder},
    platform::windows::{IconExtWindows, WindowBuilderExtWindows, WindowExtWindows},
    window::{Fullscreen, Icon, Theme, Window, WindowBuilder},
};
use webview2_com::{Microsoft::Web::WebView2::Win32::*, NavigationCompletedEventHandler, ProcessFailedEventHandler};
use windows::{
    Win32::{
        Foundation::{ERROR_ALREADY_EXISTS, GetLastError},
        System::Threading::CreateMutexW,
        UI::WindowsAndMessaging::*,
    },
    core::{HSTRING, PCWSTR, w},
};
use wry::{
    MemoryUsageLevel, NewWindowResponse, PermissionKind, PermissionResponse, Rect, WebContext, WebView,
    WebViewBuilder, WebViewBuilderExtWindows, WebViewExtWindows,
};

const TV_URL: &str = "https://api-partner.spotify.com/tvapp?platform=vidaa";
const CLASS: PCWSTR = w!("SpotifyTV");
const BACKGROUND: (u8, u8, u8, u8) = (18, 18, 18, 255);

enum UserEvent {
    Key(u16, Edge),
    ToggleFullscreen,
    Load,
    Offline,
    Exit,
}

fn trusted(url: &str) -> bool {
    // about: and data: are how WebView2 shows our own offline page.
    let own = url == "about:blank" || url.starts_with("data:text/html");
    let entry = url
        .strip_prefix("https://api-partner.spotify.com/tvapp")
        .is_some_and(|rest| rest.is_empty() || rest.starts_with(['?', '#']));
    own || entry || url.starts_with("https://tv.scdn.co/vidaa/")
}

/// Largest whole 16:9 frame, centred. The page is always 1920x1080 CSS pixels and zoom does the
/// scaling: at 1280 wide or less the TV app switches to 720p artwork, which looks blurry enlarged.
fn frame(width: u32, height: u32, scale: f64) -> (u32, u32, u32, u32, f64) {
    let unit = (width / 16).min(height / 9).max(1);
    let (w, h) = (unit * 16, unit * 9);
    (width.saturating_sub(w) / 2, height.saturating_sub(h) / 2, w, h, unit as f64 / 120.0 / scale)
}

fn layout(window: &Window, webview: &WebView) {
    let size = window.inner_size();
    if size.width == 0 || size.height == 0 {
        return; // minimised
    }
    let (x, y, w, h, zoom) = frame(size.width, size.height, window.scale_factor());
    let _ = webview.set_bounds(Rect {
        position: PhysicalPosition::new(x, y).into(),
        size: PhysicalSize::new(w, h).into(),
    });
    let _ = webview.zoom(zoom);
}

/// How much larger than 1920x1080 the page can get on any connected screen.
fn artwork_scale(window: &Window) -> f64 {
    let fit = |size: PhysicalSize<u32>| (size.width as f64 / 1920.0).min(size.height as f64 / 1080.0);
    window.available_monitors().map(|m| fit(m.size())).fold(1.0, f64::max)
}

/// True if another copy is running; brings that one to the front.
fn already_running() -> bool {
    unsafe {
        // The handle is deliberately kept until the process ends.
        let mutex = CreateMutexW(None, false, w!("SpotifyTV.SingleInstance"));
        if mutex.is_err() || GetLastError() != ERROR_ALREADY_EXISTS {
            return false;
        }
        if let Ok(window) = FindWindowW(CLASS, None) {
            if IsIconic(window).as_bool() {
                let _ = ShowWindow(window, SW_RESTORE);
            }
            let _ = SetForegroundWindow(window);
        }
        true
    }
}

fn main() {
    if already_running() {
        return;
    }
    if let Err(error) = run() {
        let text = HSTRING::from(format!(
            "Spotify TV could not start.\n\n{error}\n\nIt needs the Microsoft Edge WebView2 Runtime, which is part of Windows 11."
        ));
        unsafe { MessageBoxW(None, &text, w!("Spotify TV"), MB_OK | MB_ICONERROR) };
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let fullscreen = !std::env::args().any(|arg| arg == "--windowed");
    let window = WindowBuilder::new()
        .with_title("Spotify TV")
        .with_window_classname("SpotifyTV")
        .with_inner_size(LogicalSize::new(1280, 720))
        .with_min_inner_size(LogicalSize::new(480, 270))
        .with_theme(Some(Theme::Dark))
        .with_background_color(BACKGROUND)
        .with_fullscreen(fullscreen.then_some(Fullscreen::Borderless(None)))
        .build(&event_loop)?;
    // 1 is the icon winresource embeds.
    window.set_window_icon(Icon::from_resource(1, None).ok());
    // Taskbar and Alt+Tab; without its own size they enlarge the small one.
    window.set_taskbar_icon(Icon::from_resource(1, Some(PhysicalSize::new(256, 256))).ok());

    let data = PathBuf::from(std::env::var_os("LOCALAPPDATA").ok_or("LOCALAPPDATA is not set")?).join("SpotifyTV");
    let mut context = WebContext::new(Some(data));
    let proxy = event_loop.create_proxy();
    let (rumble, rumbles) = std::sync::mpsc::channel();
    let webview = WebViewBuilder::new_with_web_context(&mut context)
        .with_background_color(BACKGROUND)
        .with_autoplay(true)
        .with_devtools(false)
        .with_browser_accelerator_keys(false)
        .with_default_context_menus(false)
        .with_initialization_script(
            include_str!("shim.js")
                .replace("__SCALE__", &artwork_scale(&window).to_string())
                .replace("__MOTION__", include_str!("motion.css"))
                .replace("__KEYBOARD_CSS__", include_str!("keyboard.css"))
                .replace("/*__KEYBOARD__*/", include_str!("keyboard.js")),
        )
        .with_navigation_handler(|url| trusted(&url))
        .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
        .with_download_started_handler(|_, _| false)
        .with_permission_handler(|kind| match kind {
            PermissionKind::Autoplay => PermissionResponse::Allow,
            // Includes protected media, which WebView2 allows by default without a prompt.
            PermissionKind::Other => PermissionResponse::Default,
            _ => PermissionResponse::Deny,
        })
        .with_ipc_handler(move |request| {
            let _ = match request.body().as_str() {
                "fullscreen" => proxy.send_event(UserEvent::ToggleFullscreen).is_ok(),
                "retry" => proxy.send_event(UserEvent::Load).is_ok(),
                "exit" => proxy.send_event(UserEvent::Exit).is_ok(),
                "move" => rumble.send(Rumble::Move).is_ok(),
                "edge" => rumble.send(Rumble::Edge).is_ok(),
                _ => false,
            };
        })
        .build_as_child(&window)?;

    let (failed, crashed) = (event_loop.create_proxy(), event_loop.create_proxy());
    unsafe {
        let core = webview.webview();
        let mut token = Default::default();
        core.add_NavigationCompleted(
            &NavigationCompletedEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else { return Ok(()) };
                let (mut ok, mut status) = Default::default();
                args.IsSuccess(&mut ok)?;
                args.WebErrorStatus(&mut status)?;
                // Cancelled means our own navigation rule said no; the current page stays.
                if !ok.as_bool() && status != COREWEBVIEW2_WEB_ERROR_STATUS_OPERATION_CANCELED {
                    let _ = failed.send_event(UserEvent::Offline);
                }
                Ok(())
            })),
            &mut token,
        )?;
        core.add_ProcessFailed(
            &ProcessFailedEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else { return Ok(()) };
                let mut kind = Default::default();
                args.ProcessFailedKind(&mut kind)?;
                let _ = crashed.send_event(match kind {
                    COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED => UserEvent::Load,
                    COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED => UserEvent::Exit,
                    _ => return Ok(()), // WebView2 restarts its other helpers itself
                });
                Ok(())
            })),
            &mut token,
        )?;
    }

    // Size first: the TV app measures the page once, while loading.
    layout(&window, &webview);
    webview.load_url(TV_URL)?;
    let _ = webview.focus();

    let (hwnd, keys) = (window.hwnd(), event_loop.create_proxy());
    std::thread::spawn(move || {
        input::run(hwnd, rumbles, |code, edge| {
            let _ = keys.send_event(UserEvent::Key(code, edge));
        })
    });

    let mut minimized = false;
    event_loop.run(move |event, _, flow| {
        let _ = &context; // must outlive the webview
        *flow = ControlFlow::Wait;
        match event {
            Event::UserEvent(UserEvent::Key(code, edge)) => {
                let kind = if edge == Edge::Up { "keyup" } else { "keydown" };
                let _ = webview.evaluate_script(&format!("__key('{kind}',{code},{})", edge == Edge::Repeat));
            }
            Event::UserEvent(UserEvent::ToggleFullscreen) => {
                let next = window.fullscreen().is_none().then_some(Fullscreen::Borderless(None));
                window.set_fullscreen(next);
            }
            Event::UserEvent(UserEvent::Load) => {
                let _ = webview.load_url(TV_URL);
            }
            Event::UserEvent(UserEvent::Offline) => {
                let _ = webview.load_html(include_str!("offline.html"));
            }
            Event::UserEvent(UserEvent::Exit)
            | Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => *flow = ControlFlow::Exit,
            Event::WindowEvent { event: WindowEvent::Focused(true), .. } => {
                let _ = webview.focus();
            }
            Event::WindowEvent { event: WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. }, .. } => {
                layout(&window, &webview);
                if minimized != window.is_minimized() {
                    minimized = !minimized;
                    // Music keeps playing; Windows just gets the page's memory back.
                    let _ = webview.set_visible(!minimized);
                    let _ = webview.set_memory_usage_level(if minimized {
                        MemoryUsageLevel::Low
                    } else {
                        MemoryUsageLevel::Normal
                    });
                }
            }
            _ => {}
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_tv_app_and_our_own_page_can_be_opened() {
        for url in [TV_URL, "https://api-partner.spotify.com/tvapp", "https://tv.scdn.co/vidaa/v2/x/index.html", "about:blank"] {
            assert!(trusted(url), "{url}");
        }
        for url in [
            "https://api-partner.spotify.com/tvapp.evil",
            "https://api-partner.spotify.com.evil.example/tvapp",
            "https://tv.scdn.co.evil.example/vidaa/",
            "http://tv.scdn.co/vidaa/",
            "https://open.spotify.com/",
            "file:///C:/",
        ] {
            assert!(!trusted(url), "{url}");
        }
    }

    #[test]
    fn css_survives_being_pasted_into_a_js_template_string() {
        for css in [include_str!("motion.css"), include_str!("keyboard.css")] {
            assert!(!css.contains(['`', '\\', '$']));
        }
    }

    #[test]
    fn frame_is_centred_16_by_9_and_1920_wide_in_css_pixels() {
        assert_eq!(frame(1920, 1080, 1.0), (0, 0, 1920, 1080, 1.0));
        assert_eq!(frame(1280, 800, 1.0), (0, 40, 1280, 720, 80.0 / 120.0));
        assert_eq!(frame(3440, 1440, 1.0), (440, 0, 2560, 1440, 160.0 / 120.0));
        let (_, _, w, _, zoom) = frame(3840, 2160, 1.5);
        assert_eq!((w as f64 / zoom / 1.5).round(), 1920.0);
    }
}
