use crate::{Act, Overlay, XPin, controls::*, data::*, model::*, theme::*};
use gpui::{prelude::*, *};

pub(super) fn group() -> Div {
    col().gap(px(7.))
}
pub(super) fn help(t: Theme, label: impl Into<SharedString>) -> Div {
    div()
        .text_color(t.muted)
        .text_size(px(12.5))
        .line_height(px(20.))
        .child(label.into())
}
pub(super) fn setting(t: Theme, title: &str, value: impl Into<SharedString>) -> Div {
    row()
        .h(px(32.))
        .gap(px(12.))
        .child(text(title.to_owned(), 13., t.muted))
        .child(space())
        .child(strong(value, 13., t.text).truncate())
}
pub(super) fn choice(
    t: Theme,
    action: Act,
    mark: &'static str,
    title: &str,
    sub: &str,
    checked: bool,
    cx: &mut Context<XPin>,
) -> Stateful<Div> {
    let fg = if checked { t.accent } else { t.text };
    let line = row()
        .px(px(11.))
        .py(px(9.))
        .gap(px(10.))
        .bg(selected_bg(t, checked))
        .rounded(px(8.))
        .border_1()
        .border_color(if checked {
            t.accent.opacity(0.2)
        } else {
            t.line
        })
        .child(icon(mark, 17., fg))
        .child(
            col()
                .min_w_0()
                .flex_1()
                .gap(px(3.))
                .child(strong(title.to_owned(), 13.5, fg).truncate())
                .when(!sub.is_empty(), |v| {
                    v.child(text(sub.to_owned(), 12., t.muted).truncate())
                }),
        )
        .when(checked, |v| v.child(icon("check", 16., t.accent)));
    hit(line, action, cx).hover(move |v| {
        v.bg(t.accent.opacity(0.08))
            .border_color(t.accent.opacity(0.35))
    })
}
pub(super) fn confirm(
    t: Theme,
    action: Act,
    title: &str,
    danger: bool,
    cx: &mut Context<XPin>,
) -> Div {
    row()
        .justify_end()
        .mt(px(10.))
        .gap(px(8.))
        .child(btn(t, Act::Dismiss, "", "取消", Neutral, cx))
        .child(btn(
            t,
            action,
            "",
            title,
            if danger { Stop } else { Primary },
            cx,
        ))
}

impl XPin {
    pub fn popup(&self, menu: Overlay, cx: &mut Context<Self>) -> Div {
        let t = self.theme();
        let backdrop = |alpha, cx: &mut Context<Self>| {
            hit(
                div().absolute().size_full().bg(black().opacity(alpha)),
                Act::Dismiss,
                cx,
            )
        };
        let outer = div()
            .absolute()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .occlude();
        if let Overlay::Chart(src, at) = menu {
            let (body, height) = self.chart_menu(src, cx);
            let mut card = t.panel().w(px(234.)).p(px(6.)).shadow_lg().child(body);
            if at.x > px(0.) {
                card = card
                    .absolute()
                    .left(px(f32::from(at.x).clamp(8., self.width - 242.)))
                    .top(px(
                        f32::from(at.y).clamp(8., (self.height - height - 12.).max(8.))
                    ));
            }
            return outer.child(backdrop(0.04, cx)).child(card.occlude());
        }
        let (title, content) = self.popup_contents(menu, cx);
        let panel = t
            .panel()
            .w(px(432.))
            .p(px(18.))
            .gap(px(16.))
            .shadow_lg()
            .child(
                row()
                    .child(strong(title, 17., t.text))
                    .child(space())
                    .child(btn(t, Act::Dismiss, "x", "", Quiet, cx).h(px(28.))),
            )
            .child(content);
        outer.child(backdrop(0.22, cx)).child(panel.occlude())
    }

