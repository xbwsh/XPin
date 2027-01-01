use crate::{Act, Overlay, XPin, controls::*, data::*, model::*, theme::*};
use gpui::{prelude::*, *};

fn session_title(s: &Session, t: Theme, compact: bool) -> Div {
    let c = if s.state == State::Running {
        t.accent
    } else {
        t.muted
    };
    let os = if s.imported {
        format!("{}  ·  只读副本", s.platform)
    } else {
        s.os.clone()
    };
    col()
        .gap(px(if compact { 4. } else { 6. }))
        .min_w_0()
        .flex_1()
        .child(
            row()
                .gap(px(10.))
                .child(strong(s.device.clone(), if compact { 17. } else { 23. }, t.text).truncate())
                .child(chip(
                    if s.pending() {
                        "处理中"
                    } else if s.probe.is_some() && !s.connected {
                        "已断开"
                    } else {
                        s.state.label()
                    },
                    c,
                ))
                .when(!compact && s.is_demo(), |v| {
                    v.child(text("演示数据", 11.5, t.muted))
                }),
        )
        .child(
            row()
                .gap(px(7.))
                .when(!s.imported, |v| {
                    v.child(icon(if s.wireless { "wifi" } else { "usb" }, 14., t.muted))
                        .child(text(s.link(), 12., t.muted))
                        .child(text("·", 12., t.muted))
                })
                .child(text(os, 12., t.muted).truncate()),
        )
}

impl XPin {
    pub fn performance(&self, src: Source, cx: &mut Context<Self>) -> Div {
        let t = self.theme();
        let d = self.desk();
        let s = d.get(src);
        let archived = s.state == State::History;
        let narrow = self.width < 1140.;
        let inset = if narrow { 16. } else { 23. };
        let title = row()
            .gap(px(9.))
            .w_full()
            .child(session_title(s, t, false))
            .when(!archived && d.connected() > 1, |v| {
                v.child(btn(t, Act::Board(true), "multi", "多机并排", Neutral, cx))
            })
            .when(
                (!archived && !cfg!(target_os = "macos")) || s.is_demo(),
                |v| {
                    v.child(btn(
                        t,
                        Act::View(Overlay::Thermal(src)),
                        "camera",
                        if narrow { "" } else { "热像" },
                        Neutral,
                        cx,
                    ))
                },
            )
            .child(match src {
                Source::Record(i) => btn(
                    t,
                    Act::View(Overlay::Remove(i)),
                    "trash",
                    "移除记录",
                    Danger,
                    cx,
                ),
                _ => btn(
                    t,
                    Act::View(Overlay::Reset(src)),
                    "reset",
                    "重置",
                    Neutral,
                    cx,
                ),
            })
            .child(btn(
                t,
                Act::Export(src),
                "export",
                if s.line.selection.is_some() {
                    "导出选区"
                } else {
                    "导出 Excel"
                },
                Primary,
                cx,
            ));
        let mut toolbar = row()
            .gap(px(if narrow { 6. } else { 9. }))
            .h(px(34.))
            .flex_none()
            .child(strong(
                if s.state.active() || s.state == State::Ready {
                    "实时指标"
                } else {
                    "采集记录"
                },
                17.,
                t.text,
            ))
            .child(tool(
                t,
                Act::View(Overlay::Metrics(src)),
                "sliders",
                if archived {
                    "显示指标"
                } else {
                    "采集指标"
                },
                cx,
            ))
            .child(icon("timer", 15., t.muted))
            .when(!narrow && self.width > 1210., |v| {
                v.child(text("记录时长", 12., t.muted))
            })
            .child(strong(clock(s.line.end()), 17., t.accent));
        if s.line.zoom.is_some() {
            toolbar = toolbar.child(tool(t, Act::All(src), "range", "", cx));
        }
        toolbar = toolbar
            .child(space())
            .child(tool(
                t,
                Act::View(Overlay::Smooth(src)),
                "pulse",
                if narrow && s.line.can_undo() {
                    ""
                } else {
                    "流畅度"
                },
                cx,
            ))
            .when(s.line.can_undo(), |v| {
                v.child(tool(
                    t,
                    Act::Undo(src),
                    "undo",
                    if narrow { "" } else { "撤销删除" },
                    cx,
                ))
            })
            .child(hit(
                row()
                    .gap(px(6.))
                    .px(px(5.))
                    .h(px(28.))
                    .child(text(
                        if s.line.dual {
                            "双电芯 ×2"
                        } else {
                            "双电芯"
                        },
                        12.5,
                        t.text,
                    ))
                    .child(toggle(t, s.line.dual)),
                Act::Dual(src),
                cx,
            ))
            .child(
                segment(t)
                    .child(option(t, Act::Columns(1), "一行一列", d.columns == 1, cx))
                    .child(option(t, Act::Columns(2), "一行两列", d.columns == 2, cx)),
            );
        let controls_h = if archived {
            82.
        } else if s.platform == "Android" || (s.platform == "iOS" && !s.is_demo()) {
            130.
        } else {
            90.
        };
        let summary_h = if self.width < 1110. && s.line.selection.is_some() {
            119.
        } else {
            106.
        };
        let head_h = if self.height < 766. { 12. } else { 22. };
        let area =
            self.height - head_h - 56. - 14. - controls_h - 10. - summary_h - 15. - 34. - 10. - 16.;
        col()
            .flex_1()
            .h_full()
            .min_w_0()
            .pt(px(head_h))
            .pb(px(14.))
            .px(px(inset))
            .child(title.h(px(56.)).flex_none())
            .child(self.app_panel(src, false, controls_h, cx).mt(px(14.)))
            .child(self.statistics(src, false, cx).mt(px(10.)).h(px(summary_h)))
            .child(toolbar.mt(px(15.)).mb(px(10.)))
            .child(self.chart_grid(src, false, area, cx))
    }

