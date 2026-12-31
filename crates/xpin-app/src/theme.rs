use crate::data::{Metric, Mode};
use gpui::{prelude::*, *};
use std::borrow::Cow;

pub struct Art;

impl AssetSource for Art {
    fn load(&self, path: &str) -> anyhow::Result<Option<Cow<'static, [u8]>>> {
        match path {
            "perf.png" => return Ok(Some(Cow::Borrowed(include_bytes!("../assets/perf.png")))),
            "charge.png" => return Ok(Some(Cow::Borrowed(include_bytes!("../assets/charge.png")))),
            _ => {}
        }
        // XPin's outline symbols are bundled so no system icon font is required.
        let d = match path {
            "phone" => "M7 2H17Q19 2 19 4V20Q19 22 17 22H7Q5 22 5 20V4Q5 2 7 2ZM10 5H14M11 19H13",
            "history" => "M3 4V10H9 M3 10A9.3 9.3 0 1 1 5 18 M12 7V12L16 14",
            "chart" => "M3 3V21H22 M6 15L11 10L14 13L21 5M17 5H21V9",
            "find" => "M10 3A7 7 0 1 0 10 17A7 7 0 1 0 10 3ZM15 15L21 21",
            "wifi" => {
                "M2 8Q12 -1 22 8M5 12Q12 5.4 19 12M8.6 15.6Q12 12.5 15.4 15.6M11.4 19A.6 .6 0 1 0 12.6 19A.6 .6 0 1 0 11.4 19"
            }
            "usb" => "M8 2H16V8H8ZM6 8H18V13A6 6 0 0 1 6 13ZM12 19V23M11 5V6M13 5V6",
            "link" => {
                "M10 14L14 10M10 7L13 4A5 5 0 0 1 20 11L17 14M14 17L11 20A5 5 0 0 1 4 13L7 10"
            }
            "down" => "M6 9L12 15L18 9",
            "left" => "M15 5L8 12L15 19",
            "right" => "M9 5L16 12L9 19",
            "swap" => "M4 8H20L16 4M20 16H4L8 20",
            "plus" => "M4 12H20M12 4V20",
            "minus" => "M4 12H20",
            "x" => "M5 5L19 19M5 19L19 5",
            "check" => "M4 12L10 18L20 6",
            "settings" => {
                "M9 2L8 5L5 5L2 10L4 12L2 14L5 19H8L9 22H15L16 19H19L22 14L20 12L22 10L19 5H16L15 2ZM12 8A4 4 0 1 0 12 16A4 4 0 1 0 12 8Z"
            }
            "info" => "M12 2A10 10 0 1 0 12 22A10 10 0 1 0 12 2ZM12 11V17M12 7V7.4",
            "sun" => {
                "M12 7A5 5 0 1 0 12 17A5 5 0 1 0 12 7ZM12 1V3M12 21V23M1 12H3M21 12H23M4 4L5.5 5.5M18.5 18.5L20 20M4 20L5.5 18.5M18.5 5.5L20 4"
            }
            "moon" => "M20.7 14A9.1 9.1 0 0 1 10 3.3A9 9 0 1 0 20.7 14Z",
            "multi" => "M4 4H20Q22 4 22 6V18Q22 20 20 20H4Q2 20 2 18V6Q2 4 4 4ZM9 4V20M15 4V20",
            "apps" => {
                "M4 3H9Q10 3 10 4V9Q10 10 9 10H4Q3 10 3 9V4Q3 3 4 3ZM15 3H20Q21 3 21 4V9Q21 10 20 10H15Q14 10 14 9V4Q14 3 15 3ZM4 14H9Q10 14 10 15V20Q10 21 9 21H4Q3 21 3 20V15Q3 14 4 14ZM15 14H20Q21 14 21 15V20Q21 21 20 21H15Q14 21 14 20V15Q14 14 15 14Z"
            }
            "single" => "M4 4H20Q22 4 22 6V18Q22 20 20 20H4Q2 20 2 18V6Q2 4 4 4Z",
            "expand" => "M14 4H20V10M20 4L14 10M4 14V20H10M4 20L10 14",
            "camera" => {
                "M3 7H7L9 4H15L17 7H21Q22 7 22 9V18Q22 20 20 20H4Q2 20 2 18V9Q2 7 3 7ZM12 9A4 4 0 1 0 12 17A4 4 0 1 0 12 9Z"
            }
            "refresh" => "M3 4V10H9M21 20V14H15M3.4 10A9 9 0 0 1 20 7M20.6 14A9 9 0 0 1 4 17",
            "reset" => "M3 3V10H10M3.7 9A9 9 0 1 1 4 16",
            "export" => "M12 15V2M7 7L12 2L17 7M4 11V20Q4 22 6 22H18Q20 22 20 20V11",
            "folder" => "M2 5Q2 4 4 4H9L12 7H20Q22 7 22 9V18Q22 20 20 20H4Q2 20 2 18ZM3 10H21",
            "list" => "M3 5H4M8 5H21M3 12H4M8 12H21M3 19H4M8 19H21",
            "play" => "M7 4L20 12L7 20Z",
            "pause" => "M7 5H9V19H7ZM15 5H17V19H15Z",
            "stop" => "M6 5H18Q19 5 19 6V18Q19 19 18 19H6Q5 19 5 18V6Q5 5 6 5Z",
            "layers" => "M2 7L12 2L22 7L12 12ZM2 12L12 17L22 12M2 17L12 22L22 17",
            "select" => {
                "M3 8V5H7M10.5 5H13.5M17 5H21V8M21 11V13M21 16V19H17M10.5 19H13.5M7 19H3V16M3 11V13"
            }
            "sliders" => {
                "M3 5H6M10 5H21M3 12H14M18 12H21M3 19H6M10 19H21M6 5A2 2 0 1 0 10 5A2 2 0 1 0 6 5ZM14 12A2 2 0 1 0 18 12A2 2 0 1 0 14 12ZM6 19A2 2 0 1 0 10 19A2 2 0 1 0 6 19Z"
            }
            "timer" => "M12 6A8 8 0 1 0 12 22A8 8 0 1 0 12 6ZM9 2H15M12 2V6M18 8L20 6M12 14L15 10",
            "pulse" => "M1 12H5L8 4L12 20L16 7L19 12H23",
            "speed" => {
                "M3.5 18A10 10 0 1 1 20.5 18ZM12 14L17 8M5.4 13H6.5M7.3 8.9L8.1 9.7M12 7V8M17.5 13H18.6"
            }
            "low" => "M12 3V16M6 10L12 16L18 10M4 21H20",
            "bolt" => "M14 2L4 14H11L10 22L20 10H13Z",
            "temp" => "M9 14V5A3 3 0 0 1 15 5V14A5 5 0 1 1 9 14ZM12 11V18M18 6H21M18 10H20",
            "cpu" => {
                "M5 5H19V19H5ZM9 9H15V15H9ZM9 2V5M15 2V5M9 19V22M15 19V22M2 9H5M2 15H5M19 9H22M19 15H22"
            }
            "battery" => {
                "M4 6H17Q19 6 19 8V16Q19 18 17 18H4Q2 18 2 16V8Q2 6 4 6ZM22 10V14M6 10V14M10 10V14M14 10V14"
            }
            "trash" => "M3 6H21M8 6V3H16V6M6 6L7 21H17L18 6M10 10V17M14 10V17",
            "undo" => "M3 4V11H10M3 11L8 7A8 8 0 1 1 7 19",
            "range" => "M3 12H21M7 8L3 12L7 16M17 8L21 12L17 16",
            "star" => "M12 2Q12 12 2 12Q12 12 12 22Q12 12 22 12Q12 12 12 2ZM4 2V6M2 4H6",
            "mountain" => "M1 18L9 5L14 13L17 9L23 18ZM6 10L10 12L12 10",
            "file" => "M5 2H14L20 8V22H5ZM14 2V8H20M9 12H16M9 16H16",
            "more" => {
                "M4 11A1 1 0 1 0 4 13A1 1 0 1 0 4 11ZM12 11A1 1 0 1 0 12 13A1 1 0 1 0 12 11ZM20 11A1 1 0 1 0 20 13A1 1 0 1 0 20 11"
            }
            _ => return Ok(None),
        };
        let svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24"><path fill="none" stroke="black" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round" d="{d}"/></svg>"#
        );
        Ok(Some(Cow::Owned(svg.into_bytes())))
    }
    fn list(&self, _: &str) -> anyhow::Result<Vec<SharedString>> {
        Ok(Vec::new())
    }
}

