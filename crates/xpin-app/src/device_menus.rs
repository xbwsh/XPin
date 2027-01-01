//! Device controls for the live workspace. All labels and measurement rows
//! are derived from discovery or capture responses.
use crate::{
    Act, Overlay, XPin,
    controls::*,
    data::Mode,
    live::DeviceAct as Cmd,
    overlays::{choice, confirm, group, help, setting},
    theme::*,
};
use gpui::{prelude::*, *};

fn action(cmd: Cmd) -> Act {
    Act::Device(cmd)
}

impl XPin {
    pub fn empty_devices(&self, cx: &mut Context<Self>) -> Div {
        let t = self.theme();
        let h = &self.hardware;
        let scanning = h.scanning != 0;
        let detail = if scanning {
            if cfg!(target_os = "macos") {
                "正在查找 iPhone 和 iPad…"
            } else {
                "正在检查 Android、鸿蒙和 iOS 调试通道…"
            }
        } else if !h.error.is_empty() {
            &h.error
        } else if cfg!(target_os = "macos") {
            h.discovery.notices.first().map(String::as_str).unwrap_or("用 USB 连接 iPhone 或 iPad，解锁并在 Finder 中确认信任。开启 Wi-Fi 同步后也可以无线连接。")
        } else if let Some(issue) = h.discovery.notices.iter().find(|note| {
            !(note.starts_with("Android · ") && !h.discovery.adb
                || note.starts_with("HarmonyOS · ") && !h.discovery.hdc
                || note.starts_with("iOS · ") && !h.discovery.apple)
        }) {
            issue
        } else if !h.discovery.adb && !h.discovery.hdc && !h.discovery.apple {
            "暂时没有可用的设备通道。打开「连接诊断」查看工具和驱动状态。"
        } else {
            "用 USB 连接手机，解锁并允许调试或信任这台电脑。也可以手动连接已授权的无线设备。"
        };
        col()
            .flex_1()
            .h_full()
            .justify_center()
            .items_center()
            .child(
                col()
                    .w(px(432.))
                    .items_center()
                    .gap(px(16.))
                    .child(
                        row()
                            .size(px(68.))
                            .bg(t.accent.opacity(0.09))
                            .rounded(px(19.))
                            .justify_center()
                            .child(icon("phone", 36., t.accent)),
                    )
                    .child(strong(
                        if scanning {
                            "正在查找设备"
                        } else {
                            "连接测试设备"
                        },
                        23.,
                        t.text,
                    ))
                    .child(help(t, detail.to_owned()).text_center().px(px(14.)))
                    .child(
                        row()
                            .gap(px(10.))
                            .child(btn(t, Act::Scan, "refresh", "重新查找", Primary, cx))
                            .when(!cfg!(target_os = "macos"), |v| {
                                v.child(btn(
                                    t,
                                    Act::View(Overlay::Manual),
                                    "wifi",
                                    "手动连接",
                                    Neutral,
                                    cx,
                                ))
                            }),
                    )
                    .child(
                        row()
                            .gap(px(10.))
                            .child(btn(
                                t,
                                Act::View(Overlay::Diagnostics),
                                "info",
                                "连接诊断",
                                Quiet,
                                cx,
                            ))
                            .child(btn(t, Act::Import, "folder", "打开记录", Quiet, cx)),
                    ),
            )
    }

