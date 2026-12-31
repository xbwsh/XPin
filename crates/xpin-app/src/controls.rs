use crate::{Act, XPin, theme::*};
use gpui::{prelude::*, *};

#[derive(Clone, Copy)]
pub enum ButtonStyle {
    Neutral,
    Primary,
    Stop,
    Soft,
    Plain,
    Quiet,
    Danger,
}
pub use self::ButtonStyle::*;

#[track_caller]
pub fn hit(body: Div, action: Act, cx: &mut Context<XPin>) -> Stateful<Div> {
    let loc = std::panic::Location::caller();
    body.id(format!("{}-{}-{action:?}", loc.file(), loc.line()))
        .cursor_pointer()
        .active(|s| s.opacity(0.70))
        .on_click(cx.listener(move |app, _, window, cx| {
            cx.stop_propagation();
            app.act(action, window, cx);
        }))
}

#[track_caller]
pub fn btn(
    t: Theme,
    action: Act,
    mark: &'static str,
    label: &str,
    style: ButtonStyle,
    cx: &mut Context<XPin>,
) -> Stateful<Div> {
    let (fg, bg, frame) = match style {
        Neutral => (t.text, t.panel, t.line),
        Primary => (t.bg, t.accent, t.accent),
        Stop => (t.bg, t.red, t.red),
        Soft => (t.accent, t.accent.opacity(0.095), t.accent.opacity(0.15)),
        Plain => (t.accent, transparent_black(), transparent_black()),
        Quiet => (t.muted, transparent_black(), transparent_black()),
        Danger => (t.red, t.red.opacity(0.065), t.red.opacity(0.12)),
    };
    let pad = if label.is_empty() { 8. } else { 11. };
    let inner = row()
        .flex_none()
        .justify_center()
        .gap(px(6.))
        .rounded(px(8.))
        .h(px(34.))
        .px(px(pad))
        .bg(bg)
        .border_1()
        .border_color(frame)
        .when(!mark.is_empty(), |v| v.child(icon(mark, 15., fg)))
        .when(!label.is_empty(), |v| {
            v.child(strong(label.to_string(), 13., fg))
        });
    hit(inner, action, cx).hover(move |s| {
        if matches!(style, Primary | Stop) {
            s.opacity(0.87)
        } else {
            s.bg(t.accent.opacity(0.115))
                .border_color(t.accent.opacity(0.19))
        }
    })
}

#[track_caller]
pub fn tool(
    t: Theme,
    action: Act,
    mark: &'static str,
    label: &str,
    cx: &mut Context<XPin>,
) -> Stateful<Div> {
    btn(t, action, mark, label, Neutral, cx)
        .h(px(29.))
        .px(px(9.))
        .rounded(px(7.))
}

pub fn segment(t: Theme) -> Div {
    row()
        .flex_none()
        .rounded(px(9.))
        .bg(t.text.opacity(0.065))
        .p(px(3.))
        .gap(px(2.))
}
#[track_caller]
pub fn option(
    t: Theme,
    action: Act,
    label: &str,
    picked: bool,
    cx: &mut Context<XPin>,
) -> Stateful<Div> {
    let body = row()
        .px(px(10.))
        .h(px(25.))
        .rounded(px(7.))
        .justify_center()
        .child(strong(
            label.to_string(),
            12.,
            if picked { t.accent } else { t.muted },
        ))
        .when(picked, |v| v.bg(t.panel).shadow_sm());
    hit(body, action, cx).hover(move |s| {
        if picked {
            s
        } else {
            s.bg(t.panel.opacity(0.65))
        }
    })
}
pub fn toggle(t: Theme, on: bool) -> Div {
    row()
        .flex_none()
        .h(px(18.))
        .w(px(32.))
        .px(px(2.))
        .rounded_full()
        .bg(if on { t.accent } else { t.muted.opacity(0.32) })
        .when(on, |v| v.justify_end())
        .child(dot(color(0xffffff), 14.).shadow_sm())
}
pub fn stat(t: Theme, name: &str, value: String, unit: &str, c: Hsla) -> Div {
    col()
        .min_w_0()
        .flex_1()
        .gap(px(4.))
        .child(text(name.to_string(), 12., t.muted).truncate())
        .child(
            row()
                .items_baseline()
                .gap(px(4.))
                .child(strong(value, 19., c).truncate())
                .child(text(unit.to_string(), 11.5, t.muted)),
        )
}
pub fn arrow(t: Theme) -> Svg {
    icon("right", 13., t.muted)
}
pub fn selected_bg(t: Theme, on: bool) -> Hsla {
    if on { t.active } else { transparent_black() }
}
