//! The plot consumes the wheel for time zoom, so long lists of graphs
//! also need a visible, draggable vertical scrollbar.
use crate::{XPin, theme::*};
use gpui::{prelude::*, *};

#[derive(Default)]
pub struct Scrolls {
    pub devices: ScrollHandle,
    pub records: ScrollHandle,
    pub analysis: ScrollHandle,
    pub charging: ScrollHandle,
    pub metrics: ScrollHandle,
    pub columns: [ScrollHandle; 5],
}

pub struct ThumbDrag {
    scroll: ScrollHandle,
    start: f32,
    factor: f32,
    offset: f32,
}
impl ThumbDrag {
    pub fn move_to(&self, y: Pixels) {
        let next = self.offset + (f32::from(y) - self.start) * self.factor;
        self.scroll.set_offset(point(
            px(0.),
            px(-next.clamp(0., f32::from(self.scroll.max_offset().y))),
        ));
    }
}

fn thumb(handle: &ScrollHandle) -> Option<(f32, f32, f32)> {
    let h = f32::from(handle.bounds().size.height) - 6.;
    let max = f32::from(handle.max_offset().y);
    if h < 35. || max <= 1. {
        return None;
    }
    let length = (h * h / (h + max)).max(30.);
    let factor = max / (h - length);
    let top = 3. + (-f32::from(handle.offset().y)).clamp(0., max) / factor;
    Some((top, length, factor))
}

pub fn scroll_view(
    key: impl Into<ElementId>,
    handle: &ScrollHandle,
    body: Div,
    t: Theme,
    cx: &mut Context<XPin>,
) -> Div {
    let paint = handle.clone();
    let drag = handle.clone();
    let rail = div()
        .absolute()
        .right(px(0.))
        .top(px(0.))
        .bottom(px(0.))
        .w(px(8.))
        .occlude()
        .child(
            canvas(
                |_, _, _| {},
                move |b, _, window, _| {
                    if let Some((top, len, _)) = thumb(&paint) {
                        let b =
                            Bounds::new(b.origin + point(px(2.), px(top)), size(px(4.), px(len)));
                        window.paint_quad(fill(b, t.muted.opacity(0.43)).corner_radii(px(2.)));
                    }
                },
            )
            .absolute()
            .size_full(),
        )
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |app, e: &MouseDownEvent, _, cx| {
                let Some((top, len, factor)) = thumb(&drag) else {
                    return;
                };
                let y = f32::from(e.position.y - drag.bounds().top());
                let offset = if y >= top && y <= top + len {
                    -f32::from(drag.offset().y)
                } else {
                    (y - 3. - len / 2.) * factor
                };
                let grip = ThumbDrag {
                    scroll: drag.clone(),
                    start: f32::from(e.position.y),
                    factor,
                    offset,
                };
                grip.move_to(e.position.y);
                app.thumb = Some(grip);
                cx.stop_propagation();
                cx.notify();
            }),
        );
    div()
        .relative()
        .flex_1()
        .min_h_0()
        .min_w_0()
        .child(
            div()
                .absolute()
                .size_full()
                .id(key)
                .track_scroll(handle)
                .overflow_y_scroll()
                .child(body),
        )
        .child(rail)
}
