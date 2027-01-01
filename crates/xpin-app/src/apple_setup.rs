//! Observe Windows locally even before an iPhone is visible to usbmux.
//! The installer runs independently of both GPUI and the capture command pipe.
use crate::{
    Act, Overlay, XPin,
    controls::*,
    live::DeviceAct,
    model::Page,
    overlays::{group, help, setting},
    theme::*,
};
use anyhow::{Result, ensure};
use gpui::{prelude::*, *};
use std::{
    sync::mpsc::{self, Receiver, TryRecvError},
    time::Duration,
};
use xpin_device::{
    Discovery,
    apple::{self, Action, Outcome, Service, Status},
};

#[derive(Default)]
pub(crate) struct AppleSetup {
    pub status: Status,
    pub prompted: bool,
    pub working: Option<Action>,
    pub feedback: Option<Result<Outcome, String>>,
    result: Option<Receiver<Result<Outcome, String>>>,
    observed: bool,
    rescan: bool,
    retries: u8,
}

#[derive(Debug, PartialEq)]
enum Next {
    Wait,
    Refresh,
    Prompt,
}

fn usb_ok(d: &Discovery) -> bool {
    d.phones.iter().any(|p| p.platform == "iOS" && p.usb)
}

impl AppleSetup {
    fn action(&self, d: &Discovery) -> Option<Action> {
        // A missing bridge needs a complete XPin package, not a system install.
        if !d.apple && !d.failed.iter().any(|p| p == "iOS") {
            return None;
        }
        self.status.action(d.apple, usb_ok(d))
    }

    fn start(&mut self, action: Action, status: Status) -> Result<()> {
        ensure!(self.working.is_none(), "设备设置正在进行中");
        let (tx, rx) = mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name("XPin Apple setup".into())
            .spawn(move || {
                let _ = tx.send(apple::run(action, status).map_err(|e| e.to_string()));
            })?;
        self.prompted = true;
        self.working = Some(action);
        self.feedback = None;
        self.result = Some(rx);
        Ok(())
    }

    fn receive(&mut self) -> bool {
        let Some(rx) = &self.result else { return false };
        let outcome = match rx.try_recv() {
            Ok(outcome) => outcome,
            Err(TryRecvError::Empty) => return false,
            Err(TryRecvError::Disconnected) => Err("设备设置意外结束，请重新检测。".into()),
        };
        self.rescan |= matches!(outcome, Ok(Outcome::Verify | Outcome::Changed));
        self.result = None;
        self.working = None;
        self.feedback = Some(outcome);
        true
    }

    fn observe(&mut self, status: Status) -> bool {
        let changed = !self.observed || status != self.status;
        if changed {
            // The normal launch scan handles the first observation. On hot
            // plug, wait for a second identical observation before acting.
            self.rescan |= self.observed && status.usb.is_some();
            if status.usb == Some(0) {
                self.prompted = false;
            }
            if self.observed && self.working.is_none() && status.usb.is_some() {
                self.feedback = None;
            }
            self.status = status;
            self.observed = true;
            self.retries = 0;
        }
        self.receive() || changed
    }

    fn next(&mut self, d: &Discovery) -> Next {
        if self.working.is_some() {
            return Next::Wait;
        }
        if std::mem::take(&mut self.rescan) {
            return Next::Refresh;
        }
        if !self.status.attached() {
            return Next::Wait;
        }
        if !self.prompted && self.action(d).is_some() {
            self.prompted = true;
            return Next::Prompt;
        }
        // After setup the phone may still be waiting for Trust. Retry only
        // briefly. Do not run full Android/Harmony scans on every USB poll.
        if self.status.service == Service::Running && self.status.problem == 0 && !usb_ok(d) {
            self.retries = self.retries.saturating_add(1);
            if matches!(self.retries, 2 | 5 | 10) {
                return Next::Refresh;
            }
        }
        Next::Wait
    }
}

impl XPin {
    fn apple_busy(&self) -> bool {
        self.work
            .iter()
            .any(|desk| desk.devices.iter().any(|s| s.state.active() || s.pending()))
    }

    pub(super) fn watch_apple(&self, cx: &mut Context<Self>) {
        cx.spawn(async move |weak, cx| {
            loop {
                let status = cx.background_spawn(async { apple::inspect() }).await;
                if weak
                    .update(cx, |app, cx| app.apple_tick(status, cx))
                    .is_err()
                {
                    break;
                }
                cx.background_executor().timer(Duration::from_secs(2)).await;
            }
        })
        .detach();
    }