    fn app_panel(&self, src: Source, compact: bool, height: f32, cx: &mut Context<Self>) -> Div {
        let t = self.theme();
        let s = self.desk().get(src);
        let app = APPS.iter().position(|a| a.1 == s.package).unwrap_or(0);
        let archived = s.state == State::History;
        let active = s.state.active();
        let single = !compact;
        let mut main = row()
            .w_full()
            .gap(px(if compact { 7. } else { 11. }))
            .child(if s.is_demo() {
                app_icon(app, if compact { 34. } else { 42. })
            } else {
                row()
                    .justify_center()
                    .size(px(if compact { 34. } else { 42. }))
                    .rounded(px(10.))
                    .bg(t.accent.opacity(0.09))
                    .child(icon(
                        if s.package.is_empty() {
                            "phone"
                        } else {
                            "apps"
                        },
                        21.,
                        t.accent,
                    ))
            })
            .child(
                col()
                    .flex_1()
                    .min_w_0()
                    .gap(px(2.))
                    .child(
                        strong(
                            if s.app.is_empty() {
                                "选择测试应用".to_owned()
                            } else {
                                s.app.clone()
                            },
                            if compact { 14. } else { 16. },
                            t.text,
                        )
                        .truncate(),
                    )
                    .child(
                        text(
                            if s.imported {
                                format!("只读导入 · {}", s.platform)
                            } else if s.package.is_empty() {
                                if s.platform == "iOS" {
                                    "选择应用或输入 Bundle ID".into()
                                } else {
                                    "可直接开始，自动识别前台应用".into()
                                }
                            } else if s.platform != "Android"
                                && !s.status.is_empty()
                                && s.state.active()
                            {
                                s.status.clone()
                            } else {
                                s.package.clone()
                            },
                            11.5,
                            t.muted,
                        )
                        .truncate(),
                    ),
            );
        if let Source::Device(i) = src {
            if !active && !compact && !s.pending() {
                main = main
                    .child(btn(
                        t,
                        Act::View(Overlay::Apps(i)),
                        "list",
                        "选择应用",
                        Neutral,
                        cx,
                    ))
                    .when(s.platform != "iOS" || s.is_demo(), |v| {
                        v.child(btn(t, Act::App(i, 0), "phone", "前台应用", Neutral, cx))
                    });
            }
            let start = if s.state == State::Paused {
                "继续"
            } else {
                "开始采集"
            };
            if s.pending() {
                main = main.child(chip("处理中…", t.muted));
            } else if active {
                main = main
                    .child(btn(
                        t,
                        Act::Run(i),
                        if s.state == State::Running {
                            "pause"
                        } else {
                            "play"
                        },
                        if compact {
                            ""
                        } else if s.state == State::Running {
                            "暂停"
                        } else {
                            start
                        },
                        Neutral,
                        cx,
                    ))
                    .child(btn(
                        t,
                        Act::Stop(i),
                        "stop",
                        if compact { "停止" } else { "停止采集" },
                        Stop,
                        cx,
                    ));
            } else {
                main = main.child(btn(t, Act::Run(i), "play", start, Primary, cx));
            }
        } else {
            main = main.child(icon("history", 15., t.muted)).child(text(
                s.stamp.format("采集时间  %Y/%m/%d   %H:%M:%S").to_string(),
                12.,
                t.muted,
            ));
        }
        let mut body = t
            .panel()
            .justify_center()
            .gap(px(if compact { 9. } else { 10. }))
            .h(px(height))
            .flex_none()
            .px(px(if compact { 12. } else { 16. }))
            .child(main);
        if !archived && let Source::Device(i) = src {
            if compact {
                let mut line = row().gap(px(7.));
                if active {
                    line = line
                        .child(text(format!("{} 条采样", s.line.rows.len()), 12., t.muted))
                        .child(space())
                        .child(text(
                            s.stamp.format("%H:%M:%S 开始").to_string(),
                            12.,
                            t.muted,
                        ));
                } else {
                    line = line
                        .child(tool(t, Act::View(Overlay::Apps(i)), "list", "选择应用", cx))
                        .when(s.platform != "iOS" || s.is_demo(), |v| {
                            v.child(tool(t, Act::App(i, 0), "phone", "前台应用", cx))
                        });
                }
                body = body.child(line);
            }
            if s.platform == "Android" {
                let mut layer = row()
                    .gap(px(8.))
                    .h(px(28.))
                    .child(icon("layers", 14., t.muted))
                    .child(text("FPS 图层", 12.5, t.muted))
                    .child(
                        hit(
                            row()
                                .gap(px(10.))
                                .bg(t.chip)
                                .px(px(9.))
                                .h(px(25.))
                                .rounded(px(6.))
                                .child(text(
                                    if s.is_demo() {
                                        ["自动", "SurfaceView", "BLAST"][s.layer]
                                    } else if s.probe.as_ref().is_some_and(|p| !p.layer.is_empty())
                                    {
                                        "指定"
                                    } else {
                                        "自动"
                                    },
                                    12.,
                                    t.text,
                                ))
                                .child(icon("down", 12., t.muted)),
                            Act::View(Overlay::Layer(i)),
                            cx,
                        )
                        .hover(move |v| v.bg(t.active)),
                    );
                if single && !s.is_demo() {
                    let detail = if !s.status.is_empty() {
                        s.status.as_str()
                    } else if let Some(p) = &s.probe
                        && !p.layer.is_empty()
                    {
                        &p.layer
                    } else if let Some(row) = s.line.rows.last()
                        && !row.layer.is_empty()
                    {
                        &row.layer
                    } else {
                        "自动匹配目标应用的活跃图层"
                    };
                    layer = layer.child(
                        text(detail.to_owned(), 12., t.muted)
                            .flex_1()
                            .min_w_0()
                            .truncate(),
                    );
                } else if single {
                    layer = layer
                        .child(
                            text(
                                format!(
                                    "{} · {}",
                                    if s.layer == 2 { "BLAST" } else { "SurfaceView" },
                                    s.package
                                ),
                                12.,
                                t.muted,
                            )
                            .truncate(),
                        )
                        .child(space())
                        .child(icon("star", 14., t.muted))
                        .child(text("超分  未开启", 12., t.muted))
                        .child(vline(12., t.line))
                        .child(text("插帧  未开启", 12., t.muted));
                }
                body = body.child(rule(t.line)).child(
                    layer.child(
                        btn(
                            t,
                            Act::View(Overlay::Graphics(src)),
                            "info",
                            if compact { "增强" } else { "图形增强" },
                            Plain,
                            cx,
                        )
                        .px(px(4.))
                        .h(px(26.)),
                    ),
                );
            } else if s.platform == "iOS" && !s.is_demo() {
                let mut line = row()
                    .h(px(28.))
                    .gap(px(6.))
                    .child(icon("phone", 14., t.muted))
                    .child(text("CoreProfile · 应用呈现帧", 12., t.muted))
                    .child(space());
                if !active && !s.pending() {
                    line = line.child(
                        btn(
                            t,
                            Act::View(Overlay::AppleImage(i)),
                            "info",
                            if compact { "映像" } else { "开发者映像" },
                            Plain,
                            cx,
                        )
                        .px(px(4.))
                        .h(px(26.)),
                    );
                }
                body = body.child(rule(t.line)).child(line);
            } else if compact {
                body = body.child(rule(t.line)).child(
                    row()
                        .h(px(28.))
                        .gap(px(6.))
                        .child(icon("phone", 14., t.muted))
                        .child(text(
                            if s.platform == "iOS" {
                                "CoreProfile · 应用帧率"
                            } else {
                                "HDC · 自动匹配图层"
                            },
                            12.,
                            t.muted,
                        )),
                );
            }
        }
        body
    }

