//! GPU chart for live cards, charging and comparisons. Positions are logical
//! pixels. The hit test is built from the same bounds that GPUI actually paints.
use crate::{Overlay, XPin, data::*, model::*, theme::Theme};
use gpui::{prelude::*, *};
use std::{cell::Cell, rc::Rc};

#[derive(Clone, Copy)]
struct Dot {
    t: f64,
    v: f64,
    start: bool,
}
struct Series {
    color: Hsla,
    points: Vec<Dot>,
    hint: String,
    at: Option<f64>,
}
struct Plot {
    theme: Theme,
    metric: Metric,
    span: Span,
    end: f64,
    ticks: Vec<f64>,
    series: Vec<Series>,
    selection: Option<Span>,
    hover: Option<f64>,
    compare: bool,
}

fn y_axis(metric: Metric, peak: f64) -> Vec<f64> {
    let (ceiling, n) = if metric.is_frame_rate() {
        let cap = [30., 45., 60., 90., 120., 144., 165., 185., 240.]
            .into_iter()
            .find(|&v| peak <= v + (v * 0.02_f64).max(1.))
            .unwrap_or((peak / 30.).ceil() * 30.);
        (
            if peak == 0. { 120. } else { cap },
            if cap == 90. || cap == 45. || cap == 30. {
                3
            } else {
                4
            },
        )
    } else if matches!(metric, Metric::Cpu | Metric::Level) {
        (100., 4)
    } else {
        let target = peak.max(0.1) / 4.;
        let magnitude = 10_f64.powf(target.log10().floor());
        let step = [1., 1.5, 2., 2.5, 3., 4., 5., 8., 10.]
            .into_iter()
            .map(|v| v * magnitude)
            .find(|v| *v >= target)
            .unwrap_or(10. * magnitude);
        (4. * step, 4)
    };
    (0..=n).map(|v| ceiling * v as f64 / n as f64).collect()
}

fn x_ticks(span: Span, width: f32) -> Vec<f64> {
    let min = (span.1 - span.0) / f64::from((width / 76.).max(2.).floor());
    let step = [
        1., 2., 3., 5., 10., 15., 20., 30., 45., 60., 90., 120., 180., 300., 600., 900., 1200.,
        1800., 3600.,
    ]
    .into_iter()
    .find(|&v| v >= min)
    .unwrap_or((min / 3600.).ceil() * 3600.);
    let mut tick = (span.0 / step).ceil() * step;
    let mut ticks = Vec::new();
    while tick < span.1 {
        ticks.push(tick);
        tick += step;
    }
    ticks.push(span.1);
    ticks
}

/// Keep min/max and endpoints per pixel bucket, never dropping a discontinuity.
fn reduced(points: &[Dot], span: Span, width: f32) -> Vec<Dot> {
    if points.len() <= width as usize * 2 {
        return points.to_vec();
    }
    let mut result = Vec::new();
    let bucket = |q: Dot| ((q.t - span.0) * f64::from(width) / (span.1 - span.0)).floor() as i64;
    let mut i = 0;
    while i < points.len() {
        let mut min = i;
        let mut max = i;
        let mut j = i + 1;
        while j < points.len() && !points[j].start && bucket(points[j]) == bucket(points[i]) {
            if points[j].v < points[min].v {
                min = j;
            }
            if points[j].v > points[max].v {
                max = j;
            }
            j += 1;
        }
        let mut last = None;
        for k in [i, min.min(max), max.max(min), j - 1] {
            if last != Some(k) {
                result.push(points[k]);
            }
            last = Some(k);
        }
        i = j;
    }
    result
}