    fn popup_contents(&self, menu: Overlay, cx: &mut Context<Self>) -> (&'static str, Div) {
        if !self.demo
            && let Some(content) = self.device_popup(menu, cx)
        {
            return content;
        }
        let t = self.theme();
        let d = self.desk();
        match menu {
            Overlay::Switch=>{
                let mut body=group();
                for (mode,sub) in [(Mode::Perf,"帧率、流畅度与功耗"),(Mode::Charge,"电量、功率与充电曲线")]{
                    let active=mode==d.mode;
                    let cell=row().gap(px(12.)).p(px(12.)).rounded(px(10.)).bg(selected_bg(t,active))
                        .child(logo(mode,42.)).child(col().gap(px(3.)).child(strong(mode.title(),15.,t.text))
                            .child(text(sub,12.,t.muted))).child(space())
                        .when(active,|v|v.child(icon("check",18.,t.accent)))
                        .when(!active,|v|v.child(arrow(t)));
                    body=body.child(hit(cell,Act::ChangeMode(mode),cx).hover(move|v|v.bg(t.accent.opacity(0.08))));
                }
                ("切换产品",body.child(help(t,"切换后会保留当前窗口中的采样、剪辑和分析状态。")))
            }
            Overlay::Appearance=>{
                let mut body=group().child(strong("外观",13.,t.muted));
                for (v,mark,name) in [(None,"settings","跟随系统"),(Some(false),"sun","浅色"),(Some(true),"moon","深色")] {
                    body=body.child(choice(t,Act::Dark(v),mark,name,"",self.dark==v,cx));
                }
                let shortcut=if cfg!(target_os="macos"){"⌘"}else{"Ctrl"};
                ("设置",body.child(rule(t.line))
                    .child(setting(t,"打开本地记录",format!("{shortcut} + O")))
                    .child(setting(t,"另存当前记录或选区",format!("{shortcut} + E")))
                    .child(setting(t,"撤销剪辑",format!("{shortcut} + Z")))
                    .child(rule(t.line)).child(help(t,concat!("XPin · GPUI   ",env!("CARGO_PKG_VERSION"))))
                    .child(help(t,if self.demo {"演示模式只在内存中运行，退出前可导出记录。"}else{"实测数据自动保存至本机。剪辑仅影响当前视图，可将结果另存为新文件。"})))
            }
            Overlay::Diagnostics | Overlay::AppleSetup | Overlay::AppleImage(_)=>("连接诊断",group()
                .child(row().gap(px(9.)).child(chip("模拟器运行中",t.green)).child(text(d.mode.title(),13.,t.text)))
                .child(setting(t,"已连接的演示设备",format!("{} 台",d.connected())))
                .child(setting(t,"模拟采集任务",format!("{} 个",d.live())))
                .child(setting(t,"USB / Wi-Fi 调试服务","未接入"))
                .child(setting(t,"本地记录","支持 XPin JSONL"))
                .child(rule(t.line)).child(help(t,"本原型不会搜索真实设备或连接手机。可以选择模拟设备，也可以打开已有记录查看曲线。"))
                .child(row().mt(px(8.)).gap(px(8.)).child(btn(t,Act::View(Overlay::Manual),"phone","模拟设备",Neutral,cx))
                    .child(btn(t,Act::Import,"folder","导入本地记录",Primary,cx)))),
            Overlay::Manual=>{
                let mut body=group().child(help(t,"选择一台演示设备。这里不会扫描局域网，也不会修改手机上的调试设置。"));
                for (i,s) in d.devices.iter().enumerate() {
                    let action=if s.connected {Act::Select(Source::Device(i))}else{Act::Connect(i)};
                    body=body.child(choice(t,action,"phone",&s.device,
                        &format!("{}   ·   {}",s.os,if s.connected{"已连接"}else{"点按连接"}),s.connected,cx));
                }
                ("连接模拟设备",body)
            }
            Overlay::Wifi(i)=>{
                let s=&d.devices[i];
                let next=if s.wireless{"USB"}else{"Wi-Fi"};
                ("设备连接",group().child(setting(t,"设备",s.device.clone()))
                    .child(setting(t,"当前通道",s.link()))
                    .child(row().gap(px(10.)).bg(t.chip).p(px(15.)).rounded(px(10.)).justify_center()
                        .child(icon(if s.wireless{"wifi"}else{"usb"},19.,t.muted)).child(strong(s.link(),15.,t.muted))
                        .child(icon("right",16.,t.muted)).child(icon(if s.wireless{"usb"}else{"wifi"},19.,t.accent))
                        .child(strong(next,15.,t.accent)))
                    .child(help(t,"只切换当前模拟设备的连接方式。不会开启真实设备的无线调试。"))
                    .child(confirm(t,Act::Wireless(i),if s.wireless{"切回 USB"}else{"转无线"},false,cx)))
            }
            Overlay::Apps(i)=>{
                let q=self.search.read(cx).text.trim().to_lowercase();
                let mut body=group().child(self.search_field("搜索应用名或包名",cx));
                let mut count=0;
                for (j,(name,id)) in APPS.iter().enumerate() {
                    if !name.contains(&q) && !id.contains(&q) {continue}
                    count+=1;
                    let item=row().rounded(px(8.)).p(px(9.)).gap(px(10.)).child(app_icon(j,37.))
                        .child(col().gap(px(2.)).child(strong(*name,14.,t.text)).child(text(*id,12.,t.muted)))
                        .child(space()).when(*id==d.devices[i].package,|v|v.child(icon("check",17.,t.accent)));
                    body=body.child(hit(item,Act::App(i,j),cx).hover(move|v|v.bg(t.chip)));
                }
                ("选择演示应用",body.when(count==0,|v|v.child(help(t,"没有匹配的应用。"))))
            }
            Overlay::Layer(i)=>{
                let s=&d.devices[i];
                let mut body=group().child(help(t,"指定演示设备的 FPS 图层，采样数据仍由模拟器生成。"));
                for (n,title,detail) in [(0,"自动","自动选择前台应用的渲染图层"),(1,"SurfaceView",&s.package[..]),(2,"BLAST",&s.package[..])]{
                    body=body.child(choice(t,Act::Layer(i,n),"layers",title,detail,n==s.layer,cx));
                }
                ("FPS 图层",body)
            }
            Overlay::Graphics(src)=>{
                let s=d.get(src);
                ("图形增强",group()
                    .child(setting(t,"应用",s.app.clone())).child(setting(t,"设备",s.device.clone()))
                    .child(setting(t,"图层",["自动 · SurfaceView","SurfaceView","BLAST"][s.layer]))
                    .child(rule(t.line)).child(setting(t,"超分辨率","未开启")).child(setting(t,"插帧","未开启"))
                    .child(help(t,"当前为模拟状态。原型未连接图形驱动，无法检测或修改真实设备的增强选项。")))
            }
            Overlay::Metrics(src)=>{
                let s=d.get(src);
                let mut body=group().child(help(t,"帧率、1% Low 和整机功耗始终显示。勾选其他指标即可添加图表。"));
                for m in OPTIONAL {
                    let selected=s.extra.contains(&m);
                    let cell=row().gap(px(9.)).px(px(10.)).h(px(39.)).rounded(px(8.)).bg(selected_bg(t,selected))
                        .child(icon(metric_icon(m),16.,t.metric(m))).child(strong(m.name(t.mode),13.,t.text))
                        .child(text(m.unit(),12.,t.muted)).child(space()).child(toggle(t,selected));
                    body=body.child(hit(cell,Act::Toggle(src,m),cx).hover(move|v|v.bg(t.accent.opacity(0.09))));
                }
                if d.board && d.page==Page::Devices {
                    body=body.child(rule(t.line)).child(choice(t,Act::Dual(src),"battery","双电芯功耗校正 ×2","",s.line.dual,cx));
                }
                (if s.state==State::History{"显示指标"}else{"采集指标"},body.child(rule(t.line))
                    .child(row().child(btn(t,Act::Defaults(src),"reset","恢复默认",Quiet,cx)).child(space())
                        .child(btn(t,Act::Dismiss,"check","完成",Primary,cx))))
            }
            Overlay::Smooth(src)=>("流畅度",smoothness(t,d.get(src))),
            Overlay::Reset(src)=>{
                let charge=d.mode==Mode::Charge;
                ("重置演示采样",group().child(help(t,if charge{"将清空本次充电测试的所有设备读数，保留记录页中的历史记录。"}
                    else{"将清空当前设备的演示曲线和未保存的剪辑。已归档的记录不受影响。"}))
                    .child(confirm(t,if charge{Act::ResetCharge}else{Act::Reset(src)},"重置",true,cx)))
            }
            Overlay::Thermal(src)=>("热像预览",thermal(t,d.get(src))),
            Overlay::Board=>{
                let mut body=group().child(help(t,"至少保留两台设备。窗口放不下时，点按左侧设备即可切换到对应列。"));
                let many=d.devices.iter().filter(|s|s.connected&&s.visible).count()>2;
                for (i,s) in d.devices.iter().enumerate().filter(|(_,s)|s.connected) {
                    let cell=row().rounded(px(7.)).gap(px(9.)).p(px(10.)).child(icon("phone",17.,t.muted))
                        .child(strong(s.device.clone(),13.,t.text)).child(text(s.link(),12.,t.muted))
                        .child(space()).child(toggle(t,s.visible));
                    body=if many||!s.visible {body.child(hit(cell,Act::Include(i),cx).hover(move|v|v.bg(t.chip)))}
                        else{body.child(cell.opacity(0.65))};
                }
                ("显示设备",body.child(btn(t,Act::Dismiss,"check","完成",Primary,cx)))
            }
            Overlay::Meter(i)=>{
                let s=&d.devices[i];
                ("绑定功率计",group().child(setting(t,"设备",s.device.clone()))
                    .child(choice(t,Act::Meter(i),"bolt","POWER-Z KM003C",if s.meter{"模拟功率计 · 已绑定"}else{"模拟功率计 · 点击绑定"},s.meter,cx))
                    .child(help(t,"解绑后将只记录电量，并保留已有的功率曲线。模拟读数不来自真实 USB 仪表。"))
                    .child(confirm(t,Act::Meter(i),if s.meter{"解除绑定"}else{"绑定功率计"},false,cx)))
            }
            Overlay::Filter=>{
                let mut body=group();
                for (n,label) in ["全部记录","未导出","已导出","本地导入"].iter().enumerate() {
                    body=body.child(choice(t,Act::Filter(n as u8),"file",label,"",n==d.filter as usize,cx));
                }
                ("筛选记录",body)
            }
            Overlay::Remove(i)=>("移除记录",group().child(setting(t,"设备",d.records[i].device.clone()))
                .child(help(t,"仅从当前列表移除这份记录。原始文件和已导出的表格会保留。"))
                .child(confirm(t,Act::Remove(i),"移除",true,cx))),
            Overlay::Chart(..)=>unreachable!("chart menus are anchored"),
        }
    }