    fn apple_tick(&mut self, status: Status, cx: &mut Context<Self>) {
        let changed = self.apple.observe(status);
        if changed {
            cx.notify();
            return;
        }
        // Never invalidate a route confirmation or interrupt a recording.
        if self.hardware.scanning != 0
            || self.hardware.menu_busy
            || self.apple_busy()
            || self.hardware.bridge.is_none()
            || !self.hardware.error.is_empty()
            || !matches!(
                self.overlay,
                None | Some(Overlay::Diagnostics | Overlay::AppleSetup)
            )
            || self.importing
            || self.exporting
            || self.desk().page != Page::Devices && self.overlay.is_none()
        {
            return;
        }
        match self.apple.next(&self.hardware.discovery) {
            Next::Wait => return,
            Next::Refresh => {
                if let Err(error) = self.hardware.scan() {
                    self.hardware.error = error.to_string();
                }
            }
            Next::Prompt => {
                self.hardware.close_menu();
                self.overlay = Some(Overlay::AppleSetup);
            }
        }
        cx.notify();
    }

    pub(super) fn setup_apple(&mut self, action: Action, status: Status) -> Result<()> {
        ensure!(
            !self.demo
                && matches!(self.overlay, Some(Overlay::AppleSetup))
                && !self.apple_busy()
                && self.hardware.scanning == 0
                && self.hardware.error.is_empty()
                && self.apple.status == status
                && self.apple.action(&self.hardware.discovery) == Some(action),
            "连接状态已变化，请重新检测。"
        );
        self.hardware.menu_message.clear();
        self.apple.start(action, status)
    }

    pub(super) fn apple_row(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let t = self.theme();
        let h = &self.hardware;
        let d = &h.discovery;
        let count = d.phones.iter().filter(|p| p.platform == "iOS").count();
        let (label, color) = if self.apple.working.is_some() {
            ("设置中".into(), t.blue)
        } else if h.scanning != 0 || !h.error.is_empty() {
            (
                if h.scanning != 0 {
                    "检查中"
                } else {
                    "未完成检查"
                }
                .into(),
                t.muted,
            )
        } else if let Some(action) = self.apple.action(d) {
            (
                match action {
                    Action::Install => "缺少组件",
                    Action::Start => "服务未启动",
                    _ => "驱动异常",
                }
                .into(),
                t.amber,
            )
        } else if self.apple.status.problem != 0 && !usb_ok(d) {
            (
                match self.apple.status.problem {
                    14 => "需要重启",
                    22 => "设备已禁用",
                    _ => "驱动异常",
                }
                .into(),
                t.amber,
            )
        } else if count > 0 {
            (format!("已连接 {count} 台"), t.green)
        } else if d.apple {
            ("可用 · 未连接".into(), t.blue)
        } else if d.failed.iter().any(|p| p == "iOS") {
            ("连接异常".into(), t.amber)
        } else {
            ("缺少工具".into(), t.amber)
        };
        hit(
            row()
                .h(px(32.))
                .rounded(px(7.))
                .gap(px(4.))
                .child(text("iOS  ·  iPhone / iPad", 13., t.text))
                .child(icon("right", 14., t.muted))
                .child(space())
                .child(chip(label, color)),
            Act::View(Overlay::AppleSetup),
            cx,
        )
        .hover(move |s| s.bg(t.accent.opacity(0.07)))
    }