    pub fn statistics(&self, src: Source, compact: bool, cx: &mut Context<Self>) -> Div {
        let t = self.theme();
        let s = self.desk().get(src);
        let line = &s.line;
        let stats = line.stats();
        let selected = line.selection.is_some();
        let (low, unit) = stats.low_label();
        let fps = Metric::Fps;
        let power = Metric::Power;
        let mut fields = vec![
            ("平均帧率", fps.format(stats.fps.average()), "fps", t.blue),
            ("最低帧率", fps.format(stats.fps.minimum()), "fps", t.blue),
            ("最高帧率", fps.format(stats.fps.maximum()), "fps", t.blue),
            (
                if selected { "区间 1% Low" } else { "1% Low" },
                low,
                unit,
                t.purple,
            ),
            (
                "平均功耗",
                power.format(stats.power.average()),
                "W",
                t.amber,
            ),
        ];
        if s.extra.contains(&Metric::Cpu) {
            fields.push((
                "平均 CPU",
                Metric::Cpu.format(stats.cpu.average()),
                "%",
                t.teal,
            ));
        }
        if compact {
            let mut head = row().justify_between().child(strong(
                if selected {
                    "选区统计"
                } else {
                    "全程统计"
                },
                13.,
                t.text,
            ));
            if selected {
                head = head
                    .child(
                        btn(t, Act::Cut(src), "trash", "删除选区", Danger, cx)
                            .h(px(23.))
                            .px(px(4.)),
                    )
                    .child(
                        btn(t, Act::Clear(src), "x", "清除", Quiet, cx)
                            .h(px(23.))
                            .px(px(3.)),
                    );
            } else {
                head = head.child(text(
                    format!(
                        "帧率 {} – {}",
                        fps.format(stats.fps.minimum()),
                        fps.format(stats.fps.maximum())
                    ),
                    12.,
                    t.muted,
                ));
            }
            let mut stats_row = row();
            for (n, i) in [0, 3, 4].into_iter().enumerate() {
                let (name, value, u, c) = &fields[i];
                if n > 0 {
                    stats_row = stats_row.child(vline(30., t.line));
                }
                stats_row = stats_row.child(stat(t, name, value.clone(), u, *c).items_center());
            }
            return t
                .panel()
                .flex_none()
                .gap(px(7.))
                .px(px(11.))
                .h(px(100.))
                .justify_center()
                .child(head)
                .child(stats_row);
        }
        let mut info = col().w(px(185.)).flex_none().gap(px(4.)).child(
            row()
                .gap(px(6.))
                .child(icon("select", 14., t.muted))
                .child(strong("选区信息", 12., t.muted)),
        );
        if let Some((a, b)) = line.selection {
            let mut ends = row().gap(px(4.));
            for (right, sec) in [(false, a), (true, b)] {
                if right {
                    ends = ends.child(text("–", 13., t.muted));
                }
                ends = ends.child(strong(clock(sec), 15., t.text)).child(
                    col()
                        .child(
                            btn(t, Act::Nudge(src, right, 1), "plus", "", Quiet, cx)
                                .size(px(15.))
                                .px(px(0.)),
                        )
                        .child(
                            btn(t, Act::Nudge(src, right, -1), "minus", "", Quiet, cx)
                                .size(px(15.))
                                .px(px(0.)),
                        ),
                );
            }
            info = info.child(ends).child(text(
                format!("{} 条采样 · 删除后 {}", stats.n, clock(line.remaining())),
                11.5,
                t.muted,
            ));
        } else {
            info = info.child(strong("全程统计", 17., t.text)).child(text(
                format!("{} 条采样 · 拖动图表框选", stats.n),
                12.,
                t.muted,
            ));
        }
        let mut body = row()
            .gap(px(15.))
            .px(px(17.))
            .child(info)
            .child(vline(64., t.line));
        let n = if (self.width - 256. - 290. - if selected { 110. } else { 0. })
            < fields.len() as f32 * 85.
        {
            3
        } else {
            fields.len()
        };
        let mut grid = col().gap(px(4.)).flex_1().min_w_0();
        for group in fields.chunks(n) {
            let mut r = row().gap(px(5.));
            for (name, value, u, c) in group {
                r = r.child(stat(t, name, value.clone(), u, *c));
            }
            for _ in group.len()..n {
                r = r.child(space());
            }
            grid = grid.child(r);
        }
        body = body.child(grid);
        if selected {
            body = body.child(
                col()
                    .gap(px(7.))
                    .child(
                        btn(t, Act::Cut(src), "trash", "删除选区", Danger, cx)
                            .h(px(28.))
                            .px(px(7.)),
                    )
                    .child(
                        btn(t, Act::Clear(src), "x", "清除选区", Neutral, cx)
                            .h(px(28.))
                            .px(px(7.)),
                    ),
            );
        }
        t.panel().flex_none().justify_center().child(body)
    }