pub fn color(value: u32) -> Hsla {
    rgb(value).into()
}
#[derive(Clone, Copy)]
pub struct Theme {
    pub dark: bool,
    pub mode: Mode,
    pub bg: Hsla,
    pub rail: Hsla,
    pub panel: Hsla,
    pub text: Hsla,
    pub muted: Hsla,
    pub line: Hsla,
    pub chip: Hsla,
    pub accent: Hsla,
    pub active: Hsla,
    pub red: Hsla,
    pub green: Hsla,
    pub purple: Hsla,
    pub amber: Hsla,
    pub blue: Hsla,
    pub teal: Hsla,
}

impl Theme {
    pub fn new(mode: Mode, dark: bool) -> Self {
        // See Sources/XPinCore/Style.swift and XPinPerfTest/Appearance.swift.
        let pair = |day, night| color(if dark { night } else { day });
        let green = pair(0x008f78, 0x52debf);
        let blue = pair(0x1565ce, 0x73baff);
        Self {
            dark,
            mode,
            bg: pair(0xf5f7fa, 0x0d1116),
            rail: pair(0xedf1f5, 0x13171d),
            panel: pair(0xffffff, 0x171d24),
            text: pair(0x19212c, 0xf0f5fc),
            muted: pair(0x546476, 0x9eb0bd),
            line: pair(0xdde3ea, 0x2e3742),
            chip: pair(0xf2f4f7, 0x232c37),
            blue,
            green,
            accent: if mode == Mode::Perf { blue } else { green },
            active: if mode == Mode::Perf {
                pair(0xdceafc, 0x1c3349)
            } else {
                pair(0xd4f0e9, 0x103d34)
            },
            red: pair(0xb82c35, 0xff8580),
            purple: pair(0x7344ba, 0xbfa3ff),
            amber: pair(0x996000, 0xfac973),
            teal: pair(0x007d83, 0x49d5d7),
        }
    }
    pub fn metric(self, m: Metric) -> Hsla {
        use Metric::*;
        match m {
            Fps => self.blue,
            Low | Tail => self.purple,
            Cpu | Amps => self.teal,
            Temp | Peak => self.red,
            Level => self.green,
            Power if self.mode == Mode::Charge => self.blue,
            Power => self.amber,
            P95 | P99 | Volts => self.purple,
        }
    }
    pub fn series(self, n: usize) -> Hsla {
        [self.accent, self.purple, self.amber, self.red, self.teal][n % 5]
    }
    pub fn panel(self) -> Div {
        col()
            .bg(self.panel)
            .border_1()
            .border_color(self.line)
            .rounded(px(13.))
    }
}