    pub fn device_popup(
        &self,
        menu: Overlay,
        cx: &mut Context<Self>,
    ) -> Option<(&'static str, Div)> {
        let t = self.theme();
        let d = self.desk();
        let h = &self.hardware;
        let disc = &h.discovery;
        let (title, mut body) = match menu {
            Overlay::AppleSetup => ("iPhone 与 iPad 连接", self.apple_panel(cx)),
            Overlay::AppleImage(i) => {
                let s = d.devices.get(i)?;
                let mut pane = group()
                    .child(setting(t, "设备", s.device.clone()))
                    .child(setting(t, "连接方式", s.link()))
                    .child(rule(t.line));
                if h.preparing.is_some() {
                    pane = pane.child(help(
                        t,
                        "正在准备开发者映像，请保持连接。关闭此窗口后会继续。",
                    ));
                } else {
                    pane=pane.child(help(t,"仅性能采集需要开发者映像。请先解锁设备，打开「设置 → 隐私与安全性 → 开发者模式」。"))
                        .child(help(t,"会优先使用已挂载的映像。需要时会从 GitHub 下载映像，并向 Apple 发送设备标识等签发所需信息。"))
                        .child(confirm(t,action(Cmd::PrepareImage(i)),"准备映像",false,cx));
                }
                ("开发者映像", pane)
            }
            Overlay::Diagnostics => {
                let channel = |name: &str, platform: &str, tool: &str, ok: bool| {
                    let count = disc
                        .phones
                        .iter()
                        .filter(|p| p.platform == platform)
                        .count();
                    let (status, color) = if h.scanning != 0 {
                        ("检查中".to_owned(), t.muted)
                    } else if !h.error.is_empty() {
                        ("未完成检查".to_owned(), t.muted)
                    } else if ok && count > 0 {
                        (format!("已连接 {count} 台"), t.green)
                    } else if ok {
                        ("可用 · 未连接".to_owned(), t.blue)
                    } else if disc.failed.iter().any(|s| s == name) {
                        ("连接异常".to_owned(), t.amber)
                    } else {
                        ("缺少工具".to_owned(), t.amber)
                    };
                    row()
                        .h(px(32.))
                        .child(text(format!("{name}  ·  {tool}"), 13., t.text))
                        .child(space())
                        .child(chip(status, color))
                };
                let adb = if disc.adb_bundled {
                    "内置 ADB"
                } else if disc.adb {
                    "外部 ADB"
                } else {
                    "ADB"
                };
                let (summary, color) = if h.scanning != 0 {
                    ("正在查找", t.blue)
                } else if !h.error.is_empty() {
                    ("查找失败", t.red)
                } else {
                    ("查找完成", t.green)
                };
                let mut b = group()
                    .child(row().gap(px(8.)).child(chip(summary, color)).child(text(
                        format!("已连接 {} 台设备", d.connected()),
                        13.,
                        t.muted,
                    )))
                    .when(!cfg!(target_os = "macos"), |v| {
                        v.child(channel("Android", "Android", adb, disc.adb))
                            .child(channel("HarmonyOS", "Harmony", "HDC", disc.hdc))
                    })
                    .child(self.apple_row(cx))
                    .when(!cfg!(target_os = "macos"), |v| {
                        v.child(setting(
                            t,
                            "Android 设备缓存",
                            if disc.recorder {
                                "可选"
                            } else {
                                "直接采样"
                            },
                        ))
                    })
                    .child(rule(t.line));
                let mut log = group();
                if !h.error.is_empty() {
                    log = log.child(help(t, h.error.clone()));
                }
                for line in &disc.notices {
                    log = log.child(help(t, line.clone()));
                }
                for s in &d.devices {
                    if !s.status.is_empty() {
                        log = log.child(help(t, format!("{} · {}", s.device, s.status)));
                    }
                }
                b = b.child(log.max_h(px(115.)).id("tool-notices").overflow_y_scroll())
                    .child(help(t,if cfg!(target_os="macos") {"请解锁设备并在 Finder 中确认信任。性能采集还需开发者模式和映像。"}else{"鸿蒙请打开 USB 调试并允许连接。iPhone 请解锁并信任电脑，性能采集另需开发者模式和映像。"}))
                    .child(row().gap(px(6.))
                        .child(btn(t, Act::Scan, "refresh", if h.scanning == 0 { "重新查找" } else { "查找中…" }, Primary, cx))
                        .when(!cfg!(target_os="macos"),|v|v.child(btn(t,action(Cmd::OpenTools),"folder","工具目录",Neutral,cx)))
                        .child(btn(t,action(Cmd::OpenFolder),"folder","记录目录",Neutral,cx)));
                ("连接诊断", b)
            }
            Overlay::Manual => {
                let mut b = group().child(
                    segment(t)
                        .child(option(
                            t,
                            action(Cmd::Platform(false)),
                            "Android",
                            !h.harmony,
                            cx,
                        ))
                        .child(option(
                            t,
                            action(Cmd::Platform(true)),
                            "HarmonyOS",
                            h.harmony,
                            cx,
                        )),
                );
                if !h.harmony {
                    b = b.child(
                        row()
                            .gap(px(6.))
                            .child(option(t, action(Cmd::PairMode(false)), "连接", !h.pair, cx))
                            .child(option(
                                t,
                                action(Cmd::PairMode(true)),
                                "首次配对",
                                h.pair,
                                cx,
                            )),
                    );
                }
                let hint = if h.pair {
                    "192.168.1.20:37123 123456"
                } else {
                    "192.168.1.20:5555"
                };
                b = b.child(help(t,if h.pair {"在手机上选择「使用配对码配对设备」。填写配对地址、空格和六位配对码。"}
                    else {"请填写手机显示的 IPv4 地址和连接端口。Android 配对端口与连接端口通常不同。"}))
                    .child(self.search_field(hint,cx))
                    .child(confirm(t,action(Cmd::Connect),if h.pair{"配对"}else{"连接"},false,cx));
                ("无线连接", b)
            }
            Overlay::Wifi(i) => {
                let s = &d.devices[i];
                let mut b = group()
                    .child(setting(t, "设备", s.device.clone()))
                    .child(setting(t, "当前连接", s.link()));
                let (title, label) = if let Some((endpoint, _)) = &h.confirmation {
                    b = b.child(rule(t.line)).child(setting(t,"目标地址",endpoint.clone()))
                        .child(help(t,"当前端口不接受连接。继续会通过 USB 重启手机的调试服务，并在 5555 端口开放调试。仅在可信局域网使用，测试后请关闭无线调试。"));
                    ("确认开启无线调试", "开启并连接")
                } else if s.wireless {
                    b = b.child(help(t,"请先连接 USB 数据线并允许调试。切换只影响 XPin 的后续采集，不会关闭手机的无线调试端口。"));
                    ("切换连接", "切到 USB")
                } else {
                    b = b.child(help(t,if s.platform=="iOS" && cfg!(target_os="macos") {"请先在 Finder 中启用通过 Wi-Fi 显示此设备。"}else if s.platform=="iOS" {"请先使用 Apple 设备或 iTunes 为这台手机开启 Wi-Fi 同步。"}
                        else {"保持 USB 连接，让手机和电脑处于同一局域网。优先使用已授权的无线连接，需要开启端口时会再次确认。"}));
                    ("转无线", "检查并连接")
                };
                if !h.menu_busy {
                    b = b.child(confirm(
                        t,
                        Act::Wireless(i),
                        label,
                        h.confirmation.is_some(),
                        cx,
                    ));
                }
                (title, b)
            }
            Overlay::Apps(i) => {
                let s = &d.devices[i];
                let filter = self.search.read(cx).text.trim().to_ascii_lowercase();
                let mut b = group().child(self.search_field("搜索应用或输入完整包名", cx));
                let mut tools = row().gap(px(6.));
                if s.platform != "iOS" {
                    tools =
                        tools.child(tool(t, action(Cmd::Foreground(i)), "phone", "识别前台", cx));
                }
                tools = tools.child(tool(
                    t,
                    Act::View(Overlay::Apps(i)),
                    "refresh",
                    "重新读取",
                    cx,
                ));
                if !filter.is_empty() {
                    tools =
                        tools.child(tool(t, action(Cmd::ManualApp(i)), "check", "使用输入", cx));
                }
                b = b.child(tools);
                let mut list = group();
                let mut count = 0;
                for (n, id) in h
                    .choices
                    .iter()
                    .enumerate()
                    .filter(|(_, id)| id.to_ascii_lowercase().contains(&filter))
                    .take(100)
                {
                    count += 1;
                    list = list.child(
                        choice(
                            t,
                            action(Cmd::Pick(i, n)),
                            "apps",
                            id,
                            "",
                            *id == s.package,
                            cx,
                        )
                        .flex_none(),
                    );
                }
                if count == 100 {
                    b = b.child(help(t, "已显示前 100 项，可输入包名缩小范围。"));
                }
                if count == 0 && !h.menu_busy && h.menu_message.is_empty() {
                    b = b.child(help(t, "未找到匹配项，可以直接输入完整应用标识。"));
                }
                (
                    "选择应用",
                    b.child(
                        list.max_h(px((self.height - 330.).clamp(140., 355.)))
                            .id("application-list")
                            .overflow_y_scroll(),
                    ),
                )
            }
            Overlay::Layer(i) => {
                let s = &d.devices[i];
                let p = s.probe.as_ref()?;
                let mut b = group().child(choice(
                    t,
                    Act::Layer(i, 0),
                    "layers",
                    "自动匹配",
                    "优先选择目标应用的活跃呈现图层",
                    p.layer.is_empty(),
                    cx,
                ));
                let mut items = group();
                for (n, name) in h.choices.iter().enumerate() {
                    items = items.child(
                        choice(
                            t,
                            Act::Layer(i, n + 1),
                            "layers",
                            name,
                            "",
                            *name == p.layer,
                            cx,
                        )
                        .flex_none(),
                    );
                }
                b = b.child(items.max_h(px(200.)).id("layers-list").overflow_y_scroll());
                if h.choices.is_empty() && !h.menu_busy && h.menu_message.is_empty() {
                    b = b.child(help(t, "请将目标应用切到手机前台，或使用自动匹配。"));
                }
                if disc.recorder {
                    b = b.child(choice(
                        t,
                        action(Cmd::Recorder(i)),
                        "history",
                        "使用 Android 设备缓存",
                        "开始采集时临时上传采样组件，停止时清理",
                        p.recorder,
                        cx,
                    ));
                }
                ("FPS 图层", b)
            }
            Overlay::Graphics(src) => {
                let s = d.get(src);
                (
                    "图形增强",
                    group()
                        .child(setting(t, "设备", s.device.clone()))
                        .child(setting(t, "目标", s.package.clone()))
                        .child(rule(t.line))
                        .child(help(t, "仅读取设备能够报告的图形增强状态。")),
                )
            }
            Overlay::Meter(i) => {
                let s = &d.devices[i];
                let p = s.probe.as_ref()?;
                let mut b = group()
                    .child(setting(t, "设备", s.device.clone()))
                    .child(choice(
                        t,
                        action(Cmd::Bind(i, None)),
                        "battery",
                        "仅采集手机电量与温度",
                        "不使用 USB 功率计",
                        p.meter.is_empty(),
                        cx,
                    ));
                for (n, m) in h.meters.iter().enumerate() {
                    b = b.child(choice(
                        t,
                        action(Cmd::Bind(i, Some(n))),
                        "bolt",
                        "POWER-Z KM003C",
                        &m.name,
                        p.meter == m.key,
                        cx,
                    ));
                }
                if h.meters.is_empty() && !h.menu_busy {
                    b=b.child(help(t,"未发现可用的 POWER-Z KM003C。请检查 WinUSB 驱动，并关闭其他占用仪表的软件。"));
                }
                (
                    "绑定功率计",
                    b.child(row().child(btn(
                        t,
                        Act::View(menu),
                        "refresh",
                        "刷新列表",
                        Neutral,
                        cx,
                    ))),
                )
            }
            Overlay::Reset(src) => {
                let charge = d.mode == Mode::Charge;
                let active = if charge {
                    d.devices.iter().any(|s| s.state.active() || s.pending())
                } else {
                    d.get(src).state.active() || d.get(src).pending()
                };
                let mut b = group();
                if active {
                    b = b.child(help(t, "请先结束测试。已采集的数据将保存至本地记录。"));
                } else {
                    b = b
                        .child(help(
                            t,
                            if charge {
                                "清空本次充电测试面板，保留已保存的本地记录。"
                            } else {
                                "清空当前设备面板，保留已保存的本地记录。"
                            },
                        ))
                        .child(confirm(
                            t,
                            if charge {
                                Act::ResetCharge
                            } else {
                                Act::Reset(src)
                            },
                            "重置",
                            true,
                            cx,
                        ));
                }
                ("重置测试", b)
            }
            Overlay::Thermal(_) => ("红外热像", self.camera_panel(cx)),
            _ => return None,
        };
        if h.menu_busy && !matches!(menu, Overlay::AppleImage(_)) {
            body = body.child(help(t, "正在读取设备，请稍候…"));
        } else if !h.menu_message.is_empty() {
            body = body.child(
                div()
                    .max_h(px(if matches!(menu, Overlay::Graphics(_)) {
                        295.
                    } else {
                        86.
                    }))
                    .id("device-feedback")
                    .overflow_y_scroll()
                    .child(help(t, h.menu_message.clone())),
            );
        }
        Some((title, body))
    }