    fn chart_menu(&self, src: Source, cx: &mut Context<Self>) -> (Div, f32) {
        let t = self.theme();
        let d = self.desk();
        let session = (src != Source::Comparison).then(|| d.get(src));
        let (sel, zoom) = if let Some(s) = session {
            (s.line.selection, s.line.zoom)
        } else {
            (d.compare.selection, d.compare.zoom)
        };
        let mut body = col().gap(px(2.));
        let mut actions = Vec::new();
        if let Some((a, b)) = sel {
            if b > a {
                actions.push((Act::Zoom(src), "expand", "放大选区"));
            }
            actions.push((Act::Clear(src), "x", "清除选区"));
        }
        if zoom.is_some() {
            actions.push((Act::All(src), "range", "恢复全程"));
        }
        if let Some(s) = session {
            if !s.line.rows.is_empty() {
                actions.push((
                    Act::Export(src),
                    "export",
                    if sel.is_some() {
                        "导出选区"
                    } else {
                        "导出全部"
                    },
                ));
            }
            if s.mode == Mode::Perf {
                actions.push((Act::View(Overlay::Metrics(src)), "sliders", "显示指标"));
                actions.push((Act::View(Overlay::Smooth(src)), "pulse", "流畅度"));
            } else if s.line.totals.power.n > 0 {
                actions.push((
                    Act::ChargeMetric(src, !s.level_chart),
                    "swap",
                    if s.level_chart {
                        "查看输入功率"
                    } else {
                        "查看电量"
                    },
                ));
            }
            if s.line.can_undo() {
                actions.push((Act::Undo(src), "undo", "撤销删除"));
            }
            if sel.is_some() {
                actions.push((Act::Cut(src), "trash", "删除选区"));
            }
        } else {
            actions.push((
                Act::Common,
                "timer",
                if d.compare.common {
                    "显示完整时长"
                } else {
                    "仅看共同时长"
                },
            ));
            actions.push((Act::Import, "folder", "导入本地记录"));
        }
        let height = 50. + actions.len() as f32 * 35.;
        body = body
            .child(
                text(
                    sel.map_or_else(
                        || "拖动框选 · 滚轮缩放".to_owned(),
                        |(a, b)| format!("{} – {}", clock(a), clock(b)),
                    ),
                    12.,
                    t.muted,
                )
                .mx(px(9.))
                .my(px(5.)),
            )
            .child(rule(t.line));
        for (action, mark, title) in actions {
            let color = if matches!(action, Act::Cut(_)) {
                t.red
            } else {
                t.text
            };
            let line = row()
                .h(px(33.))
                .px(px(9.))
                .gap(px(10.))
                .rounded(px(6.))
                .child(icon(mark, 15., color))
                .child(text(title, 13., color));
            body = body.child(hit(line, action, cx).hover(move |v| v.bg(t.active)));
        }
        (body, height)
    }
}