pub fn row() -> Div {
    div().flex().flex_row().items_center()
}
pub fn col() -> Div {
    div().flex().flex_col()
}
pub fn space() -> Div {
    div().flex_1()
}
pub fn text(value: impl Into<SharedString>, size: f32, c: Hsla) -> Div {
    div()
        .text_size(px(size))
        .line_height(px((size * 1.35).ceil()))
        .text_color(c)
        .whitespace_nowrap()
        .child(value.into())
}
pub fn strong(value: impl Into<SharedString>, size: f32, c: Hsla) -> Div {
    text(value, size, c).font_weight(FontWeight::SEMIBOLD)
}
pub fn icon(name: &'static str, size: f32, c: Hsla) -> Svg {
    svg().path(name).size(px(size)).flex_none().text_color(c)
}
pub fn metric_icon(m: Metric) -> &'static str {
    use Metric::*;
    match m {
        Fps => "speed",
        Low | Tail => "low",
        Cpu => "cpu",
        Temp => "temp",
        Power | Volts | Amps => "bolt",
        Level => "battery",
        _ => "pulse",
    }
}
pub fn rule(c: Hsla) -> Div {
    div().h(px(1.)).w_full().flex_none().bg(c)
}
pub fn vline(h: f32, c: Hsla) -> Div {
    div().w(px(1.)).h(px(h)).flex_none().bg(c)
}
pub fn dot(c: Hsla, r: f32) -> Div {
    div().size(px(r)).flex_none().rounded_full().bg(c)
}
pub fn chip(s: impl Into<SharedString>, c: Hsla) -> Div {
    row()
        .flex_none()
        .gap(px(5.))
        .bg(c.opacity(0.10))
        .rounded_full()
        .h(px(23.))
        .px(px(9.))
        .child(dot(c, 6.))
        .child(strong(s, 11.5, c))
}
pub fn logo(mode: Mode, edge: f32) -> Div {
    // PerfTest's SidebarIcon already has a 24 px transparent inset on each
    // edge of the 256 px canvas. The ChargeTest iconset is full-bleed.
    // GPUI passes the image's own radii to the renderer. Rounding only its
    // parent clips the child to a rectangle, leaving square opaque corners.
    let tile = edge * (208. / 256.);
    let image = match mode {
        Mode::Perf => img("perf.png").size(px(edge)),
        Mode::Charge => img("charge.png")
            .size(px(tile))
            .rounded(px(tile * (8. / 36.))),
    };
    row()
        .justify_center()
        .size(px(edge))
        .flex_none()
        .child(image.flex_none())
}
pub fn app_icon(n: usize, edge: f32) -> Div {
    let (hi, lo, mark) = [
        (0x47c9fc, 0x2447c5, "mountain"),
        (0xf5ba6c, 0xce4563, "star"),
        (0x9583fa, 0x4a26af, "camera"),
        (0x47c4ae, 0x066a70, "mountain"),
        (0x3cbdea, 0x1164c6, "chart"),
    ][n % 5];
    row()
        .size(px(edge))
        .flex_none()
        .rounded(px(edge * 0.245))
        .justify_center()
        .bg(linear_gradient(
            157.,
            linear_color_stop(rgb(hi), 0.),
            linear_color_stop(rgb(lo), 1.),
        ))
        .child(icon(mark, edge * 0.73, color(0xffffff)))
}
