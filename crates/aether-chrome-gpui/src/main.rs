//! Standalone DX11 / DirectWrite GPUI browser chrome binary (`aether-gpui`).

use aether_chrome_gpui::AetherGpuiShell;
use gpui::{
    App, Bounds, Focusable as _, TitlebarOptions, WindowBackgroundAppearance, WindowBounds,
    WindowOptions, prelude::*, px, size,
};
use gpui_platform::application;

fn main() {
    application().run(|cx: &mut App| {
        cx.on_window_closed(|cx, _window_id| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();

        let bounds = Bounds::centered(None, size(px(1400.0), px(900.0)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some("Aether Browser — GPUI Native Shell".into()),
                appears_transparent: true,
                traffic_light_position: None,
            }),
            window_background: WindowBackgroundAppearance::Opaque,
            focus: true,
            show: true,
            ..Default::default()
        };

        let opening = cx.open_window(options, |_, cx| cx.new(AetherGpuiShell::new));
        cx.spawn(async move |cx| {
            let win = opening.await?;
            cx.update(|cx| {
                let _ = win.update(cx, |shell, window, cx| {
                    window.focus(&shell.focus_handle(cx), cx);
                    cx.activate(true);
                });
            });
            gpui::Result::<()>::Ok(())
        })
        .detach_and_log_err(cx);
    });
}
