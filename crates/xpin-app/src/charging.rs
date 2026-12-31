use crate::{Act, Overlay, XPin, controls::*, data::*, model::*, theme::*};
use gpui::{prelude::*, *};

impl XPin {
    pub fn charging(&self, src: Source, cx: &mut Context<Self>) -> Div {
        let d = self.desk();
        let s = d.get(src);
        let t = self.theme();
        let l = &s.line;
        let stats = l.stats();
        let archived = s.state == State::History;
        let narrow = self.width < 1150.;
        let mut title = row()
            .gap(px(8.))
            .h(px(55.))
            .flex_none()
            .child(
                col()
                    .gap(px(6.))
                    .child(
                        row()
                            .gap(px(10.))
                            .child(strong("充电测试", 23., t.text))
                            .child(chip(
                                if archived {
                                    "历史记录"
                                } else if d.live() > 0 {
                                    "测试中"
                                } else {
                                    s.state.label()
                                },
                                t.accent,
                            )),
                    )
                    .child(
                        row()
                            .gap(px(6.))
                            .child(icon(
                                if archived {
                                    "history"
                                } else if s.wireless {
                                    "wifi"
                                } else {
                                    "usb"
                                },
                                14.,
                                t.muted,
                            ))
                            .child(text(
                                if archived {
                                    format!(
                                        "{}  ·  {}",
                                        s.stamp.format("%Y/%m/%d  %H:%M"),
                                        if s.imported {
                                            "只读副本"
                                        } else {
                                            "演示数据"
                                        }
                                    )
                                } else {
                                    format!(
                                        "{}  ·  监控 {} 台设备  ·  演示数据",
                                        s.link(),
                                        d.connected()
                                    )
                                },
                                12.,
                                t.muted,
                            )),
                    ),
            )
            .child(space());
        if let Source::Record(i) = src {
            title = title
                .child(btn(
                    t,
                    Act::Page(Page::Devices),
                    "left",
                    "返回测试",
                    Neutral,
                    cx,
                ))
                .child(btn(
                    t,
                    Act::View(Overlay::Remove(i)),
                    "trash",
                    "移除记录",
                    Danger,
                    cx,
                ));
        } else {
            title = title.child(btn(
                t,
                Act::View(Overlay::Reset(src)),
                "reset",
                if narrow { "" } else { "重置" },
                Neutral,
                cx,
            ));
            if d.devices.iter().any(|s| s.state.active()) {
                title = title.child(btn(t, Act::FinishCharge, "stop", "结束测试", Stop, cx));
            }
            let running = d.live() > 0;
            title = title.child(btn(
                t,
                Act::ToggleCharge,
                if running { "pause" } else { "play" },
                if running {
                    "暂停"
                } else if d.devices.iter().any(|s| s.state == State::Paused) {
                    "继续"
                } else {
                    "开始测试"
                },
                Neutral,
                cx,
            ));
        }
        title = title
            .child(btn(t, Act::Export(src), "export", "导出 CSV", Primary, cx))
            .child(icon("timer", 17., t.accent))
            .child(strong(clock(l.end()), 17., t.accent));
        let mut body = col().gap(px(15.)).pb(px(18.));
        if !archived && d.connected() > 1 {
            let mut tabs = segment(t);
            for (n, phone) in d.devices.iter().enumerate().filter(|(_, s)| s.connected) {
                tabs = tabs.child(option(
                    t,
                    Act::Select(Source::Device(n)),
                    &phone.device,
                    n == d.device,
                    cx,
                ));
            }
            body = body.child(tabs);
        }
        let pct = Metric::Level.format(l.rows.last().and_then(|r| r.battery));
        let mut header = row()
            .gap(px(if narrow { 8. } else { 12. }))
            .child(
                row()
                    .size(px(44.))
                    .rounded(px(11.))
                    .justify_center()
                    .bg(t.accent.opacity(0.095))
                    .child(icon("phone", 24., t.accent)),
            )
            .child(
                col()
                    .min_w_0()
                    .gap(px(4.))
                    .child(strong(s.device.clone(), 18., t.text).truncate())
                    .child(text(
                        if s.imported {
                            s.platform.clone()
                        } else {
                            format!("{}  ·  {}", s.platform, s.link())
                        },
                        12.,
                        t.muted,
                    )),
            )
            .child(space());
        if let Source::Device(i) = src {
            header = header
                .child(tool(
                    t,
                    Act::View(Overlay::Meter(i)),
                    "bolt",
                    if s.meter {
                        "POWER-Z KM003C"
                    } else {
                        "绑定 POWER-Z"
                    },
                    cx,
                ))
                .child(tool(
                    t,
                    Act::View(Overlay::Thermal(src)),
                    "camera",
                    "热像",
                    cx,
                ))
                .child(vline(35., t.line));
        }
        header = header
            .child(
                col()
                    .items_end()
                    .gap(px(2.))
                    .child(strong(
                        if s.imported || s.state != State::Running {
                            "电量"
                        } else if pct == "100" {
                            "已充满"
                        } else {
                            "充电中"
                        },
                        13.,
                        t.green,
                    ))
                    .child(text(
                        (s.stamp + chrono::Duration::seconds(l.end() as i64))
                            .format("%H:%M:%S")
                            .to_string(),
                        12.,
                        t.muted,
                    )),
            )
            .child(strong(format!("{pct}%"), 31., t.accent));
        let mut card = t
            .panel()
            .gap(px(17.))
            .p(px(19.))
            .child(header)
            .child(rule(t.line));
        if s.meter || stats.power.n > 0 {
            let mut meters = row().gap(px(if narrow { 6. } else { 16. }));
            let current = |m: Metric| m.format(l.rows.last().and_then(|p| p.value(m, false)));
            for (i, (title, value, u, c)) in [
                ("输入功率", current(Metric::Power), "W", t.blue),
                ("电压", current(Metric::Volts), "V", t.text),
                ("电流", current(Metric::Amps), "A", t.text),
                (
                    "平均功率",
                    Metric::Power.format(stats.power.average()),
                    "W",
                    t.blue,
                ),
                (
                    "峰值功率",
                    Metric::Power.format(stats.power.maximum()),
                    "W",
                    t.amber,
                ),
                (
                    "输入电能",
                    stats
                        .energy
                        .map(|v| format!("{v:.3}"))
                        .unwrap_or_else(|| "—".into()),
                    "Wh",
                    t.accent,
                ),
            ]
            .into_iter()
            .enumerate()
            {
                if i > 0 {
                    meters = meters.child(vline(32., t.line));
                }
                meters = meters.child(stat(t, title, value, u, c));
            }
            card = card.child(meters).child(rule(t.line));
        }
        let chart_h = (self.height
            - 358.
            - if !archived && d.connected() > 1 {
                46.
            } else {
                0.
            })
        .clamp(224., 650.);
        let metric = if s.level_chart || l.totals.power.n == 0 {
            Metric::Level
        } else {
            Metric::Power
        };
        let mut bar = row()
            .gap(px(7.))
            .child(icon(metric_icon(metric), 17., t.metric(metric)))
            .child(strong(metric.name(d.mode), 15., t.text))
            .child(text(metric.unit(), 12., t.muted))
            .child(space());
        if l.totals.power.n > 0 {
            bar = bar.child(
                segment(t)
                    .child(option(
                        t,
                        Act::ChargeMetric(src, false),
                        "功率",
                        metric == Metric::Power,
                        cx,
                    ))
                    .child(option(
                        t,
                        Act::ChargeMetric(src, true),
                        "电量",
                        metric == Metric::Level,
                        cx,
                    )),
            );
        }
        let graph = col()
            .flex_1()
            .min_w_0()
            .h(px(chart_h))
            .gap(px(13.))
            .child(bar)
            .child(self.plot(src, metric, cx));
        let count = (((chart_h - 68.) / 33.) as usize).clamp(5, 14);
        let mut rows = col()
            .w(px(250.))
            .pl(px(20.))
            .gap(px(8.))
            .h(px(chart_h))
            .border_l_1()
            .border_color(t.line)
            .child(
                row()
                    .h(px(30.))
                    .child(strong("最近采样", 15., t.text))
                    .child(space())
                    .child(text(format!("{} 条", l.rows.len()), 12., t.muted)),
            )
            .child(
                row()
                    .justify_between()
                    .child(text("时间", 12., t.muted))
                    .child(text("电量", 12., t.muted))
                    .child(text("状态", 12., t.muted)),
            );
        for p in l.rows.iter().rev().take(count) {
            let dt = s.stamp + chrono::Duration::seconds(p.time as i64);
            rows = rows.child(
                row()
                    .h(px(25.))
                    .justify_between()
                    .child(text(dt.format("%H:%M:%S").to_string(), 12., t.text))
                    .child(strong(
                        format!("{}%", Metric::Level.format(p.battery)),
                        13.,
                        t.text,
                    ))
                    .child(text(
                        if p.battery.is_none() {
                            "缺测"
                        } else if p.battery == Some(100.) {
                            "已充满"
                        } else if s.imported {
                            "已记录"
                        } else {
                            "充电中"
                        },
                        12.,
                        t.green,
                    )),
            );
        }
        card = card
            .child(row().gap(px(18.)).child(graph).child(rows))
            .child(rule(t.line));
        let mut foot = row()
            .gap(px(8.))
            .child(icon("bolt", 14., t.accent))
            .child(text(
                if l.selection.is_some() {
                    format!("已选 {} 条采样", stats.n)
                } else {
                    format!("{} 条读数 · 拖动框选后可剪辑电量和功率曲线", stats.n)
                },
                12.,
                t.muted,
            ))
            .child(space());
        if l.selection.is_some() {
            foot = foot
                .child(tool(t, Act::Cut(src), "trash", "删除选区", cx))
                .child(tool(t, Act::Clear(src), "x", "清除", cx));
        }
        if l.can_undo() {
            foot = foot.child(tool(t, Act::Undo(src), "undo", "撤销", cx));
        }
        if l.zoom.is_some() {
            foot = foot.child(tool(t, Act::All(src), "range", "全程", cx));
        }
        body = body.child(card.child(foot));
        col()
            .flex_1()
            .min_w_0()
            .h_full()
            .px(px(21.))
            .pt(px(21.))
            .gap(px(16.))
            .child(title)
            .child(crate::scroll::scroll_view(
                "charge-scroll",
                &self.scrolls.charging,
                body,
                t,
                cx,
            ))
    }
}
