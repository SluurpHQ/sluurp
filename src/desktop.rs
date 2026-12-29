//! A compiled app in a window of its own.
//!
//! Double-clicked, a compiled binary serves its app on localhost. Where it
//! showed that in whatever browser the machine calls its own, it can instead
//! draw it in a window with nothing around it — no address bar, no tabs, no
//! other pages — using the web view the system already has: WebView2 on
//! Windows, WebKit on macOS, WebKitGTK on Linux. The same engine the browser
//! would have used, without the browser.
//!
//! Why a feature rather than always: on Linux the bindings need WebKitGTK's
//! development packages at build time, which a machine that only ever serves
//! has no reason to install. Built without `--features desktop`, or built
//! with it on a machine whose web view is missing at run time, the app opens
//! a browser as it always did. A window is the nicer way to show it, never
//! the only way.
//!
//! The event loop must own the main thread — every one of these platforms
//! insists on it — so the server runs on a thread of its own and tells this
//! where it landed. When the window is closed the process ends, which also
//! ends the server: closing the window is how somebody quits an application.

/// Whether this build can render a window at all.
pub const fn available() -> bool {
    cfg!(feature = "desktop")
}

/// Show `url` in a window called `title`. Returns only if no window could be
/// made; otherwise it runs until the window is closed and the process ends.
#[cfg(feature = "desktop")]
pub fn show(title: &str, url: &str) -> anyhow::Result<()> {
    use tao::dpi::LogicalSize;
    use tao::event::{Event, StartCause, WindowEvent};
    use tao::event_loop::{ControlFlow, EventLoopBuilder};
    use tao::window::WindowBuilder;
    use wry::WebViewBuilder;

    let events = EventLoopBuilder::new().build();
    let window = WindowBuilder::new()
        .with_title(title)
        .with_inner_size(LogicalSize::new(1180.0, 820.0))
        .with_min_inner_size(LogicalSize::new(380.0, 480.0))
        .build(&events)?;
    // Kept alive by the closure below: dropped, the view would go with it.
    let _view = WebViewBuilder::new()
        .with_url(url)
        .with_back_forward_navigation_gestures(true)
        .build(&window)?;

    events.run(move |event, _, flow| {
        *flow = ControlFlow::Wait;
        match event {
            Event::NewEvents(StartCause::Init) => tracing::debug!("the window is up"),
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                // Closing the window is quitting: the server goes with it.
                *flow = ControlFlow::Exit;
            }
            _ => {}
        }
    })
}

/// Without the feature there is no window to show, and the caller opens a browser.
#[cfg(not(feature = "desktop"))]
pub fn show(_title: &str, _url: &str) -> anyhow::Result<()> {
    anyhow::bail!("this build has no window: compile with --features desktop")
}