fn smoothness(t: Theme, s: &Session) -> Div {
    let l = &s.line;
    let stats = l.stats();
    let mut frames = l
        .selected_rows()
        .iter()
        .filter(|p| !p.gap)
        .flat_map(|p| p.frames.iter().copied())
        .collect::<Vec<u64>>();
    let mut percentile = |p: usize| {
        if frames.is_empty() {
            return "—".to_owned();
        }
        let index = (frames.len() * p).div_ceil(100) - 1;
        let (_, value, _) = frames.select_nth_unstable(index);
        format!("{:.2} ms", *value as f64 / 1e6)
    };
    let caption = l
        .selection
        .map(|(a, b)| format!("选区  {} – {}", clock(a), clock(b)))
        .unwrap_or_else(|| "全程统计".into());
    let (low, unit) = stats.low_label();
    let first = stats
        .first_low
        .map(|n| format!("{} 秒", precise(n)))
        .unwrap_or_else(|| "—".into());
    let msg = if stats.frames == 0 {
        "这段数据没有逐帧间隔，无法从原始帧时间计算百分位。"
    } else {
        "1% Low 需要累计 100 个有效间隔，0.1% Low 需要 1000 个。选区独立计算，剪辑后从新起点重新累计。"
    };
    group()
        .child(
            row()
                .child(chip(caption, t.accent))
                .child(space())
                .child(text(s.device.clone(), 13., t.muted).truncate()),
        )
        .child(
            row()
                .gap(px(10.))
                .bg(t.chip)
                .rounded(px(9.))
                .p(px(13.))
                .child(stat(
                    t,
                    "平均帧率",
                    Metric::Fps.format(stats.fps.average()),
                    "fps",
                    t.blue,
                ))
                .child(stat(t, "1% Low", low, unit, t.purple))
                .child(stat(
                    t,
                    "0.1% Low",
                    Metric::Tail.format(stats.tail),
                    "fps",
                    t.purple,
                )),
        )
        .child(setting(t, "有效帧间隔", format!("{} 个", stats.frames)))
        .child(setting(t, "1% Low 首次有效位置", first))
        .child(rule(t.line))
        .child(setting(t, "帧时间中位数", percentile(50)))
        .child(setting(t, "P95 帧时间", percentile(95)))
        .child(setting(t, "P99 帧时间", percentile(99)))
        .child(setting(t, "最长帧时间", percentile(100)))
        .child(rule(t.line))
        .child(help(t, msg))
}

