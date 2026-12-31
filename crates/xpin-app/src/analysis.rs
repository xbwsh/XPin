use crate::{Act, XPin, controls::*, data::*, model::*, theme::*};
use gpui::{prelude::*, *};

impl XPin {
    pub fn analysis(&self, cx: &mut Context<Self>) -> Div {
        let d = self.desk();
        let t = self.theme();
        let cmp = &d.compare;
        let src = Source::Comparison;
        let perf = d.mode == Mode::Perf;
        let mut body = col()
            .w_full()
            .gap(px(13.))
            .px(px(21.))
            .pt(px(21.))
            .pb(px(18.));
        let title = row()
            .gap(px(10.))
            .child(strong("本地分析", 23., t.text))
            .child(text(format!("{} 份记录", cmp.items.len()), 13., t.muted))
            .child(space())
            .child(btn(t, Act::Import, "folder", "导入文件", Primary, cx));
        body = body.child(title);
        if cmp.items.is_empty() {
            return body.flex_1().child(
                t.panel()
                    .p(px(40.))
                    .gap(px(9.))
                    .items_center()
                    .child(icon("chart", 34., t.accent))
                    .child(strong("选择要对比的记录", 18., t.text))
                    .child(text(
                        "从左侧点选记录，或打开本地 JSONL 文件。",
                        13.,
                        t.muted,
                    )),
            );
        }
        let selected = cmp
            .selection
            .or_else(|| cmp.common.then(|| (0., d.comparison_end())));
        let mut menu = segment(t);
        let metrics = if perf {
            vec![
                Metric::Fps,
                Metric::Low,
                Metric::Power,
                Metric::Cpu,
                Metric::Temp,
            ]
        } else {
            vec![
                Metric::Level,
                Metric::Power,
                Metric::Volts,
                Metric::Amps,
                Metric::Temp,
            ]
        };
        for m in metrics {
            menu = menu.child(option(
                t,
                Act::Metric(m),
                m.name(d.mode),
                m == cmp.metric,
                cx,
            ));
        }
        let mut panel = t
            .panel()
            .p(px(16.))
            .gap(px(12.))
            .child(
                row()
                    .gap(px(8.))
                    .child(icon("chart", 17., t.accent))
                    .child(strong("曲线对比", 16., t.text))
                    .child(text(cmp.metric.unit(), 12., t.muted))
                    .child(space())
                    .child(menu),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .w_full()
                    .h(px((self.height * 0.29).clamp(210., 325.)))
                    .child(self.plot(src, cmp.metric, cx)),
            )
            .child(
                row()
                    .gap(px(9.))
                    .child(text(
                        if let Some((a, b)) = cmp.selection {
                            format!("选区  {} – {}", clock(a), clock(b))
                        } else {
                            "拖动框选时段，滚轮缩放，双击恢复全程".into()
                        },
                        12.,
                        t.muted,
                    ))
                    .child(space())
                    .when(cmp.selection.is_some(), |v| {
                        v.child(tool(t, Act::Zoom(src), "expand", "放大选区", cx))
                            .child(tool(t, Act::Clear(src), "x", "清除", cx))
                    })
                    .when(cmp.zoom.is_some(), |v| {
                        v.child(tool(t, Act::All(src), "range", "全程", cx))
                    })
                    .child(hit(
                        row()
                            .gap(px(7.))
                            .child(text("共同用时", 12.5, t.text))
                            .child(toggle(t, cmp.common)),
                        Act::Common,
                        cx,
                    )),
            );
        for (n, &i) in cmp.items.iter().enumerate() {
            let s = &d.records[i];
            let c = t.series(n);
            panel = panel.child(
                row()
                    .gap(px(8.))
                    .child(dot(c, 9.))
                    .child(strong(s.device.clone(), 13., t.text).truncate())
                    .child(
                        text(
                            if perf {
                                s.app.clone()
                            } else {
                                s.platform.clone()
                            },
                            12.,
                            t.muted,
                        )
                        .truncate(),
                    )
                    .child(space())
                    .child(text(
                        if s.imported {
                            "本地导入"
                        } else {
                            "演示数据"
                        },
                        11.,
                        t.muted,
                    ))
                    .child(text(clock(s.line.end()), 12.5, c)),
            );
        }
        body = body.child(panel);
        let span = selected.unwrap_or((0., d.comparison_end()));
        let mut matrix = t.panel().px(px(17.)).py(px(15.)).gap(px(10.)).child(
            row()
                .gap(px(8.))
                .child(icon("list", 17., t.accent))
                .child(strong(
                    if selected.is_some() {
                        "区间统计"
                    } else {
                        "全程统计"
                    },
                    16.,
                    t.text,
                ))
                .child(space())
                .child(text(
                    format!("{} – {}", clock(span.0), clock(span.1)),
                    13.,
                    t.muted,
                )),
        );
        let columns = cmp
            .items
            .iter()
            .map(|&i| d.records[i].line.stats_in(selected))
            .collect::<Vec<_>>();
        let mut head = row()
            .h(px(28.))
            .child(strong("指标", 12.5, t.muted).w(px(140.)));
        for (n, &i) in cmp.items.iter().enumerate() {
            head = head.child(
                strong(d.records[i].device.clone(), 13., t.series(n))
                    .min_w_0()
                    .flex_1()
                    .text_right()
                    .truncate(),
            );
        }
        matrix = matrix.child(head);
        let labels = if perf {
            vec![
                "平均帧率",
                "1% Low",
                "Low 首次有效",
                "平均功耗",
                "平均 CPU",
                "最高电池温度",
                "有效帧间隔",
            ]
        } else {
            vec![
                "起始电量",
                "当前电量",
                "平均输入功率",
                "峰值输入功率",
                "输入电能",
                "平均电压",
                "平均电流",
            ]
        };
        for (n, label) in labels.iter().enumerate() {
            let mut line = row()
                .h(px(22.))
                .child(text(label.to_string(), 13., t.muted).w(px(140.)));
            for st in &columns {
                let format = |v: Option<f64>, m: Metric| {
                    if v.is_some() {
                        format!("{} {}", m.format(v), m.unit())
                    } else {
                        "—".into()
                    }
                };
                let value = if perf {
                    match n {
                        0 => format(st.fps.average(), Metric::Fps),
                        1 => {
                            let (x, u) = st.low_label();
                            if x == "—" { x } else { format!("{x} {u}") }
                        }
                        2 => st
                            .first_low
                            .map(|t| format!("{} 秒", precise(t)))
                            .unwrap_or_else(|| "—".into()),
                        3 => format(st.power.average(), Metric::Power),
                        4 => format(st.cpu.average(), Metric::Cpu),
                        5 => format(st.temp.maximum(), Metric::Temp),
                        _ => st.frames.to_string(),
                    }
                } else {
                    match n {
                        0 => format(st.first_level, Metric::Level),
                        1 => format(st.last_level, Metric::Level),
                        2 => format(st.power.average(), Metric::Power),
                        3 => format(st.power.maximum(), Metric::Power),
                        4 => st
                            .energy
                            .map(|e| format!("{e:.3} Wh"))
                            .unwrap_or_else(|| "—".into()),
                        5 => format(st.voltage.average(), Metric::Volts),
                        _ => format(st.current.average(), Metric::Amps),
                    }
                };
                line = line.child(
                    strong(value, 13., t.text)
                        .flex_1()
                        .min_w_0()
                        .text_right()
                        .truncate(),
                );
            }
            matrix = matrix.child(rule(t.line)).child(line);
        }
        col()
            .min_w_0()
            .flex_1()
            .h_full()
            .child(crate::scroll::scroll_view(
                "analysis-scroll",
                &self.scrolls.analysis,
                body.child(matrix),
                t,
                cx,
            ))
    }
}
