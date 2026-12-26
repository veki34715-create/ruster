use tao::dpi::{LogicalPosition, LogicalSize, Position};
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoop};
use tao::window::{Window, WindowBuilder};
use wry::{WebView, WebViewBuilder};

const TITLE: &str = "Ruster";
const WIDTH: f64 = 1240.0;
const HEIGHT: f64 = 820.0;
const MIN_WIDTH: f64 = 960.0;
const MIN_HEIGHT: f64 = 640.0;

fn centered_position(event_loop: &EventLoop<()>) -> Option<Position> {
    let monitor = event_loop.primary_monitor()?;
    let scale = monitor.scale_factor();
    let screen = monitor.size().to_logical::<f64>(scale);
    let origin = monitor.position().to_logical::<f64>(scale);
    let x = (origin.x + (screen.width - WIDTH) / 2.0).max(0.0);
    let y = (origin.y + (screen.height - HEIGHT) / 2.0).max(0.0);
    Some(Position::Logical(LogicalPosition::new(x, y)))
}

fn create_webview(url: &str, window: &Window) -> Result<WebView, String> {
    let builder = WebViewBuilder::new()
        .with_url(url)
        .with_devtools(false);
    match builder.build(window) {
        Ok(webview) => Ok(webview),
        Err(primary_err) => {
            #[cfg(target_os = "linux")]
            {
                use tao::platform::unix::WindowExtUnix;
                use wry::WebViewBuilderExtUnix;
                if let Some(vbox) = window.default_vbox() {
                    return WebViewBuilder::new()
                        .with_url(url)
                        .with_devtools(false)
                        .build_gtk(vbox)
                        .map_err(|err| format!("failed to create webview: {err} ({primary_err})"));
                }
            }
            Err(format!("failed to create webview: {primary_err}"))
        }
    }
}

pub fn run(url: &str) -> Result<(), String> {
    let event_loop = EventLoop::new();
    let mut builder = WindowBuilder::new()
        .with_title(TITLE)
        .with_inner_size(LogicalSize::new(WIDTH, HEIGHT))
        .with_min_inner_size(LogicalSize::new(MIN_WIDTH, MIN_HEIGHT));
    if let Some(position) = centered_position(&event_loop) {
        builder = builder.with_position(position);
    }
    let window = builder
        .build(&event_loop)
        .map_err(|err| format!("failed to create window: {err}"))?;
    let webview = create_webview(url, &window)?;

    let keep_alive = (window, webview);
    event_loop.run(move |event, _, control_flow| {
        let _ = &keep_alive;
        *control_flow = ControlFlow::Wait;
        if let Event::WindowEvent {
            event: WindowEvent::CloseRequested,
            ..
        } = event
        {
            *control_flow = ControlFlow::Exit;
        }
    });
}
