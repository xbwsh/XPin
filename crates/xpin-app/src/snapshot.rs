//! Optional visual checks. Render our own GPUI scene to the platform GPU, then
//! read back just that render target. No desktop capture or recorded user data.
use crate::{
    Art, Overlay, XPin,
    data::Metric,
    model::{Page, Source},
};
use gpui::{prelude::*, *};
use std::{path::PathBuf, time::Duration};

pub fn run(out: PathBuf) {
    std::fs::create_dir(&out).expect("choose an unused, writable snapshot directory");
    gpui_platform::application()
        .with_assets(Art)
        .run(move |cx: &mut App| {
            cx.spawn(async move |cx| {
                if let Err(e) = render(out, cx).await {
                    eprintln!("Could not render XPin previews: {e:#}");
                    std::process::exit(1);
                }
                cx.update(|cx| cx.quit());
            })
            .detach();
        });
}

async fn render(out: PathBuf, cx: &mut AsyncApp) -> anyhow::Result<()> {
    let cases = &[
        "performance",
        "multi",
        "selection",
        "charging",
        "analysis",
        "dark",
        "records",
        "switch",
        "switch-dark",
        "charge-dark",
        "smoothness",
        "metrics",
        "apps",
        "thermal",
        "wireless",
        "menu",
        "charge-analysis",
        "small",
        "small-multi",
        "small-selection",
        "small-charging",
        "small-analysis",
        "small-live",
        "small-connection",
        "small-live-ios-install",
        "small-live-ios-progress",
        "small-live-ios-store",
        "small-live-ios-stopped",
        "small-live-ios-driver",
        "small-live-ios-ready",
        "small-live-ios-cancelled",
        "small-live-iphone",
        "small-live-iphone-image",
        "small-live-iphone-busy",
        "small-live-iphone-charge",
        "small-apps",
        "small-meter",
        "small-charge-ready",
        "live-empty",
        "live-ready",
        "live-recording",
        "live-charging",
        "live-connection",
        "live-wifi",
        "live-thermal",
    ];
    let opts = WindowOptions {
        focus: false,
        show: false,
        ..Default::default()
    };
    let handle = cx
        .update(|cx| {
            cx.open_window(opts, move |win, cx| {
                cx.new(|cx| {
                    XPin::new(
                        win,
                        cx,
                        vec!["--demo".into(), "--still".into(), "--light".into()],
                    )
                })
            })
        })
        .await?;
    let mut previous = None;
    let mut light_icon = None;
    let mut dark_icon = None;
    for &name in cases {
        let narrow = name.starts_with("small");
        let extent = if narrow {
            size(px(960.), px(600.))
        } else {
            size(px(1340.), px(912.))
        };
        let resize = previous != Some(narrow);
        previous = Some(narrow);
        handle.update(cx, |app, win, cx| {
            // A hidden D3D11 window starts with a 1x1 render target.
            if resize {
                win.resize(extent);
            }
            app.index = 0;
            app.demo = true;
            app.dark = Some(false);
            app.overlay = None;
            app.work = [
                crate::model::Desk::new(crate::data::Mode::Perf),
                crate::model::Desk::new(crate::data::Mode::Charge),
            ];
            let src = Source::Device(0);
            if name.contains("live")
                || matches!(
                    name,
                    "small-connection" | "small-apps" | "small-meter" | "small-charge-ready"
                )
            {
                prepare_live_case(app, name);
            }
            match name {
                "multi" | "small-multi" => app.work[0].board = true,
                "charging" | "small-charging" => app.index = 1,
                "analysis" | "small-analysis" => app.work[0].page = Page::Analysis,
                "charge-analysis" => {
                    app.index = 1;
                    app.work[1].page = Page::Analysis;
                }
                "records" => app.work[0].page = Page::Records,
                "dark" => app.dark = Some(true),
                "switch" | "switch-dark" => {
                    app.dark = Some(name == "switch-dark");
                    app.overlay = Some(Overlay::Switch);
                }
                "charge-dark" => {
                    app.index = 1;
                    app.dark = Some(true);
                }
                "selection" | "small-selection" | "menu" => {
                    let s = &mut app.work[0].devices[0];
                    s.line.set_selection(Some((48., 88.)));
                    if narrow {
                        s.extra.push(Metric::Cpu);
                    }
                    if name == "menu" {
                        app.overlay = Some(Overlay::Chart(src, point(px(678.), px(577.))));
                    }
                }
                "smoothness" => app.overlay = Some(Overlay::Smooth(src)),
                "metrics" => app.overlay = Some(Overlay::Metrics(src)),
                "thermal" => app.overlay = Some(Overlay::Thermal(src)),
                "wireless" => app.overlay = Some(Overlay::Wifi(1)),
                "apps" => {
                    app.work[0].device = 1;
                    app.overlay = Some(Overlay::Apps(1));
                }
                _ => {}
            }
            cx.notify();
        })?;
        // Let the native resize event and asynchronous icon loads complete.
        if resize {
            cx.background_executor()
                .timer(Duration::from_millis(200))
                .await;
        }
        let rgba = cx.update_window(handle.into(), |_, window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
            window.render_to_image()
        })??;
        anyhow::ensure!(
            rgba.width() > 50 && rgba.height() > 50,
            "empty render target"
        );
        if matches!(name, "performance" | "charging" | "dark" | "charge-dark") {
            // Compare the actual D3D11/Metal output. The two source PNGs have
            // different alpha insets, so checking their nominal sizes is insufficient.
            let scale = rgba.width() as f32 / 1340.;
            let icon = icon_bounds(scale, |x, y| rgba.get_pixel(x, y).0)?;
            let reference = if name.ends_with("dark") {
                &mut dark_icon
            } else {
                &mut light_icon
            };
            let expected = *reference.get_or_insert(icon);
            anyhow::ensure!(
                icon.into_iter()
                    .zip(expected)
                    .all(|(a, b)| a.abs_diff(b) <= 1),
                "mismatched sidebar icon bounds in {name}: {icon:?} vs {expected:?}"
            );
            println!("sidebar {name}: {icon:?}");
        }
        println!("{}   {} x {}", name, rgba.width(), rgba.height());
        rgba.save(out.join(format!("{name}.png")))?;
    }
    Ok(())
}