// A compact simulated false-colour display for previewing the thermal panel.
// Drawn directly into the scene, with no camera or device access.
fn thermal(t: Theme, s: &Session) -> Div {
    let temp = s.line.rows.last().and_then(|v| v.temp).unwrap_or(29.);
    let elapsed = s.line.end() as f32;
    let phase = 0.018 * (elapsed * 0.07).sin();
    let map = canvas(
        |_, _, _| {},
        move |b, _, window, _| {
            let w = b.size.width / 46.;
            let h = b.size.height / 85.;
            for j in 0..85 {
                for i in 0..46 {
                    let x = i as f32 / 45.;
                    let y = j as f32 / 84.;
                    let hot = (-24. * (x - 0.6 - phase).powi(2) - 48. * (y - 0.25).powi(2)).exp();
                    let cell = (-6. * (x - 0.43).powi(2) - 7. * (y - 0.63).powi(2)).exp();
                    let level = (0.84 * hot + 0.38 * cell + 0.08 + (temp as f32 - 30.) * 0.008)
                        .clamp(0., 1.);
                    let tone = hsla(
                        0.75 * (1. - level).powf(2.0) + 0.01,
                        0.92,
                        0.23 + level * 0.45,
                        1.,
                    );
                    let origin = b.origin + point(w * i as f32, h * j as f32);
                    window.paint_quad(fill(
                        Bounds::new(origin, size(w + px(0.6), h + px(0.6))),
                        tone,
                    ));
                }
            }
        },
    )
    .size_full();
    let phone = div()
        .relative()
        .w(px(132.))
        .h(px(241.))
        .rounded(px(21.))
        .overflow_hidden()
        .bg(t.chip)
        .child(map)
        .child(
            div()
                .absolute()
                .left(px(72.))
                .top(px(54.))
                .size(px(15.))
                .rounded_full()
                .border_2()
                .border_color(color(0xffffff))
                .shadow_sm(),
        );
    group()
        .child(
            row().gap(px(21.)).p(px(12.)).child(phone).child(
                col()
                    .flex_1()
                    .min_w_0()
                    .gap(px(12.))
                    .child(strong(s.device.clone(), 16., t.text).truncate())
                    .child(row().child(chip("热像模拟", t.amber)))
                    .child(rule(t.line))
                    .child(text("热点温度", 12., t.muted))
                    .child(strong(format!("{:.1} °C", temp + 3.2), 25., t.red))
                    .child(text("平均温度", 12., t.muted))
                    .child(strong(format!("{temp:.1} °C"), 20., t.text)),
            ),
        )
        .child(rule(t.line))
        .child(help(
            t,
            "温度分布由演示采样生成。原型没有调用摄像头或连接热像仪。",
        ))
}