    pub(super) fn apple_panel(&self, cx: &mut Context<Self>) -> Div {
        let t = self.theme();
        let h = &self.hardware;
        let d = &h.discovery;
        let state = self.apple.status;
        let action = self.apple.action(d);
        let connected = usb_ok(d);
        if cfg!(target_os = "macos") {
            let count = |wifi: bool| {
                d.phones
                    .iter()
                    .filter(|p| p.platform == "iOS" && if wifi { p.wifi } else { p.usb })
                    .count()
            };
            let hint=d.notices.iter().find_map(|s|s.strip_prefix("iOS · ")).unwrap_or("请解锁 iPhone 或 iPad 并在 Finder 中确认信任。无线连接还需开启通过 Wi-Fi 显示此设备。");
            return group()
                .child(setting(
                    t,
                    "iOS 原生采集",
                    if h.scanning != 0 {
                        "正在查找"
                    } else if d.apple {
                        "通道可用"
                    } else {
                        "通道不可用"
                    },
                ))
                .child(setting(t, "USB", format!("已连接 {} 台", count(false))))
                .child(setting(t, "Wi-Fi", format!("已连接 {} 台", count(true))))
                .child(rule(t.line))
                .child(help(t, hint.to_owned()))
                .child(
                    row()
                        .justify_end()
                        .gap(px(8.))
                        .child(btn(
                            t,
                            Act::View(Overlay::Diagnostics),
                            "",
                            "连接诊断",
                            Neutral,
                            cx,
                        ))
                        .child(btn(t, Act::Scan, "refresh", "重新查找", Primary, cx)),
                );
        }
        let service = match state.service {
            Service::Unknown => "待确认",
            Service::Missing => "未安装",
            Service::Stopped => "未启动",
            Service::Pending => "正在切换状态",
            Service::Running => "正在运行",
        };
        let driver = match (state.usb, state.problem) {
            (None, _) => "待确认".into(),
            (Some(0), _) => "接入后检测".into(),
            (_, 0) => "未发现异常".into(),
            (_, 28 | 18) => format!("需要安装（代码 {}）", state.problem),
            (_, n) => format!("设备异常（代码 {n}）"),
        };
        let (title, color) = if connected {
            ("已通过 USB 连接", t.green)
        } else if state.attached() {
            ("检测到 USB 设备", t.blue)
        } else if state.usb.is_none() {
            ("正在确认连接状态", t.muted)
        } else {
            ("未接入 USB 设备", t.muted)
        };
        let provider = match d.apple_provider.as_str() {
            "xpin-ios" => "iOS 原生采集",
            _ => "iOS",
        };
        let mut body = group()
            .child(
                row()
                    .gap(px(8.))
                    .child(icon("phone", 20., color))
                    .child(strong(title, 14., color)),
            )
            .child(setting(t, "Apple 移动设备服务", service))
            .child(setting(t, "USB 驱动", driver))
            .child(setting(
                t,
                provider,
                if h.scanning != 0 {
                    "正在查找"
                } else if d.apple {
                    "通道可用"
                } else {
                    "通道不可用"
                },
            ))
            .child(rule(t.line));
        let mut buttons = row().mt(px(8.)).gap(px(8.)).justify_end();
        if let Some(work) = self.apple.working {
            let message = match work {
                Action::Install => "正在通过 Microsoft Store 安装「Apple 设备」…",
                Action::Start => "正在启动 Apple 移动设备服务…",
                Action::Driver => "正在安装 Apple USB 驱动，请保持设备连接…",
                Action::WindowsUpdate => "正在打开 Windows 更新…",
            };
            return body
                .child(help(t, message))
                .child(help(t, "可以关闭此窗口。完成后 XPin 会自动重新查找设备。"))
                .child(buttons.child(btn(t, Act::Dismiss, "", "后台继续", Neutral, cx)));
        }
        let message = match &self.apple.feedback {
            Some(Err(msg)) => Some(msg.as_str()),
            Some(Ok(Outcome::Cancelled)) => Some("已取消系统授权。"),
            Some(Ok(Outcome::Reboot)) => Some("驱动已安装，请保存工作并重启 Windows。"),
            Some(Ok(Outcome::Store)) => {
                Some("请在 Microsoft Store 确认获取「Apple 设备」。安装完成后会自动重新查找。")
            }
            Some(Ok(Outcome::Update)) => {
                Some("请在 Windows 更新的可选更新中选择 Apple USB 驱动。完成后会自动重新查找。")
            }
            Some(Ok(Outcome::Changed)) => Some("设备状态有变化，已跳过本次操作。"),
            Some(Ok(Outcome::Verify)) if !connected => {
                Some("Windows 已处理请求。若仍未识别，请重新插拔设备并确认信任。")
            }
            _ => None,
        };
        if let Some(msg) = message {
            body = body.child(help(t, msg).text_color(t.accent));
        }
        if matches!(self.apple.feedback, Some(Ok(Outcome::Reboot))) {
            return body.child(buttons.child(btn(t, Act::Dismiss, "", "知道了", Primary, cx)));
        } else if h.scanning != 0 {
            body = body.child(help(t, "正在查找设备，完成后会更新连接状态。"));
        } else if !h.error.is_empty() {
            body = body.child(help(t, h.error.clone()));
        } else if self.apple_busy() && action.is_some() {
            body = body.child(help(t, "请先结束当前测试，再调整设备连接。"));
        } else if let Some(fix) = action {
            let (label, detail) = match fix {
                Action::Install => (
                    "自动安装",
                    "从 Microsoft Store 安装「Apple 设备」及配套组件。需要联网，如有条款或登录提示，请在商店确认。",
                ),
                Action::Start => (
                    "启动服务",
                    "Apple 移动设备服务已安装。允许 Windows 启动服务后，XPin 会自动重新查找设备。",
                ),
                Action::Driver => (
                    "安装驱动",
                    "使用 Windows 驱动库中匹配的 Apple USB 驱动，可能需要管理员确认。找不到驱动时会打开 Windows 更新。",
                ),
                Action::WindowsUpdate => (
                    "Windows 更新",
                    "Windows 报告了设备错误。请检查数据线和 USB 接口，并查看可选的 Apple 驱动更新。",
                ),
            };
            let external = matches!(
                self.apple.feedback,
                Some(Ok(Outcome::Store | Outcome::Update))
            );
            if !external {
                body = body.child(help(t, detail));
            }
            buttons = buttons
                .child(btn(t, Act::Dismiss, "", "稍后", Neutral, cx))
                .child(btn(
                    t,
                    Act::Device(DeviceAct::Apple(fix, state)),
                    "",
                    if external { "重试" } else { label },
                    Primary,
                    cx,
                ));
            return body.child(buttons);
        } else {
            let detail = if connected {
                "连接正常，无需重新安装。性能采集还需要开发者模式和开发者映像。"
            } else {
                match state.problem {
                    14 => "驱动更改需要重启 Windows 才能生效。",
                    22 => "设备已禁用。请在设备管理器中启用 Apple USB 设备。",
                    _ => d.notices.iter().find_map(|s| s.strip_prefix("iOS · "))
                        .unwrap_or("用数据线连接 iPhone 或 iPad，解锁并信任这台电脑。已安装的 Apple 组件可以直接使用。"),
                }
            };
            body = body.child(
                div()
                    .max_h(px(104.))
                    .id("ios-help")
                    .overflow_y_scroll()
                    .child(help(t, detail.to_owned())),
            );
        }
        body.child(
            buttons
                .child(btn(
                    t,
                    Act::View(Overlay::Diagnostics),
                    "",
                    "连接诊断",
                    Neutral,
                    cx,
                ))
                .child(btn(t, Act::Scan, "refresh", "重新查找", Primary, cx)),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{Action, AppleSetup, Discovery, Next, Outcome, Service, Status, mpsc};

    fn unavailable() -> Discovery {
        Discovery {
            failed: vec!["iOS".into()],
            ..Default::default()
        }
    }

    #[test]
    fn only_prompt_on_attachment_and_once_per_connection() {
        let mut a = AppleSetup::default();
        let absent = Status {
            service: Service::Missing,
            usb: Some(0),
            problem: 0,
        };
        let attached = Status {
            usb: Some(1),
            ..absent
        };
        let d = unavailable();
        a.observe(absent);
        assert_eq!(a.next(&d), Next::Wait);
        assert_eq!(a.action(&d), Some(Action::Install)); // manual diagnostics
        for _ in 0..2 {
            a.observe(attached);
            assert_eq!(a.next(&d), Next::Refresh);
            assert_eq!(a.next(&d), Next::Prompt);
            for _ in 0..5 {
                assert!(!a.observe(attached));
                assert_eq!(a.next(&d), Next::Wait);
            }
            a.observe(absent);
            assert_eq!(a.next(&d), Next::Refresh);
            assert_eq!(a.next(&d), Next::Wait);
        }
    }

    #[test]
    fn store_completion_refreshes_devices_and_does_not_install_twice() {
        let mut a = AppleSetup::default();
        let missing = Status {
            service: Service::Missing,
            usb: Some(1),
            problem: 28,
        };
        let d = unavailable();
        a.observe(missing);
        assert_eq!(a.next(&d), Next::Prompt);
        let (tx, rx) = mpsc::channel();
        a.result = Some(rx);
        a.working = Some(Action::Install);
        assert!(a.start(Action::Install, missing).is_err());
        assert_eq!(a.next(&d), Next::Wait);
        tx.send(Ok(Outcome::Store)).unwrap();
        assert!(a.observe(missing));
        assert!(a.working.is_none());
        assert_eq!(a.next(&d), Next::Wait);
        let installed = Status {
            service: Service::Running,
            usb: Some(2),
            problem: 0,
        };
        a.observe(installed);
        assert!(a.feedback.is_none());
        assert_eq!(a.next(&d), Next::Refresh);
        let d = Discovery {
            apple: true,
            ..Default::default()
        };
        assert_eq!(a.action(&d), None);
        assert_eq!((0..50).filter(|_| a.next(&d) == Next::Refresh).count(), 3);
        assert_eq!(a.next(&d), Next::Wait);
    }

    #[test]
    fn cancellation_and_missing_bridge_never_start_an_install() {
        let mut a = AppleSetup::default();
        let status = Status {
            service: Service::Stopped,
            usb: Some(1),
            problem: 0,
        };
        a.observe(status);
        assert_eq!(a.next(&Discovery::default()), Next::Wait);
        let d = unavailable();
        assert_eq!(a.next(&d), Next::Prompt);
        assert_eq!(a.action(&d), Some(Action::Start));
        let (tx, rx) = mpsc::channel();
        a.working = Some(Action::Start);
        a.result = Some(rx);
        tx.send(Ok(Outcome::Cancelled)).unwrap();
        assert!(a.observe(status));
        assert_eq!(a.next(&d), Next::Wait);
        assert_eq!(a.action(&d), Some(Action::Start));
        assert_eq!(a.feedback, Some(Ok(Outcome::Cancelled)));
    }
}