    fn chart_grid(&self, src: Source, compact: bool, height: f32, cx: &mut Context<Self>) -> Div {
        let d = self.desk();
        let s = d.get(src);
        let cards = s.metrics();
        let columns = if compact { 1 } else { d.columns };
        let n = cards.len().div_ceil(columns);
        let min = if compact {
            144.
        } else if columns == 1 {
            214.
        } else {
            180.
        };
        let card_h = ((height - 10. * (n - 1) as f32) / n as f32)
            .floor()
            .max(min);
        let mut rows = col().gap(px(10.)).w_full();
        for group in cards.chunks(columns) {
            let mut r = row().h(px(card_h)).gap(px(10.)).flex_none().w_full();
            for &m in group {
                r = r.child(self.metric_card(src, m, compact, cx));
            }
            rows = rows.child(r);
        }
        let handle = match src {
            Source::Device(i) if compact => &self.scrolls.columns[i],
            _ => &self.scrolls.metrics,
        };
        crate::scroll::scroll_view(
            format!("charts-{src:?}-{compact}-{columns}"),
            handle,
            rows,
            self.theme(),
            cx,
        )
    }

    pub fn metric_card(
        &self,
        src: Source,
        m: Metric,
        compact: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let t = self.theme();
        let s = self.desk().get(src);
        let line = &s.line;
        let stats = line.stats();
        let selected = line.selection.is_some();
        let c = t.metric(m);
        let current = line.rows.last().and_then(|row| row.value(m, line.dual));
        let val = if selected {
            match m {
                Metric::Fps => stats.fps.average(),
                Metric::Low => stats.low,
                Metric::Cpu => stats.cpu.average(),
                Metric::Power => stats.power.average(),
                Metric::Temp => stats.temp.average(),
                Metric::Tail => stats.tail,
                _ => {
                    let mut values = Distribution::default();
                    for p in line.selected_rows() {
                        values.add(p.value(m, line.dual));
                    }
                    values.average()
                }
            }
        } else {
            current
        };
        let (value, unit) = if m == Metric::Low && val.is_none() && stats.low.is_none() {
            stats.low_label()
        } else {
            (m.format(val), m.unit())
        };
        let detail = match m {
            Metric::Low if stats.frames == 0 => "暂无逐帧间隔".into(),
            Metric::Low if stats.frames < LOW_N => {
                format!("还需 {} 个有效帧间隔", LOW_N - stats.frames)
            }
            Metric::Low if selected => "区间最慢 1% · 曲线为全程累计".into(),
            Metric::Low => format!(
                "首批 {}/100 个间隔 · {} 秒起有效",
                line.rows.first().map_or(0, |p| p.frame_count.min(100)),
                precise(stats.first_low.unwrap_or(0.))
            ),
            _ if selected => "选区有效读数均值".into(),
            Metric::Fps => {
                if !s.is_demo() {
                    if s.platform == "iOS" {
                        "应用呈现帧率 · CoreProfile".into()
                    } else if s.platform == "Harmony" {
                        "应用呈现帧率 · RenderService".into()
                    } else {
                        "应用呈现帧率 · SurfaceFlinger".into()
                    }
                } else {
                    format!(
                        "应用呈现帧率 · {}",
                        if s.platform == "iOS" {
                            "CoreProfile"
                        } else if s.layer == 2 {
                            "BLAST"
                        } else {
                            "SurfaceView"
                        }
                    )
                }
            }
            Metric::Power if !s.is_demo() && !s.status.is_empty() && val.is_none() => {
                s.status.clone()
            }
            Metric::Power => if line.dual {
                "电池放电功率 · 已启用双电芯校正"
            } else {
                "电池放电功率 · 整机"
            }
            .into(),
            Metric::Cpu => "系统总占用率".into(),
            Metric::Temp => "设备上报电池温度".into(),
            Metric::Tail => "全程累计 · 最慢 0.1% 帧间隔".into(),
            Metric::Peak => "各采样点最大帧间隔".into(),
            _ => "按采样周期计算".into(),
        };
        let title = row()
            .gap(px(7.))
            .child(icon(metric_icon(m), 17., c))
            .child(strong(m.name(s.mode), 14.5, t.text))
            .when(selected, |v| v.child(text("选区", 11., c)))
            .when(compact && m == Metric::Low && !selected, |v| {
                v.when_some(stats.first_low, |v, n| {
                    v.child(text(format!("{} 秒起有效", precise(n)), 11., t.muted))
                })
            });
        let header = row()
            .gap(px(8.))
            .child(
                col()
                    .gap(px(2.))
                    .flex_1()
                    .min_w_0()
                    .child(title)
                    .when(!compact, |v| {
                        v.child(text(detail, 11.5, t.muted).truncate())
                    }),
            )
            .child(
                row()
                    .gap(px(5.))
                    .items_baseline()
                    .child(strong(
                        value,
                        if compact || unit == "间隔" {
                            23.
                        } else {
                            28.
                        },
                        c,
                    ))
                    .child(text(unit, 12., t.muted)),
            );
        t.panel()
            .h_full()
            .min_w_0()
            .flex_1()
            .px(px(if compact { 11. } else { 15. }))
            .pt(px(10.))
            .pb(px(7.))
            .gap(px(5.))
            .child(header)
            .child(self.plot(src, m, cx))
    }

