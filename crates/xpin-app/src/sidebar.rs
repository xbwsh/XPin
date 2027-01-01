use crate::{Act, Overlay, XPin, controls::*, data::*, model::*, theme::*};
use gpui::{prelude::*, *};

fn heading(t: Theme, label: &str, count: usize) -> Div {
    row()
        .gap(px(7.))
        .px(px(7.))
        .mb(px(5.))
        .child(strong(label.to_string(), 13., t.muted))
        .child(
            row()
                .px(px(6.))
                .rounded_full()
                .bg(t.text.opacity(0.07))
                .child(strong(count.to_string(), 11., t.muted)),
        )
}

impl XPin {
    pub fn sidebar(&self, cx: &mut Context<Self>) -> Div {
        let t = self.theme();
        let d = self.desk();
        let title = hit(
            row()
                .w_full()
                .gap(px(6.))
                .px(px(2.))
                .py(px(3.))
                .rounded(px(10.))
                .child(logo(t.mode, 44.))
                .child(
                    strong(
                        t.mode.title(),
                        if t.mode == Mode::Perf { 22. } else { 18. },
                        t.text,
                    )
                    .font_weight(FontWeight::BOLD)
                    .truncate()
                    .flex_1(),
                )
                .child(icon("down", 14., t.muted)),
            Act::View(Overlay::Switch),
            cx,
        )
        .hover(move |s| s.bg(t.panel.opacity(0.6)));
        let mut tabs = segment(t).w_full();
        for (page, mark, name) in [
            (Page::Devices, "phone", "设备".to_string()),
            (
                Page::Records,
                "history",
                format!("记录 {}", d.records.len()),
            ),
            (Page::Analysis, "chart", "分析".to_string()),
        ] {
            let picked = d.page == page;
            let c = if picked { t.accent } else { t.muted };
            tabs = tabs.child(
                hit(
                    row()
                        .flex_1()
                        .h(px(28.))
                        .justify_center()
                        .gap(px(4.))
                        .rounded(px(7.))
                        .when(picked, |v| v.bg(t.panel).shadow_sm())
                        .child(icon(mark, 14., c))
                        .child(strong(name, 12.5, c)),
                    Act::Page(page),
                    cx,
                )
                .hover(move |v| {
                    if picked {
                        v
                    } else {
                        v.bg(t.panel.opacity(0.6))
                    }
                }),
            );
        }
        let mut rail = col()
            .w(px(256.))
            .flex_none()
            .h_full()
            .px(px(12.))
            .pt(px(22.))
            .pb(px(13.))
            .bg(t.rail)
            .border_r_1()
            .border_color(t.line)
            .child(title)
            .child(div().mt(px(16.)).mb(px(13.)).child(tabs));
        if d.page != Page::Devices && d.live() > 0 {
            rail = rail.child(hit(
                row()
                    .bg(t.accent.opacity(0.085))
                    .rounded(px(8.))
                    .mb(px(12.))
                    .h(px(35.))
                    .px(px(10.))
                    .gap(px(7.))
                    .child(icon("pulse", 15., t.accent))
                    .child(text(format!("{} 台设备正在采集", d.live()), 12., t.accent))
                    .child(space())
                    .child(icon("right", 12., t.accent)),
                Act::Page(Page::Devices),
                cx,
            ));
        }
        rail = rail.child(match d.page {
            Page::Devices => self.devices_list(cx),
            Page::Records => self.records_list(false, cx),
            Page::Analysis => self.records_list(true, cx),
        });
        let other = if d.mode == Mode::Perf {
            "切换到充电测试"
        } else {
            "切换到性能测试"
        };
        let background = &self.work[1 - self.index];
        let running = background.live();
        let paused = background
            .devices
            .iter()
            .filter(|s| s.state == State::Paused)
            .count();
        rail.child(
            hit(
                row()
                    .gap(px(8.))
                    .rounded(px(8.))
                    .px(px(7.))
                    .h(px(38.))
                    .mt(px(8.))
                    .child(logo(t.mode.other(), 24.))
                    .child(strong(other, 12.5, t.text))
                    .when(!self.demo && running > 0, |v| {
                        v.child(chip(format!("{running} 进行中"), t.green))
                    })
                    .when(!self.demo && running == 0 && paused > 0, |v| {
                        v.child(chip("已暂停", t.amber))
                    })
                    .child(space())
                    .child(icon("swap", 15., t.muted)),
                Act::ChangeMode(t.mode.other()),
                cx,
            )
            .hover(move |s| s.bg(t.panel)),
        )
        .child(div().my(px(9.)).child(rule(t.line)))
        .child(
            row()
                .justify_between()
                .child(
                    btn(
                        t,
                        Act::View(Overlay::Appearance),
                        "settings",
                        "设置",
                        Quiet,
                        cx,
                    )
                    .h(px(28.))
                    .px(px(5.)),
                )
                .child(
                    btn(
                        t,
                        Act::View(Overlay::Diagnostics),
                        "info",
                        "连接诊断",
                        Quiet,
                        cx,
                    )
                    .h(px(28.))
                    .px(px(5.)),
                )
                .child(
                    btn(
                        t,
                        Act::Dark(Some(!t.dark)),
                        if t.dark { "sun" } else { "moon" },
                        "",
                        Quiet,
                        cx,
                    )
                    .h(px(28.)),
                ),
        )
    }