impl Plot {
    fn new(d: &Desk, src: Source, metric: Metric, theme: Theme) -> Self {
        let span = d.viewport(src);
        let compare = src == Source::Comparison;
        let (selection, hover) = if compare {
            (d.compare.selection, d.compare.hover)
        } else {
            let line = &d.get(src).line;
            (line.selection, line.hover)
        };
        let hover = hover.filter(|&time| time >= span.0 && time <= span.1 && selection.is_none());
        let mut series = Vec::new();
        let mut peak: f64 = 0.;
        let mut push = |run: &Session, color| {
            let line = &run.line;
            let mut points = Vec::new();
            let mut previous = None;
            for p in &line.rows[line.range(span)] {
                if metric.is_frame_rate() {
                    peak = peak.max(p.fps.unwrap_or(0.));
                }
                if let Some(v) = p.value(metric, line.dual) {
                    peak = peak.max(v);
                    points.push(Dot {
                        t: p.time,
                        v,
                        start: previous.is_none_or(|last| !p.follows(last)),
                    });
                    previous = Some(p);
                } else {
                    previous = None;
                }
            }
            let hovered = hover.and_then(|time| {
                let s = if metric == Metric::Low && compare {
                    line.rows
                        .partition_point(|s| s.time <= time)
                        .checked_sub(1)
                        .map(|i| &line.rows[i])
                } else {
                    line.nearest(time)
                };
                s.filter(|s| (s.time - time).abs() <= 0.75 && s.time >= span.0 && s.time <= span.1)
            });
            let at = hovered.and_then(|p| p.value(metric, line.dual));
            let hint = match (hovered, at) {
                (_, Some(n)) => format!("{} {}", metric.format(Some(n)), metric.unit()),
                (Some(p), None) if p.gap => "断开".to_owned(),
                (Some(p), None)
                    if metric == Metric::Low && p.frame_count < LOW_N && line.totals.frames > 0 =>
                {
                    format!("{}/100 个间隔", p.frame_count)
                }
                (Some(_), None) if metric == Metric::Low && line.totals.frames == 0 => {
                    "无逐帧数据".to_owned()
                }
                _ => "缺测".to_owned(),
            };
            let name = if compare {
                run.device.as_str()
            } else {
                metric.name(d.mode)
            };
            series.push(Series {
                color,
                points,
                at,
                hint: format!("{}    {hint}", name.chars().take(17).collect::<String>()),
            });
        };
        if compare {
            for (j, &i) in d.compare.items.iter().enumerate() {
                push(&d.records[i], theme.series(j));
            }
        } else {
            push(d.get(src), theme.metric(metric));
        }
        Self {
            theme,
            metric,
            span,
            end: d.end(src),
            ticks: y_axis(metric, peak),
            series,
            selection,
            hover,
            compare,
        }
    }
}

#[derive(Clone, Copy, Default)]
struct Frame {
    left: f32,
    right: f32,
    top: f32,
    floor: f32,
    bar: f32,
}
impl Frame {
    fn new(b: Bounds<Pixels>) -> Self {
        let x = f32::from(b.left());
        let y = f32::from(b.top());
        Self {
            left: x + 34.,
            right: f32::from(b.right()) - 5.,
            top: y + 7.,
            floor: f32::from(b.bottom()) - 43.,
            bar: f32::from(b.bottom()) - 10.,
        }
    }
    fn width(self) -> f32 {
        (self.right - self.left).max(1.)
    }
    fn time(self, x: f32, span: Span) -> f64 {
        span.0 + f64::from(((x - self.left) / self.width()).clamp(0., 1.)) * (span.1 - span.0)
    }
    fn x(self, time: f64, span: Span) -> f32 {
        self.left + self.width() * ((time - span.0) / (span.1 - span.0)) as f32
    }
}

fn pt(x: f32, y: f32) -> Point<Pixels> {
    point(px(x), px(y))
}
fn rect(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
    Bounds::new(pt(x, y), size(px(w.max(0.)), px(h.max(0.))))
}

/// Small canvas painter for grid labels and hover annotations.
struct Painter<'a> {
    w: &'a mut Window,
    cx: &'a mut App,
}
impl Painter<'_> {
    fn block(&mut self, b: Bounds<Pixels>, c: Hsla, r: f32) {
        self.w.paint_quad(fill(b, c).corner_radii(px(r)));
    }
    fn label(&mut self, s: &str, pos: (f32, f32), align: f32, font: f32, c: Hsla, bold: bool) {
        let mut run = self.w.text_style().to_run(s.len());
        run.color = c;
        run.font.weight = if bold {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::NORMAL
        };
        let line = self
            .w
            .text_system()
            .shape_line(s.to_string().into(), px(font), &[run], None);
        let top = pt(pos.0 - f32::from(line.width) * align, pos.1 - font * 0.7);
        let _ = line.paint(top, px(font * 1.4), TextAlign::Left, None, self.w, self.cx);
    }
}