    pub fn board_width(&self, visible: usize) -> f32 {
        let available = (self.width - 256.).max(348.);
        let slots = ((available / 348.).floor() as usize).clamp(1, visible.max(1));
        (available / slots as f32).floor()
    }
    pub fn board(&self, cx: &mut Context<Self>) -> Div {
        let d = self.desk();
        let t = self.theme();
        let phones: Vec<_> = d
            .devices
            .iter()
            .enumerate()
            .filter(|(_, s)| s.connected && s.visible)
            .collect();
        let visible = phones.len();
        let width = self.board_width(visible);
        let toolbar = row()
            .h(px(55.))
            .gap(px(12.))
            .px(px(18.))
            .flex_none()
            .border_b_1()
            .border_color(t.line)
            .child(strong("多机监控", 19., t.text))
            .child(text(
                format!(
                    "{} 台设备 · {} 台采集中{}",
                    visible,
                    phones
                        .iter()
                        .filter(|(_, s)| s.state == State::Running)
                        .count(),
                    if self.demo { " · 演示数据" } else { "" }
                ),
                12.,
                t.muted,
            ))
            .child(space())
            .when(d.connected() > 2, |v| {
                v.child(btn(
                    t,
                    Act::View(Overlay::Board),
                    "multi",
                    "显示设备",
                    Neutral,
                    cx,
                ))
            })
            .child(btn(t, Act::Board(false), "single", "单机查看", Neutral, cx));
        let mut strip = row().h_full().items_start().w(px(width * visible as f32));
        for (i, s) in phones {
            let src = Source::Device(i);
            let header = row()
                .gap(px(4.))
                .child(session_title(s, t, true))
                .child(btn(t, Act::Board(false), "expand", "", Quiet, cx).px(px(5.)))
                .child(
                    btn(
                        t,
                        Act::View(Overlay::Chart(src, point(px(0.), px(0.)))),
                        "more",
                        "",
                        Quiet,
                        cx,
                    )
                    .px(px(5.)),
                );
            let tools = row()
                .h(px(30.))
                .flex_none()
                .gap(px(6.))
                .child(tool(
                    t,
                    Act::View(Overlay::Metrics(src)),
                    "sliders",
                    "采集指标",
                    cx,
                ))
                .child(tool(
                    t,
                    Act::View(Overlay::Smooth(src)),
                    "pulse",
                    "流畅度",
                    cx,
                ))
                .child(space())
                .when(s.line.can_undo(), |v| {
                    v.child(tool(t, Act::Undo(src), "undo", "", cx))
                })
                .child(strong(clock(s.line.end()), 14., t.accent));
            let column = col()
                .id(("board-device", i))
                .w(px(width))
                .h_full()
                .flex_none()
                .border_r_1()
                .border_color(t.line)
                .border_t_2()
                .border_color(if i == d.device { t.accent } else { t.line })
                .gap(px(10.))
                .px(px(12.))
                .pt(px(11.))
                .pb(px(9.))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |app, _, _, cx| {
                        app.desk_mut().device = i;
                        cx.notify();
                    }),
                )
                .child(header.h(px(45.)).flex_none())
                .child(self.app_panel(src, true, 146., cx))
                .child(self.statistics(src, true, cx))
                .child(tools)
                .child(self.chart_grid(src, true, self.height - 442., cx));
            strip = strip.child(column);
        }
        col().flex_1().min_w_0().h_full().child(toolbar).child(
            div()
                .id("board-scroll")
                .track_scroll(&self.board_scroll)
                .overflow_x_scroll()
                .flex_1()
                .min_h_0()
                .child(strip),
        )
    }
}