    fn devices_list(&self, cx: &mut Context<Self>) -> Div {
        let t = self.theme();
        let d = self.desk();
        let mut list = col().gap(px(6.));
        if d.live() > 0 {
            list = list.child(heading(t, "监控中", d.live()));
            for (i, s) in d
                .devices
                .iter()
                .enumerate()
                .filter(|(_, s)| s.state == State::Running)
            {
                let value = if d.mode == Mode::Perf {
                    format!(
                        "{} fps",
                        Metric::Fps.format(s.line.rows.last().and_then(|p| p.fps))
                    )
                } else {
                    format!("{}%", Metric::Level.format(s.line.totals.last_level))
                };
                let selected = d.device == i;
                let c = if selected { t.accent } else { t.text };
                list = list.child(
                    hit(
                        col()
                            .px(px(11.))
                            .py(px(10.))
                            .gap(px(7.))
                            .rounded(px(11.))
                            .bg(if selected {
                                t.active
                            } else {
                                t.panel.opacity(0.65)
                            })
                            .border_1()
                            .border_color(t.accent.opacity(if selected { 0.21 } else { 0.05 }))
                            .child(
                                row()
                                    .gap(px(7.))
                                    .child(dot(t.green, 7.))
                                    .child(strong(s.device.clone(), 14., c).truncate())
                                    .child(space())
                                    .child(icon("pulse", 17., c)),
                            )
                            .child(
                                row()
                                    .pl(px(13.))
                                    .gap(px(6.))
                                    .child(text(value, 12., c))
                                    .child(text("·", 12., t.muted))
                                    .child(text(clock(s.line.end()), 12., t.muted)),
                            ),
                        Act::Select(Source::Device(i)),
                        cx,
                    )
                    .hover(move |s| s.border_color(t.accent.opacity(0.5))),
                );
            }
            list = list.child(div().my(px(9.)).child(rule(t.line)));
        }
        list = list.child(heading(t, "已连接", d.connected()));
        for (i, s) in d.devices.iter().enumerate().filter(|(_, s)| s.connected) {
            let selected = d.device == i;
            let c = if selected { t.accent } else { t.muted };
            let dev = row()
                .min_w_0()
                .flex_1()
                .gap(px(8.))
                .child(
                    row()
                        .w(px(28.))
                        .h(px(36.))
                        .rounded(px(7.))
                        .justify_center()
                        .bg(if selected {
                            t.accent.opacity(0.085)
                        } else {
                            t.text.opacity(0.04)
                        })
                        .child(icon("phone", 19., c)),
                )
                .child(
                    col()
                        .min_w_0()
                        .flex_1()
                        .gap(px(4.))
                        .child(
                            strong(s.device.clone(), 13., if selected { c } else { t.text })
                                .truncate(),
                        )
                        .child(
                            row()
                                .gap(px(5.))
                                .child(text(s.platform.clone(), 11.5, t.muted))
                                .child(icon(if s.wireless { "wifi" } else { "usb" }, 12., t.muted))
                                .child(text(s.link(), 11.5, t.muted)),
                        ),
                );
            let controls = if !s.wireless {
                btn(t, Act::View(Overlay::Wifi(i)), "", "转无线", Soft, cx)
                    .h(px(25.))
                    .px(px(6.))
            } else {
                btn(t, Act::View(Overlay::Wifi(i)), "more", "", Quiet, cx)
                    .h(px(26.))
                    .px(px(4.))
            };
            list = list.child(
                row()
                    .gap(px(2.))
                    .p(px(8.))
                    .rounded(px(10.))
                    .border_1()
                    .border_color(if selected {
                        t.accent.opacity(0.27)
                    } else {
                        t.line
                    })
                    .bg(if selected {
                        t.panel
                    } else {
                        t.panel.opacity(0.5)
                    })
                    .child(hit(dev, Act::Select(Source::Device(i)), cx).hover(|v| v.opacity(0.77)))
                    .child(controls),
            );
        }
        let offline = d.devices.len() - d.connected();
        if offline > 0 {
            list = list.child(div().my(px(9.)).child(rule(t.line))).child(hit(
                row()
                    .px(px(7.))
                    .h(px(26.))
                    .gap(px(5.))
                    .child(icon(if d.known { "down" } else { "right" }, 13., t.muted))
                    .child(strong("已知设备", 13., t.muted))
                    .child(text(offline.to_string(), 12., t.muted)),
                Act::Known,
                cx,
            ));
            if d.known {
                for (i, s) in d.devices.iter().enumerate().filter(|(_, s)| !s.connected) {
                    list = list.child(
                        row()
                            .gap(px(8.))
                            .px(px(9.))
                            .py(px(8.))
                            .rounded(px(9.))
                            .bg(t.panel.opacity(0.42))
                            .child(icon("phone", 17., t.muted))
                            .child(
                                col()
                                    .flex_1()
                                    .min_w_0()
                                    .gap(px(3.))
                                    .child(strong(s.device.clone(), 12.5, t.text).truncate())
                                    .child(text(format!("{}  ·  离线", s.platform), 11., t.muted)),
                            )
                            .child(
                                btn(
                                    t,
                                    if s.state.active() {
                                        Act::Select(Source::Device(i))
                                    } else {
                                        Act::Connect(i)
                                    },
                                    "",
                                    if s.state.active() {
                                        "查看"
                                    } else if self.demo {
                                        "连接"
                                    } else {
                                        "查找"
                                    },
                                    Plain,
                                    cx,
                                )
                                .h(px(24.))
                                .px(px(4.)),
                            ),
                    );
                }
            }
        }
        col()
            .min_h_0()
            .flex_1()
            .gap(px(17.))
            .child(
                row()
                    .gap(px(8.))
                    .child(
                        btn(
                            t,
                            Act::Scan,
                            "find",
                            if self.hardware.scanning != 0 {
                                "查找中…"
                            } else {
                                "查找设备"
                            },
                            Primary,
                            cx,
                        )
                        .flex_1(),
                    )
                    .when(!cfg!(target_os = "macos") || self.demo, |v| {
                        v.child(
                            btn(
                                t,
                                Act::View(Overlay::Manual),
                                "wifi",
                                "手动连接",
                                Neutral,
                                cx,
                            )
                            .flex_1(),
                        )
                    }),
            )
            .child(crate::scroll::scroll_view(
                "devices-list",
                &self.scrolls.devices,
                list,
                t,
                cx,
            ))
    }