impl Plot {
    fn draw(&self, b: Bounds<Pixels>, w: &mut Window, cx: &mut App) {
        let f = Frame::new(b);
        if f.width() < 20. || f.floor <= f.top + 8. {
            return;
        }
        let t = self.theme;
        let accent = if self.compare {
            t.accent
        } else {
            t.metric(self.metric)
        };
        let mut p = Painter { w, cx };
        let h = f.floor - f.top;
        let x = |v: f64| f.x(v, self.span);
        let limit = self.ticks.last().copied().unwrap_or(1.)
            * if matches!(self.metric, Metric::Cpu | Metric::Level) {
                1.
            } else {
                1.06
            };
        let y = |v: f64| f.floor - h * (v / limit).clamp(0., 1.) as f32;
        for (i, &tick) in self.ticks.iter().enumerate() {
            if h < 80. && i % 2 != 0 && i + 1 != self.ticks.len() {
                continue;
            }
            let yy = y(tick);
            p.block(rect(f.left, yy, f.width(), 0.8), t.text.opacity(0.115), 0.);
            p.label(&precise(tick), (f.left - 6., yy), 1., 11., t.muted, false);
        }
        let ticks = x_ticks(self.span, f.width());
        let mut grid = PathBuilder::stroke(px(0.85)).dash_array(&[px(3.), px(4.)]);
        let top_text_y = f.floor + 15.;
        let end_pos = f.right - 16.;
        let end_width = if self.span.1 >= 3600. { 56. } else { 38. };
        let mut last = f.left - 90.;
        for &tick in &ticks {
            let xx = x(tick);
            if tick < self.span.1 {
                grid.move_to(pt(xx, f.top));
                grid.line_to(pt(xx, f.floor));
                let covered = self
                    .selection
                    .is_some_and(|(a, b)| (x(a) - xx).abs() < 46. || (x(b) - xx).abs() < 46.);
                if !covered && xx - last > end_width + 6. && xx < end_pos - end_width - 5. {
                    p.label(&clock(tick), (xx, top_text_y), 0.5, 11., t.muted, false);
                    last = xx;
                }
            }
        }
        if let Ok(path) = grid.build() {
            p.w.paint_path(path, t.text.opacity(0.085));
        }
        if !self
            .selection
            .is_some_and(|(a, b)| (x(a) - end_pos).abs() < 44. || (x(b) - end_pos).abs() < 44.)
        {
            p.label(
                &clock(self.span.1),
                (f.right + 3., top_text_y),
                1.,
                11.,
                accent,
                true,
            );
        }
        if self.series.iter().all(|s| s.points.is_empty()) {
            let message = if self.metric == Metric::Low {
                "等待累计 100 个有效帧间隔"
            } else if self.metric == Metric::Tail {
                "等待累计 1,000 个有效帧间隔"
            } else {
                "暂无有效采样"
            };
            p.label(
                message,
                ((f.left + f.right) / 2., (f.top + f.floor) / 2.),
                0.5,
                12.,
                t.muted,
                false,
            );
        }
        for s in &self.series {
            let points = reduced(&s.points, self.span, f.width());
            let mut line = PathBuilder::stroke(px(1.85));
            let mut area = PathBuilder::fill();
            let mut prev = None;
            for q in &points {
                let here = pt(x(q.t), y(q.v));
                if q.start || prev.is_none() {
                    if let Some(end) = prev {
                        area.line_to(pt(end, f.floor));
                        area.close();
                    }
                    line.move_to(here);
                    area.move_to(pt(x(q.t), f.floor));
                } else {
                    line.line_to(here);
                }
                area.line_to(here);
                prev = Some(x(q.t));
            }
            if let Some(end) = prev {
                area.line_to(pt(end, f.floor));
                area.close();
                if !self.compare
                    && let Ok(path) = area.build()
                {
                    p.w.paint_path(
                        path,
                        linear_gradient(
                            180.,
                            linear_color_stop(
                                s.color.opacity(if t.dark { 0.24 } else { 0.18 }),
                                0.,
                            ),
                            linear_color_stop(s.color.opacity(0.012), 1.),
                        ),
                    );
                }
                if let Ok(path) = line.build() {
                    p.w.paint_path(path, s.color);
                }
                for (i, q) in points.iter().enumerate() {
                    if q.start || points.len() < 42 || i + 1 == points.len() {
                        let r = if i + 1 == points.len() { 2.7 } else { 1.6 };
                        p.block(rect(x(q.t) - r, y(q.v) - r, r * 2., r * 2.), s.color, r);
                    }
                }
            }
        }
        if let Some((a, b)) = self.selection
            && a <= self.span.1
            && b >= self.span.0
        {
            let xx = x(a).max(f.left);
            p.block(
                rect(xx, f.top, (x(b).min(f.right) - xx).max(1.), h),
                accent.opacity(0.13),
                0.,
            );
            let mut last_x = f.left - 110.;
            for at in [a, b] {
                if at < self.span.0 || at > self.span.1 {
                    continue;
                }
                let xx = x(at);
                p.block(rect(xx - 0.65, f.top, 1.3, h + 4.), accent, 0.);
                let bw = if at >= 3600. { 62. } else { 44. };
                let anchor = xx.min(f.right - bw / 2. + 3.).max(f.left - 6.);
                if anchor - last_x >= bw + 3. {
                    p.block(rect(anchor - bw / 2., top_text_y - 9., bw, 18.), accent, 5.);
                    p.label(&clock(at), (anchor, top_text_y), 0.5, 11., t.bg, true);
                    last_x = anchor;
                }
            }
        }
        if let Some(at) = self.hover {
            let xx = x(at);
            p.block(rect(xx, f.top, 1.1, h), accent.opacity(0.5), 0.);
            for s in &self.series {
                if let Some(v) = s.at {
                    p.block(rect(xx - 4., y(v) - 4., 8., 8.), s.color, 4.);
                    p.block(rect(xx - 2., y(v) - 2., 4., 4.), t.panel, 2.);
                }
            }
            let tw = (if self.compare { 230_f32 } else { 180. }).min(f.width());
            let th = 29. + self.series.len() as f32 * 18.;
            let left = if xx + tw + 12. < f.right {
                xx + 12.
            } else {
                (xx - tw - 12.).max(f.left - 12.)
            };
            let top = f.top + (h - th).max(0.) * 0.38;
            let box_bounds = rect(left, top, tw, th);
            p.w.paint_quad(
                fill(box_bounds, t.panel.opacity(0.98))
                    .corner_radii(px(8.))
                    .border_widths(px(1.))
                    .border_color(t.line),
            );
            let stamp = if self.metric == Metric::Low {
                format!("{} 秒", precise(at))
            } else {
                clock(at)
            };
            p.label(&stamp, (left + 10., top + 13.), 0., 11., t.muted, false);
            for (i, s) in self.series.iter().enumerate() {
                let v = top + 32. + 18. * i as f32;
                p.block(rect(left + 10., v - 3.5, 7., 7.), s.color, 3.5);
                p.label(&s.hint, (left + 23., v), 0., 12., t.text, true);
            }
        }
        // Zoom strip. The ends resize the time span; the middle pans it.
        let a = f.x(self.span.0, (0., self.end));
        let b = f.x(self.span.1, (0., self.end));
        p.block(
            rect(f.left, f.bar - 3., f.width(), 6.),
            t.text.opacity(0.075),
            3.,
        );
        p.block(rect(a, f.bar - 3., b - a, 6.), accent.opacity(0.25), 3.);
        for xx in [a, b] {
            p.block(rect(xx - 4., f.bar - 7., 8., 14.), accent, 3.);
            p.block(rect(xx - 0.6, f.bar - 3.5, 1.2, 7.), t.bg, 0.6);
        }
    }
}