    fn camera_panel(&self, cx: &mut Context<Self>) -> Div {
        let t = self.theme();
        let Some(stream) = &self.hardware.thermal else {
            return group()
                .child(help(
                    t,
                    "仅连接 C200 Pro 热像仪。需在工具目录或 PATH 中提供支持 DirectShow 的 FFmpeg。",
                ))
                .child(help(
                    t,
                    "预览不保存文件。录制会在记录目录写入原始温度矩阵和 CSV，关闭此面板时停止。",
                ))
                .child(
                    row()
                        .gap(px(8.))
                        .child(btn(
                            t,
                            action(Cmd::Camera(false)),
                            "camera",
                            "开始预览",
                            Neutral,
                            cx,
                        ))
                        .child(btn(
                            t,
                            action(Cmd::Camera(true)),
                            "play",
                            "录制热像",
                            Primary,
                            cx,
                        )),
                );
        };
        let mut body = group();
        if let Some(frame) = &stream.frame {
            let stats = &frame["stats"];
            let min = stats["Min"].as_f64().unwrap_or(0.);
            let max = stats["Max"].as_f64().unwrap_or(0.);
            let pixels: Vec<u64> = frame["pixels"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|v| v.as_u64())
                .collect();
            let map = canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    let w = bounds.size.width / 48.;
                    let h = bounds.size.height / 64.;
                    for (i, raw) in pixels.iter().take(3072).enumerate() {
                        let c = *raw as f64 / 10. - 273.15;
                        let level = ((c - min) / (max - min).max(0.01)).clamp(0., 1.) as f32;
                        let tone = hsla(
                            0.75 * (1. - level).powi(2) + 0.01,
                            0.92,
                            0.23 + level * 0.45,
                            1.,
                        );
                        let origin =
                            bounds.origin + point(w * (i % 48) as f32, h * (i / 48) as f32);
                        window.paint_quad(fill(
                            Bounds::new(origin, size(w + px(0.5), h + px(0.5))),
                            tone,
                        ));
                    }
                },
            )
            .size_full();
            let mut info = col().gap(px(8.)).flex_1();
            for (label, v) in [
                ("最高温度", &stats["Max"]),
                ("平均温度", &stats["Mean"]),
                ("最低温度", &stats["Min"]),
                ("中心温度", &frame["center"]),
            ] {
                if let Some(n) = v.as_f64() {
                    info = info.child(setting(t, label, format!("{n:.1} °C")));
                }
            }
            body = body.child(
                row()
                    .gap(px(20.))
                    .child(
                        div()
                            .w(px(165.))
                            .h(px(220.))
                            .overflow_hidden()
                            .rounded(px(7.))
                            .child(map),
                    )
                    .child(info),
            );
        }
        if !stream.folder.is_empty() {
            body = body.child(row().gap(px(6.)).child(chip("录制中", t.red)).child(btn(
                t,
                action(Cmd::OpenFolder),
                "folder",
                "记录目录",
                Plain,
                cx,
            )));
        }
        body.child(row().child(btn(t, action(Cmd::EndCamera), "stop", "停止热像", Stop, cx)))
    }
}