    pub fn search_field(&self, hint: &'static str, cx: &mut Context<Self>) -> Div {
        let t = self.theme();
        let empty = self.search.read(cx).text.is_empty();
        row()
            .bg(t.panel)
            .border_1()
            .border_color(t.line)
            .rounded(px(8.))
            .h(px(34.))
            .px(px(8.))
            .gap(px(6.))
            .child(icon("find", 14., t.muted))
            .child(
                div()
                    .relative()
                    .h(px(25.))
                    .flex_1()
                    .min_w_0()
                    .when(empty, |v| {
                        v.child(
                            text(hint, 12., t.muted.opacity(0.76))
                                .absolute()
                                .top(px(4.))
                                .left(px(3.)),
                        )
                    })
                    .child(div().absolute().size_full().child(self.search.clone())),
            )
            .when(!empty, |v| {
                v.child(
                    btn(t, Act::ClearQuery, "x", "", Quiet, cx)
                        .px(px(1.))
                        .h(px(22.)),
                )
            })
    }
    fn records_list(&self, compare: bool, cx: &mut Context<Self>) -> Div {
        let t = self.theme();
        let d = self.desk();
        let query = self.search.read(cx).text.trim().to_lowercase();
        let mut rows = col().gap(px(7.));
        let mut last = String::new();
        let mut ids: Vec<_> = d
            .records
            .iter()
            .enumerate()
            .filter(|(_, r)| {
                compare
                    || match d.filter {
                        1 => !r.exported,
                        2 => r.exported,
                        3 => r.imported,
                        _ => true,
                    }
            })
            .filter(|(_, r)| {
                format!("{} {} {}", r.device, r.app, r.package)
                    .to_lowercase()
                    .contains(&query)
            })
            .collect();
        ids.sort_by_key(|(_, s)| std::cmp::Reverse(s.stamp));
        if ids.is_empty() {
            rows = rows.child(
                text("没有匹配的记录", 13., t.muted)
                    .mt(px(22.))
                    .text_center(),
            );
        }
        for (i, r) in ids {
            let day = r.stamp.format("%Y 年 %-m 月 %-d 日").to_string();
            if last != day {
                rows = rows.child(strong(day.clone(), 11.5, t.muted).my(px(4.)).pl(px(5.)));
                last = day;
            }
            let idx = d.compare.items.iter().position(|v| *v == i);
            let selected = if compare {
                idx.is_some()
            } else {
                d.record == i
            };
            let c = if compare {
                idx.map(|ix| t.series(ix)).unwrap_or(t.muted)
            } else if selected {
                t.accent
            } else {
                t.text
            };
            let body = col()
                .gap(px(5.))
                .px(px(10.))
                .py(px(10.))
                .border_1()
                .border_color(if selected { c.opacity(0.28) } else { t.line })
                .bg(if selected {
                    t.panel
                } else {
                    t.panel.opacity(0.55)
                })
                .rounded(px(10.))
                .child(
                    row()
                        .gap(px(6.))
                        .child(if compare {
                            dot(if selected { c } else { t.line }, 10.)
                        } else {
                            div().child(icon("file", 15., c))
                        })
                        .child(
                            strong(r.title().to_string(), 13., c)
                                .flex_1()
                                .min_w_0()
                                .truncate(),
                        )
                        .child(text(clock(r.line.end()), 11.5, t.muted)),
                )
                .child(
                    text(
                        if d.mode == Mode::Perf {
                            r.device.clone()
                        } else {
                            r.platform.clone()
                        },
                        12.,
                        t.muted,
                    )
                    .truncate(),
                )
                .child(
                    row()
                        .justify_between()
                        .child(text(r.stamp.format("%H:%M:%S").to_string(), 11.5, t.muted))
                        .child(text(
                            if r.imported {
                                "本地导入"
                            } else if r.exported {
                                "已导出"
                            } else {
                                "未导出"
                            },
                            11.5,
                            if r.exported { t.green } else { t.muted },
                        )),
                );
            rows = rows.child(
                hit(
                    body,
                    if compare {
                        Act::Compare(i)
                    } else {
                        Act::Select(Source::Record(i))
                    },
                    cx,
                )
                .hover(move |v| v.border_color(t.accent.opacity(0.5))),
            );
        }
        col()
            .min_h_0()
            .flex_1()
            .gap(px(10.))
            .child(btn(t, Act::Import, "folder", "导入本地记录", Neutral, cx).w_full())
            .child(
                row()
                    .gap(px(5.))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .child(self.search_field("搜索应用或设备", cx)),
                    )
                    .when(!compare, |v| {
                        v.child(btn(
                            t,
                            Act::View(Overlay::Filter),
                            "sliders",
                            "",
                            if d.filter == 0 { Neutral } else { Soft },
                            cx,
                        ))
                    }),
            )
            .when(compare, |v| {
                v.child(text(
                    format!("已选择 {} / 5 份记录", d.compare.items.len()),
                    12.,
                    t.muted,
                ))
            })
            .child(crate::scroll::scroll_view(
                "records-list",
                &self.scrolls.records,
                rows,
                t,
                cx,
            ))
    }
    pub fn empty_records(&self, cx: &mut Context<Self>) -> Div {
        let t = self.theme();
        col()
            .flex_1()
            .h_full()
            .items_center()
            .justify_center()
            .gap(px(16.))
            .child(icon("history", 40., t.accent))
            .child(strong("暂无记录", 20., t.text))
            .child(btn(t, Act::Import, "folder", "导入本地记录", Primary, cx))
    }
}