#[derive(Clone, Copy)]
enum Gesture {
    Select,
    Pan,
    MoveBar,
    Left,
    Right,
}

#[derive(Clone, Copy)]
pub struct Drag {
    src: Source,
    frame: Frame,
    x: f32,
    view: Span,
    kind: Gesture,
}

impl XPin {
    pub fn plot(&self, src: Source, metric: Metric, cx: &mut Context<Self>) -> Stateful<Div> {
        let graph = Plot::new(self.desk(), src, metric, self.theme());
        let area = Rc::new(Cell::new(Frame::default()));
        let write = area.clone();
        let click = area.clone();
        let scroll = area.clone();
        let view = graph.span;
        div()
            .id(format!("plot-{src:?}-{metric:?}"))
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .cursor(CursorStyle::Crosshair)
            .child(
                canvas(
                    move |b, _, _| write.set(Frame::new(b)),
                    move |b, _, window, cx| graph.draw(b, window, cx),
                )
                .absolute()
                .size_full(),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |app, e: &MouseDownEvent, window, cx| {
                    if app.overlay.is_some() {
                        return;
                    }
                    app.focus.focus(window, cx);
                    let x = f32::from(e.position.x);
                    let y = f32::from(e.position.y);
                    let f = click.get();
                    if e.click_count == 2 {
                        app.desk_mut().set_zoom(src, None);
                        app.desk_mut().set_selection(src, None);
                        app.drag = None;
                        cx.notify();
                        return;
                    }
                    let full = (0., app.desk().end(src));
                    let kind = if y >= f.bar - 11. {
                        if (x - f.x(view.0, full)).abs() < 10. {
                            Gesture::Left
                        } else if (x - f.x(view.1, full)).abs() < 10. {
                            Gesture::Right
                        } else {
                            Gesture::MoveBar
                        }
                    } else if e.modifiers.shift {
                        Gesture::Pan
                    } else {
                        Gesture::Select
                    };
                    app.drag = Some(Drag {
                        src,
                        frame: f,
                        x,
                        view,
                        kind,
                    });
                    app.desk_mut().set_hover(src, None);
                    cx.notify();
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |app, e: &MouseDownEvent, _, cx| {
                    app.drag = None;
                    app.overlay = Some(Overlay::Chart(src, e.position));
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(move |app, e: &MouseMoveEvent, _, cx| {
                if app.drag.is_some() || app.overlay.is_some() {
                    return;
                }
                let f = area.get();
                let x = f32::from(e.position.x);
                let y = f32::from(e.position.y);
                let h = if x >= f.left - 3. && x <= f.right + 3. && y <= f.floor + 3. {
                    let time = f.time(x, view);
                    if src == Source::Comparison {
                        Some(time)
                    } else {
                        app.desk()
                            .get(src)
                            .line
                            .nearest(time)
                            .map(|p| p.time)
                            .filter(|&t| (t - time).abs() <= 0.75)
                    }
                } else {
                    None
                };
                app.desk_mut().set_hover(src, h);
                cx.notify();
            }))
            .on_hover(cx.listener(move |app, inside: &bool, _, cx| {
                if !*inside && (src == Source::Comparison || app.has_source(src)) {
                    app.desk_mut().set_hover(src, None);
                    cx.notify();
                }
            }))
            .on_scroll(cx.listener(move |app, e: &ScrollEvent, _, cx| {
                let f = scroll.get();
                if app.drag.is_some() || app.overlay.is_some() || f32::from(e.position.y) > f.floor
                {
                    return;
                }
                let delta = e.delta.pixel_delta(px(14.));
                let dy = f64::from(f32::from(delta.y));
                let dx = f64::from(f32::from(delta.x));
                if dx.abs() + dy.abs() < 0.1 {
                    return;
                }
                let end = app.desk().end(src);
                let range = if e.modifiers.shift || dx.abs() > dy.abs() {
                    let offset = if dx.abs() > dy.abs() { dx } else { dy };
                    pan_range(
                        view,
                        end,
                        -offset * (view.1 - view.0) / f64::from(f.width()),
                    )
                } else {
                    zoom_range(
                        view,
                        end,
                        f.time(f32::from(e.position.x), view),
                        (-dy / 165.).clamp(-0.7, 0.7).exp(),
                    )
                };
                if range.is_some() || view.0 > 0. || view.1 < end {
                    app.desk_mut().set_zoom(src, range);
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
    }
    pub fn drag_to(&mut self, position: Point<Pixels>, last: bool, cx: &mut Context<Self>) {
        let Some(d) = self.drag else { return };
        if last {
            self.drag = None
        }
        let x = f32::from(position.x);
        let dx = x - d.x;
        let view = d.view;
        let end = self.desk().end(d.src);
        let fraction = f64::from(dx / d.frame.width());
        let at = d.frame.time(x, (0., end));
        let next = match d.kind {
            Gesture::Select => {
                if dx.abs() >= 2. {
                    let a = d.frame.time(d.x, view);
                    let b = d.frame.time(x, view);
                    self.desk_mut()
                        .set_selection(d.src, Some((a.min(b), a.max(b))));
                } else if last {
                    self.desk_mut().set_selection(d.src, None);
                }
                cx.notify();
                return;
            }
            Gesture::Left => Some((at.min((view.1 - 3.).max(0.)), view.1)),
            Gesture::Right => Some((view.0, at.max((view.0 + 3.).min(end)))),
            Gesture::Pan => pan_range(view, end, -fraction * (view.1 - view.0)),
            Gesture::MoveBar => pan_range(
                view,
                end,
                if last && dx.abs() < 2. {
                    at - (view.0 + view.1) / 2.
                } else {
                    fraction * end
                },
            ),
        };
        self.desk_mut()
            .set_zoom(d.src, next.filter(|(a, b)| *a > 0. || *b < end));
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::{Dot, reduced};
    #[test]
    fn reduction_keeps_peaks_and_breaks() {
        let mut pts: Vec<_> = (0..10_000)
            .map(|i| Dot {
                t: i as f64,
                v: 100.,
                start: i == 0 || i == 2156,
            })
            .collect();
        pts[888].v = 5.;
        pts[989].v = 120.;
        let out = reduced(&pts, (0., 10_000.), 100.);
        assert!(out.len() < 410);
        assert!(out.iter().any(|q| q.v == 5.) && out.iter().any(|q| q.v == 120.));
        assert_eq!(out.iter().filter(|q| q.start).count(), 2);
    }
}