/// Find the visible tile inside the 44 pt logo slot without depending on DPI.
fn icon_bounds(scale: f32, pixel: impl Fn(u32, u32) -> [u8; 4]) -> anyhow::Result<[u32; 4]> {
    let at = |v: f32| (v * scale).round() as u32;
    let rail = pixel(at(6.), at(47.));
    let (mut left, mut top, mut right, mut bottom) = (u32::MAX, u32::MAX, 0u32, 0u32);
    for y in at(24.)..at(70.) {
        for x in at(13.)..at(59.) {
            if pixel(x, y) != rail {
                left = left.min(x);
                right = right.max(x);
                top = top.min(y);
                bottom = bottom.max(y);
            }
        }
    }
    let ideal = at(44. * 208. / 256.);
    anyhow::ensure!(
        left < right
            && top < bottom
            && (right - left + 1).abs_diff(ideal) <= 2
            && (bottom - top + 1).abs_diff(ideal) <= 2,
        "incorrect sidebar logo inset"
    );
    for x in [left + 1, right - 1] {
        for y in [top + 1, bottom - 1] {
            anyhow::ensure!(pixel(x, y) == rail, "square corner in sidebar logo");
        }
    }
    Ok([left, top, right, bottom])
}

// Simulate the protocol, never a physical device, for offline UI regression checks.
fn prepare_live_case(app: &mut XPin, name: &str) {
    use crate::{capture::Hardware, data::Mode, model::Desk};
    use serde_json::json;
    use xpin_device::Event;
    app.demo = false;
    app.hardware = Hardware::default();
    app.apple = Default::default();
    app.work = [Desk::empty(Mode::Perf), Desk::empty(Mode::Charge)];
    if name == "live-empty" {
        return;
    }
    let event = |kind: &str, mode: &str, data| Event {
        id: 7,
        mode: mode.into(),
        op: "start".into(),
        kind: kind.into(),
        key: "fixture".into(),
        message: String::new(),
        data,
    };
    app.hardware
        .apply(
            event(
                "devices",
                "",
                json!({"phones":[{
        "key":"fixture","name":"Android 测试设备","platform":"Android","usb":true,"wifi":true
    }],"notices":if name == "small-connection" {vec!["HarmonyOS · 未找到 hdc.exe。请使用完整便携包，或将 DevEco SDK 的 toolchains 目录放入 tools。","iOS · 无法连接 Apple 移动设备服务。请检查 USB 驱动。"]} else {vec![]},"recorder":true,
        "adb":true,"adb_bundled":true,"hdc":name != "small-connection","apple":name != "small-connection",
        "apple_provider":"xpin-ios","failed":["iOS"]}),
            ),
            &mut app.work,
        )
        .unwrap();
    match name {
        s if s.starts_with("small-live-iphone") => {
            for desk in &mut app.work {
                let phone = &mut desk.devices[0];
                phone.platform = "iOS".into();
                phone.os = "iOS".into();
                phone.device = "iPhone 测试设备".into();
            }
            app.hardware.discovery.phones[0].platform = "iOS".into();
            match s {
                "small-live-iphone-image" => app.overlay = Some(Overlay::AppleImage(0)),
                "small-live-iphone-busy" => {
                    app.overlay = Some(Overlay::AppleImage(0));
                    app.hardware.preparing = Some((7, "fixture".into()));
                    app.hardware.menu_busy = true;
                    app.dark = Some(true);
                }
                "small-live-iphone-charge" => app.index = 1,
                _ => {}
            }
        }
        s if s.starts_with("small-live-ios-") => {
            use xpin_device::apple::{Action, Outcome, Service, Status};
            let disc = &mut app.hardware.discovery;
            let service = match s {
                "small-live-ios-ready" | "small-live-ios-driver" => Service::Running,
                "small-live-ios-cancelled" | "small-live-ios-stopped" => Service::Stopped,
                _ => Service::Missing,
            };
            disc.apple = service == Service::Running;
            app.apple.status = Status {
                service,
                usb: Some(1),
                problem: if s == "small-live-ios-driver" { 28 } else { 0 },
            };
            match s {
                "small-live-ios-ready" => {
                    disc.phones.push(xpin_device::Phone {
                        key: "test".into(),
                        name: "iPhone".into(),
                        platform: "iOS".into(),
                        usb: true,
                        wifi: false,
                    });
                }
                "small-live-ios-progress" => app.apple.working = Some(Action::Install),
                "small-live-ios-store" => app.apple.feedback = Some(Ok(Outcome::Store)),
                "small-live-ios-cancelled" => app.apple.feedback = Some(Ok(Outcome::Cancelled)),
                "small-live-ios-driver" => app.dark = Some(true),
                "small-live-ios-stopped" => app.index = 1,
                _ => {}
            }
            app.overlay = Some(Overlay::AppleSetup);
        }
        "small-apps" => {
            app.hardware.choices = (0..25).map(|i| format!("org.example.app{i}")).collect();
            app.overlay = Some(Overlay::Apps(0));
        }
        "small-meter" => {
            app.index = 1;
            app.overlay = Some(Overlay::Meter(0));
        }
        "small-charge-ready" => app.index = 1,
        "small-connection" | "live-connection" => app.overlay = Some(Overlay::Diagnostics),
        "live-thermal" => app.overlay = Some(Overlay::Thermal(Source::Device(0))),
        "live-wifi" => {
            app.hardware.confirmation = Some(("192.168.1.2:5555".into(), "opaque".into()));
            app.overlay = Some(Overlay::Wifi(0));
        }
        "live-recording" | "live-charging" | "small-live" => {
            app.index = usize::from(name == "live-charging");
            let mode = if app.index == 0 { "perf" } else { "charge" };
            let s = &mut app.work[app.index].devices[0];
            if app.index == 0 {
                crate::capture::set_target(s, "org.example.test").unwrap();
            }
            s.probe.as_mut().unwrap().pending = 7;
            app.hardware
                .apply(
                    event("started", mode, json!({"file":"fixture.jsonl"})),
                    &mut app.work,
                )
                .unwrap();
            for i in 0..12 {
                let value = if app.index == 0 {
                    let mut frames = vec![16.67; 55];
                    frames.push(20. + (i % 4) as f64 * 2.);
                    json!({"Seconds":i,"Fps":55+i%4,"FrameMs":frames,"Note":"外接供电，暂停功耗估算"})
                } else {
                    json!({"Seconds":i,"Battery":61+(i/8),"Temperature":32,"Note":"充电中"})
                };
                app.hardware
                    .apply(event("sample", mode, value), &mut app.work)
                    .unwrap();
            }
        }
        _ => {}
    }
}
