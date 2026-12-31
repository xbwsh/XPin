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
    ];
    let opts = WindowOptions {
        focus: false,
        show: false,
        ..Default::default()
    };
    let handle = cx
        .update(|cx| {
            cx.open_window(opts, move |win, cx| {
                cx.new(|cx| XPin::new(win, cx, vec!["--still".into(), "--light".into()]))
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
            app.dark = Some(false);
            app.overlay = None;
            app.work = [
                crate::model::Desk::new(crate::data::Mode::Perf),
                crate::model::Desk::new(crate::data::Mode::Charge),
            ];
            let src = Source::Device(0);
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
