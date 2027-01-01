//! GPUI commands for the live workspaces. The demo actions are never dispatched
//! for a real phone, even if a tool is missing or the child process has exited.
use crate::{
    Act, Overlay, XPin,
    capture::{Effect, device_request, set_target},
    data::Mode,
    files,
    model::{Page, Source, State},
};
use anyhow::{Context as _, Result, bail, ensure};
use gpui::{AppContext, Context, ScrollHandle, Window};
use std::time::Duration;
use xpin_device::Request;

#[derive(Clone, Copy, Debug)]
pub enum DeviceAct {
    Platform(bool),
    PairMode(bool),
    Connect,
    Pick(usize, usize),
    ManualApp(usize),
    Foreground(usize),
    Bind(usize, Option<usize>),
    Recorder(usize),
    Camera(bool),
    EndCamera,
    PrepareImage(usize),
    Apple(xpin_device::apple::Action, xpin_device::apple::Status),
    OpenFolder,
    OpenTools,
}

impl XPin {
    pub fn start_hardware(&mut self, cx: &mut Context<Self>) {
        if let Err(e) = self.hardware.scan() {
            self.hardware.error = e.to_string();
        }
        if cfg!(windows) {
            self.watch_apple(cx);
        }
        cx.spawn(async move |weak, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(100))
                    .await;
                if weak.update(cx, |app, cx| app.read_hardware(cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
        if let Some(dir) = files::sessions_dir() {
            cx.spawn(async move |weak, cx| {
                let records = cx
                    .background_spawn(async move { files::recent(&dir) })
                    .await;
                let _ = weak.update(cx, |app, cx| {
                    for s in records.into_iter().rev() {
                        let d = &mut app.work[usize::from(s.mode == Mode::Charge)];
                        if d.records.iter().chain(&d.devices).any(|r| r.path == s.path) {
                            continue;
                        }
                        d.add_record(s);
                        if d.page != Page::Records {
                            d.record = d.records.len() - 1;
                        }
                    }
                    cx.notify();
                });
            })
            .detach();
        }
    }

    fn read_hardware(&mut self, cx: &mut Context<Self>) {
        for _ in 0..128 {
            let Some(bridge) = &self.hardware.bridge else {
                break;
            };
            let event = match bridge.poll() {
                Ok(Some(e)) => e,
                Ok(None) => break,
                Err(e) => {
                    self.hardware.offline(&mut self.work, e.to_string());
                    self.notice(e.to_string(), cx);
                    break;
                }
            };
            match self.hardware.apply(event, &mut self.work) {
                Ok(Effect::Confirm(i)) => self.overlay = Some(Overlay::Wifi(i)),
                Ok(Effect::Close(msg)) => {
                    self.overlay = None;
                    self.hardware.close_menu();
                    self.notice(msg, cx);
                }
                Ok(Effect::Notice(msg)) => self.notice(msg, cx),
                Ok(Effect::None) => {}
                Err(e) => {
                    self.hardware.menu_message = e.to_string();
                    self.notice(e.to_string(), cx);
                }
            }
            self.scrolls
                .columns
                .resize_with(self.work[0].devices.len(), ScrollHandle::new);
            cx.notify();
        }
    }

    fn open_device_menu(
        &mut self,
        menu: Overlay,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<bool> {
        let query = match menu {
            Overlay::Manual
            | Overlay::Diagnostics
            | Overlay::AppleSetup
            | Overlay::AppleImage(_)
            | Overlay::Wifi(_)
            | Overlay::Reset(_)
            | Overlay::Thermal(_) => None,
            Overlay::Apps(i) => Some((i, "apps")),
            Overlay::Graphics(Source::Device(i)) => Some((i, "graphics")),
            Overlay::Layer(i) => Some((i, "layers")),
            Overlay::Meter(i) => Some((i, "meters")),
            _ => return Ok(false),
        };
        self.hardware.close_menu();
        self.overlay = Some(menu);
        if matches!(menu, Overlay::AppleSetup) {
            self.apple.prompted = self.apple.status.attached();
        }
        if matches!(menu, Overlay::Apps(_) | Overlay::Manual) {
            self.clear_query(window, cx);
            self.hardware.pair = false;
        }
        if let Some((i, op)) = query {
            let s = &self.desk().devices[i];
            if op != "graphics" {
                ensure!(
                    !s.state.active() && !s.pending(),
                    "请先结束当前测试再更改采集设置"
                );
            }
            if matches!(op, "layers" | "graphics") {
                ensure!(!s.package.is_empty(), "请先选择测试应用");
            }
            self.hardware.query(device_request(s, op)?)?;
        }
        Ok(true)
    }

    fn act_on_device(
        &mut self,
        action: DeviceAct,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let value = self.search.read(cx).text.trim().to_owned();
        let idx = self.index;
        match action {
            DeviceAct::PrepareImage(i) => {
                ensure!(
                    matches!(self.overlay,Some(Overlay::AppleImage(at)) if at==i),
                    "请先确认要准备映像的设备"
                );
                let s = self.work[idx].devices.get(i).context("请重新选择设备")?;
                ensure!(
                    s.connected && s.platform == "iOS",
                    "请先连接 iPhone 或 iPad"
                );
                ensure!(
                    !self.work.iter().flat_map(|w| &w.devices).any(|other| other
                        .probe
                        .as_ref()
                        .zip(s.probe.as_ref())
                        .is_some_and(|(a, b)| a.key == b.key)
                        && (other.state.active() || other.pending())),
                    "请先结束这台设备上的测试"
                );
                self.hardware.query(device_request(s, "prepare_ios")?)?;
                return Ok(());
            }
            DeviceAct::Apple(action, status) => {
                self.setup_apple(action, status)?;
                return Ok(());
            }
            DeviceAct::Platform(harmony) => {
                self.hardware.harmony = harmony;
                self.hardware.pair = false;
                self.hardware.menu_message.clear();
                self.clear_query(window, cx);
                return Ok(());
            }
            DeviceAct::PairMode(pair) => {
                self.hardware.pair = pair;
                self.hardware.menu_message.clear();
                self.clear_query(window, cx);
                return Ok(());
            }
            DeviceAct::Connect => {
                let mut parts = value.split_whitespace();
                let pair = self.hardware.pair;
                let mut r = Request::new(if pair { "pair" } else { "connect" });
                r.platform = if self.hardware.harmony {
                    "Harmony"
                } else {
                    "Android"
                };
                r.address = parts.next().context("请填写 IPv4 地址和端口")?.into();
                if pair {
                    r.code = parts
                        .next()
                        .context("请在配对端口后输入空格和六位配对码")?
                        .into();
                }
                ensure!(parts.next().is_none(), "请检查地址和端口格式");
                self.hardware.query(r)?;
                self.clear_query(window, cx);
                return Ok(());
            }
            DeviceAct::Foreground(i) => {
                self.hardware
                    .query(device_request(&self.work[idx].devices[i], "foreground")?)?;
                return Ok(());
            }
            DeviceAct::Pick(i, n) => {
                let id = self.hardware.choices.get(n).context("请刷新应用列表")?;
                set_target(&mut self.work[idx].devices[i], id)?;
            }
            DeviceAct::ManualApp(i) => set_target(&mut self.work[idx].devices[i], &value)?,
            DeviceAct::Bind(i, n) => {
                let meter = n
                    .map(|j| self.hardware.meters.get(j).context("请刷新功率计列表"))
                    .transpose()?;
                if let Some(m) = meter {
                    ensure!(
                        !self.work[idx]
                            .devices
                            .iter()
                            .enumerate()
                            .any(|(j, s)| j != i
                                && s.probe.as_ref().is_some_and(|p| p.meter == m.key)),
                        "此功率计已绑定另一台手机"
                    );
                }
                let s = &mut self.work[idx].devices[i];
                ensure!(!s.state.active() && !s.pending(), "请先结束测试再切换仪表");
                let p = s.probe.as_mut().unwrap();
                p.meter = meter.map(|m| m.key.clone()).unwrap_or_default();
                p.meter_name = meter.map(|m| m.name.clone()).unwrap_or_default();
                s.meter = meter.is_some();
                s.level_chart = !s.meter;
            }
            DeviceAct::Recorder(i) => {
                ensure!(self.hardware.discovery.recorder, "当前构建不含设备缓存组件");
                let s = &mut self.work[idx].devices[i];
                ensure!(!s.state.active() && !s.pending(), "请先结束采集");
                let p = s.probe.as_mut().unwrap();
                p.recorder = !p.recorder;
                return Ok(());
            }
            DeviceAct::Camera(save) => {
                self.hardware.query(Request {
                    save,
                    ..Request::new("thermal")
                })?;
                return Ok(());
            }
            DeviceAct::EndCamera => {
                self.hardware.close_menu();
                return Ok(());
            }
            DeviceAct::OpenFolder => {
                if let Some(path) = files::sessions_dir() {
                    std::fs::create_dir_all(&path)?;
                    cx.reveal_path(&path);
                }
                return Ok(());
            }
            DeviceAct::OpenTools => {
                let path = std::env::current_exe()?.with_file_name("tools");
                std::fs::create_dir_all(&path)?;
                cx.reveal_path(&path);
                return Ok(());
            }
        }
        self.clear_query(window, cx);
        self.hardware.close_menu();
        self.overlay = None;
        Ok(())
    }

    pub fn device_action(
        &mut self,
        action: Act,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<bool> {
        let idx = self.index;
        match action {
            Act::View(menu) => return self.open_device_menu(menu, window, cx),
            Act::Dismiss => {
                if matches!(self.overlay, Some(Overlay::Manual | Overlay::Apps(_))) {
                    self.clear_query(window, cx);
                }
                self.hardware.close_menu();
                return Ok(false);
            }
            Act::Device(a) => self.act_on_device(a, window, cx)?,
            Act::Scan | Act::Connect(_) => {
                if !matches!(
                    self.overlay,
                    Some(Overlay::Diagnostics | Overlay::AppleSetup)
                ) {
                    self.overlay = None;
                    self.hardware.close_menu();
                }
                if let Err(e) = self.hardware.scan() {
                    self.hardware.error = e.to_string();
                    return Err(e);
                }
            }
            Act::Wireless(i) => {
                let s = &self.work[idx].devices[i];
                ensure!(
                    !self.work.iter().any(|d| d
                        .devices
                        .get(i)
                        .is_some_and(|s| s.state.active() || s.pending())),
                    "请先结束此设备上的性能和充电测试"
                );
                let mut r = device_request(s, if s.wireless { "usb" } else { "wifi" })?;
                if let Some((_, consent)) = self.hardware.confirmation.take() {
                    r.confirmation = consent;
                }
                self.hardware.query(r)?;
            }
            Act::App(i, _) => {
                let s = &self.work[idx].devices[i];
                ensure!(!s.state.active() && !s.pending(), "请先停止当前采集");
                if s.platform == "iOS" {
                    return self.open_device_menu(Overlay::Apps(i), window, cx);
                }
                self.hardware.close_menu();
                self.overlay = Some(Overlay::Apps(i));
                self.clear_query(window, cx);
                self.hardware
                    .query(device_request(&self.work[idx].devices[i], "foreground")?)?;
            }
            Act::Layer(i, n) => {
                let s = &mut self.work[idx].devices[i];
                ensure!(
                    !s.state.active() && !s.pending(),
                    "请先结束采集，再切换图层"
                );
                s.probe.as_mut().unwrap().layer = if n == 0 {
                    String::new()
                } else {
                    self.hardware
                        .choices
                        .get(n - 1)
                        .context("图层列表已变化")?
                        .clone()
                };
                self.hardware.close_menu();
                self.overlay = None;
            }
            Act::Run(i) | Act::Stop(i) => {
                let s = &mut self.work[idx].devices[i];
                let op = if matches!(action, Act::Stop(_)) {
                    "stop"
                } else {
                    match s.state {
                        State::Running => "pause",
                        State::Paused => "resume",
                        _ => "start",
                    }
                };
                self.hardware.control(s, op)?;
            }
            Act::Reset(Source::Device(i)) => {
                let s = &mut self.work[idx].devices[i];
                ensure!(!s.state.active() && !s.pending(), "请先结束当前测试");
                s.reset();
                self.overlay = None;
            }
            Act::ResetCharge => {
                ensure!(
                    !self.work[1]
                        .devices
                        .iter()
                        .any(|s| s.state.active() || s.pending()),
                    "请先结束所有充电测试"
                );
                for s in &mut self.work[1].devices {
                    s.reset();
                }
                self.overlay = None;
            }
            Act::ToggleCharge | Act::FinishCharge => {
                let d = &mut self.work[1];
                let stop = matches!(action, Act::FinishCharge);
                let pause = d.live() > 0;
                let resume = d.devices.iter().any(|s| s.state == State::Paused);
                ensure!(
                    !d.devices.iter().any(|s| s.pending()),
                    "正在处理上一条采集指令"
                );
                for s in &mut d.devices {
                    let op = if stop && s.state.active() {
                        "stop"
                    } else if !stop && pause && s.state == State::Running {
                        "pause"
                    } else if !stop && !pause && s.state == State::Paused {
                        "resume"
                    } else if !stop && !pause && !resume && s.connected {
                        "start"
                    } else {
                        continue;
                    };
                    self.hardware.control(s, op)?;
                }
            }
            Act::Meter(i) => return self.open_device_menu(Overlay::Meter(i), window, cx),
            Act::Reset(_) => bail!("历史记录无法重置"),
            Act::Import | Act::ChangeMode(_) | Act::Page(_) | Act::Select(_) => {
                self.hardware.close_menu();
                return Ok(false);
            }
            _ => return Ok(false),
        }
        Ok(true)
    }
}
