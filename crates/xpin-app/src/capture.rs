//! Route by product, opaque phone key and run ID. Switching the visible tab
//! must never redirect an in-flight sample or a late command reply.
use crate::{
    data::Mode,
    files,
    model::{Desk, Probe, Session, State},
};
use anyhow::{Context, Result, bail, ensure};
use chrono::{Local, TimeZone};
use serde_json::Value;
use std::{collections::HashSet, path::PathBuf};
use xpin_device::{Bridge, Discovery, Event, Meter, Request};

#[derive(Default)]
pub struct Hardware {
    pub bridge: Option<Bridge>,
    pub discovery: Discovery,
    pub scanning: u64,
    pub error: String,
    pub menu_request: u64,
    pub preparing: Option<(u64, String)>,
    pub menu_busy: bool,
    pub menu_message: String,
    pub choices: Vec<String>,
    pub meters: Vec<Meter>,
    pub confirmation: Option<(String, String)>,
    pub thermal: Option<Thermal>,
    pub pair: bool,
    pub harmony: bool,
    pub auto_start: HashSet<u64>,
}

#[derive(Default)]
pub struct Thermal {
    pub id: u64,
    pub folder: String,
    pub frame: Option<Value>,
}

#[derive(Debug, PartialEq)]
pub enum Effect {
    None,
    Notice(String),
    Close(String),
    Confirm(usize),
}

pub fn device_request(s: &Session, op: &'static str) -> Result<Request> {
    let p = s.probe.as_ref().context("请先查找设备")?;
    Ok(Request {
        mode: if s.mode == Mode::Perf {
            "perf"
        } else {
            "charge"
        },
        key: p.key.clone(),
        wireless: s.wireless,
        run: p.run,
        target: s.package.clone(),
        layer: p.layer.clone(),
        meter: p.meter.clone(),
        recorder: p.recorder,
        ..Request::new(op)
    })
}

pub fn set_target(s: &mut Session, target: &str) -> Result<()> {
    ensure!(!s.state.active() && !s.pending(), "请先停止采集再切换应用");
    ensure!(
        !target.is_empty()
            && (s.platform != "iOS"
                || (target.as_bytes()[0].is_ascii_alphanumeric() && !target.contains('_')))
            && target.len() <= 255
            && target
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-')),
        "请输入有效的应用包名或 Bundle ID"
    );
    if target != s.package {
        s.reset();
        s.package = target.into();
        s.app = target.rsplit('.').next().unwrap_or(target).into();
        if let Some(p) = &mut s.probe {
            p.layer.clear();
        }
    }
    Ok(())
}

impl Hardware {
    fn send(&mut self, r: Request) -> Result<u64> {
        self.bridge
            .as_mut()
            .context("采集进程不可用，请重新查找设备")?
            .send(r)
    }

    pub fn scan(&mut self) -> Result<()> {
        if self.scanning != 0 {
            return Ok(());
        }
        if self.bridge.is_none() {
            self.bridge = Some(Bridge::start()?);
        }
        self.error.clear();
        self.scanning = self.send(Request::new("scan"))?;
        Ok(())
    }

    pub fn close_menu(&mut self) {
        if self.thermal.take().is_some() {
            let _ = self.send(Request::new("thermal_stop"));
        }
        self.menu_request = 0;
        self.menu_busy = false;
        self.menu_message.clear();
        self.choices.clear();
        self.meters.clear();
        self.confirmation = None;
    }

    pub fn query(&mut self, r: Request) -> Result<()> {
        ensure!(!self.menu_busy, "请等待当前查询完成");
        let op = r.op;
        let preparation = if op == "prepare_ios" {
            ensure!(self.preparing.is_none(), "开发者映像正在准备中");
            Some(r.key.clone())
        } else {
            None
        };
        let id = self.send(r)?;
        if let Some(key) = preparation {
            self.preparing = Some((id, key));
        }
        if op == "connect" {
            self.scanning = id;
        }
        if op == "thermal" {
            self.thermal = Some(Thermal {
                id,
                ..Default::default()
            });
        }
        self.menu_request = id;
        self.menu_message.clear();
        self.menu_busy = true;
        Ok(())
    }

    pub fn control(&mut self, s: &mut Session, op: &'static str) -> Result<()> {
        ensure!(!s.pending(), "正在处理上一条采集指令");
        if matches!(op, "start" | "foreground") {
            ensure!(
                !self
                    .preparing
                    .as_ref()
                    .is_some_and(|(_, key)| s.probe.as_ref().is_some_and(|p| &p.key == key)),
                "请等待开发者映像准备完成"
            );
            ensure!(s.connected, "设备未连接，请重新查找");
            ensure!(!s.state.active(), "本设备已在采集中");
        }
        let op = if op == "start" && s.mode == Mode::Perf && s.package.is_empty() {
            ensure!(s.platform != "iOS", "请先选择目标应用或填写应用标识");
            "foreground"
        } else {
            op
        };
        let id = self.send(device_request(s, op)?)?;
        if op == "foreground" {
            self.auto_start.insert(id);
        }
        s.probe.as_mut().unwrap().pending = id;
        Ok(())
    }

    pub fn offline(&mut self, work: &mut [Desk; 2], reason: String) {
        self.bridge = None;
        self.preparing = None;
        self.close_menu();
        self.error = reason.clone();
        self.menu_message = reason;
        self.auto_start.clear();
        self.scanning = 0;
        self.discovery = Discovery::default();
        for desk in work {
            for i in 0..desk.devices.len() {
                let s = &mut desk.devices[i];
                s.connected = false;
                if let Some(p) = &mut s.probe {
                    p.pending = 0;
                    p.run = 0;
                }
                desk.stop(i);
            }
        }
    }

    fn merge(&mut self, work: &mut [Desk; 2], data: Value) -> Result<()> {
        self.discovery = serde_json::from_value(data)?;
        for d in work {
            for s in &mut d.devices {
                s.connected = false;
            }
            for device in &self.discovery.phones {
                let idx = d
                    .devices
                    .iter()
                    .position(|s| s.probe.as_ref().is_some_and(|p| p.key == device.key))
                    .unwrap_or_else(|| {
                        let mut s = Session::blank(d.mode);
                        s.probe = Some(Probe {
                            key: device.key.clone(),
                            ..Default::default()
                        });
                        d.devices.push(s);
                        d.devices.len() - 1
                    });
                let s = &mut d.devices[idx];
                s.device = device.name.clone();
                s.platform = device.platform.clone();
                s.os = if s.platform == "Harmony" {
                    "HarmonyOS".into()
                } else {
                    s.platform.clone()
                };
                let p = s.probe.as_mut().unwrap();
                p.usb = device.usb;
                p.wifi = device.wifi;
                if !s.state.active() && p.pending == 0 {
                    let selected = self.discovery.preferred == p.key && p.wifi;
                    s.wireless = !p.usb || ((s.wireless || selected) && p.wifi);
                    if selected {
                        d.device = idx;
                        s.visible = true;
                    }
                }
                s.connected = if s.wireless { p.wifi } else { p.usb };
            }
            if !d
                .devices
                .get(d.device)
                .is_some_and(|s| s.connected || s.state.active() || s.pending())
            {
                d.device = d
                    .devices
                    .iter()
                    .position(|s| s.connected)
                    .unwrap_or(d.device);
            }
            if d.devices
                .iter()
                .filter(|s| s.visible && s.connected)
                .count()
                < 2
            {
                d.board = false;
            }
        }
        Ok(())
    }

    pub fn apply(&mut self, e: Event, work: &mut [Desk; 2]) -> Result<Effect> {
        if self.preparing.as_ref().is_some_and(|(id, _)| *id == e.id) {
            self.preparing = None;
        }
        let in_menu = e.id != 0 && self.menu_request == e.id;
        if in_menu {
            self.menu_busy = false;
        }
        if e.id == self.scanning {
            self.scanning = 0;
        }
        if e.kind == "devices" {
            self.merge(work, e.data)?;
            self.error.clear();
            return Ok(if e.op == "connect" && in_menu {
                Effect::Close(e.message)
            } else if !e.message.is_empty() {
                Effect::Notice(e.message)
            } else {
                Effect::None
            });
        }
        if e.kind == "error" {
            self.auto_start.remove(&e.id);
            if e.op == "scan" {
                self.error = e.message.clone();
            }
            for s in work.iter_mut().flat_map(|d| d.devices.iter_mut()) {
                if let Some(p) = &mut s.probe
                    && p.pending == e.id
                {
                    p.pending = 0;
                    s.status = e.message.clone();
                }
            }
            if in_menu {
                self.menu_message = e.message;
                return Ok(Effect::None);
            }
            return Ok(Effect::Notice(e.message));
        }
        if e.kind.starts_with("thermal_") {
            if let Some(stream) = &mut self.thermal
                && stream.id == e.id
            {
                match e.kind.as_str() {
                    "thermal_started" => {
                        stream.folder = e.data["folder"].as_str().unwrap_or("").to_owned()
                    }
                    "thermal_frame" => stream.frame = Some(e.data),
                    "thermal_failed" => {
                        self.thermal = None;
                        self.menu_message = e.message;
                    }
                    _ => {}
                }
            }
            return Ok(Effect::None);
        }
        if e.kind == "ios_ready" {
            // An earlier scan may still report a missing image. Refresh only
            // when no other run or wireless confirmation would be disturbed.
            if self.bridge.is_some()
                && self.confirmation.is_none()
                && !self.menu_busy
                && self
                    .discovery
                    .notices
                    .iter()
                    .any(|n| n.starts_with("iOS · "))
                && !work
                    .iter()
                    .flat_map(|desk| &desk.devices)
                    .any(|s| s.state.active() || s.pending())
                && let Err(error) = self.scan()
            {
                self.error = error.to_string();
            }
            return Ok(if in_menu {
                Effect::Close(e.message)
            } else {
                Effect::Notice(e.message)
            });
        }
        if e.kind == "paired" {
            if in_menu {
                self.pair = false;
                self.menu_message = e.message;
            }
            return Ok(Effect::None);
        }
        if e.kind == "meters" {
            if in_menu {
                self.meters = serde_json::from_value(e.data)?;
            }
            return Ok(Effect::None);
        }
        if e.kind == "route" {
            let wireless = e.data["wireless"].as_bool().context("缺少连接方式")?;
            for s in work.iter_mut().flat_map(|d| d.devices.iter_mut()) {
                if let Some(p) = &mut s.probe
                    && p.key == e.key
                {
                    s.wireless = wireless;
                    s.connected = true;
                    if wireless {
                        p.wifi = true;
                    } else {
                        p.usb = true;
                    }
                }
            }
            let msg = if wireless {
                "已核实设备身份，切换到 Wi-Fi"
            } else {
                "已切换到 USB"
            }
            .into();
            return Ok(if in_menu {
                Effect::Close(msg)
            } else {
                Effect::Notice(msg)
            });
        }
        let d = match e.mode.as_str() {
            "perf" => &mut work[0],
            "charge" => &mut work[1],
            _ => bail!("采集事件缺少工作区"),
        };
        let Some(i) = d
            .devices
            .iter()
            .position(|s| s.probe.as_ref().is_some_and(|p| p.key == e.key))
        else {
            return Ok(Effect::None);
        };
        let s = &mut d.devices[i];
        let probe = s.probe.as_mut().unwrap();
        let requested = probe.pending == e.id;
        if requested {
            probe.pending = 0;
        }
        let current = probe.run != 0 && probe.run == e.id;
        match e.kind.as_str() {
            "confirm" if in_menu => {
                self.confirmation = Some((
                    e.data["address"].as_str().context("缺少无线地址")?.into(),
                    e.data["confirmation"]
                        .as_str()
                        .context("缺少确认信息")?
                        .into(),
                ));
                return Ok(Effect::Confirm(i));
            }
            "apps" | "layers" if in_menu => self.choices = serde_json::from_value(e.data)?,
            "graphics" if in_menu => {
                self.menu_message = e.data.as_str().unwrap_or("没有图形信息").to_owned()
            }
            "foreground" if in_menu || requested => {
                let target = e.data.as_str().context("未识别到应用")?;
                set_target(s, target)?;
                if self.auto_start.remove(&e.id) {
                    self.control(s, "start")?;
                }
                if in_menu {
                    return Ok(Effect::Close("已选择当前前台应用".into()));
                }
            }
            "started" if requested => {
                let file = e.data["file"].as_str().context("缺少记录路径")?;
                s.reset();
                s.path = Some(PathBuf::from(file));
                if let Some(ms) = e.data["started"].as_i64()
                    && let Some(t) = Local.timestamp_millis_opt(ms).single()
                {
                    s.stamp = t;
                }
                let p = s.probe.as_mut().unwrap();
                p.run = e.id;
                p.sequence = 0;
                p.last_seconds = 0.;
                s.state = State::Running;
                s.status = "等待设备返回第一条读数…".into();
            }
            "waiting" if current => s.status = e.message,
            "sample" if current && s.state == State::Running => {
                let (time, sample) =
                    files::parse_sample(&e.data, probe.sequence, probe.last_seconds, true)?;
                probe.sequence += 1;
                probe.last_seconds = time;
                s.status = sample.note.clone();
                s.line.append(sample);
                s.exported = false;
            }
            "paused" if requested => s.state = State::Paused,
            "resumed" if requested && probe.run == e.data["run"].as_u64().unwrap_or(0) => {
                s.state = State::Running;
                s.status = "已继续，等待新读数…".into();
            }
            "failed" if current => {
                probe.pending = 0;
                probe.run = 0;
                s.status = e.message.clone();
                d.stop(i);
                return Ok(Effect::Notice(e.message));
            }
            "stopped" if requested => {
                probe.run = 0;
                let has_data = !s.line.rows.is_empty();
                d.stop(i);
                return Ok(Effect::Notice(
                    if has_data {
                        "采集已停止，已保存至本地记录"
                    } else {
                        "未收到有效数据，未生成记录"
                    }
                    .into(),
                ));
            }
            _ => {} // An old menu or previous run can no longer affect the workspace.
        }
        Ok(Effect::None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::{
        fs,
        process::Command,
        time::{Duration, Instant},
    };

    fn desks() -> [Desk; 2] {
        [Desk::empty(Mode::Perf), Desk::empty(Mode::Charge)]
    }

    #[test]
    fn real_devices_never_tick_or_accept_stale_samples() {
        let mut hw = Hardware::default();
        let mut d = desks();
        let inventory = json!({"phones":[{"key":"key","name":"Test","platform":"Android","usb":true,"wifi":false}],
            "notices":[],"adb":true,"apple":false,"hdc":false,"recorder":false});
        hw.merge(&mut d, inventory.clone()).unwrap();
        hw.merge(&mut d, inventory).unwrap();
        assert_eq!(d[0].devices.len(), 1);
        let s = &mut d[0].devices[0];
        assert!(!s.is_demo() && s.package.is_empty() && s.line.rows.is_empty());
        s.probe.as_mut().unwrap().run = 8;
        s.state = State::Running;
        d[0].advance();
        let sample = |id| Event {
            id,
            key: "key".into(),
            mode: "perf".into(),
            op: "start".into(),
            kind: "sample".into(),
            message: String::new(),
            data: json!({"Seconds":0.7, "Fps":0.0}),
        };
        hw.apply(sample(7), &mut d).unwrap();
        assert!(d[0].devices[0].line.rows.is_empty());
        hw.apply(sample(8), &mut d).unwrap();
        let row = &d[0].devices[0].line.rows[0];
        assert_eq!((row.fps, row.low, row.time), (Some(0.), None, 0.));
        assert!(d[1].devices[0].line.rows.is_empty());
    }

    fn pump(
        hw: &mut Hardware,
        work: &mut [Desk; 2],
        until: impl Fn(&Hardware, &[Desk; 2]) -> bool,
    ) {
        let limit = Instant::now() + Duration::from_secs(20);
        while !until(hw, work) {
            assert!(Instant::now() < limit, "collector timed out");
            if let Some(e) = hw.bridge.as_ref().unwrap().poll().unwrap() {
                assert_ne!(e.kind, "error", "{} {}", e.op, e.message);
                assert_ne!(e.kind, "failed", "{}", e.message);
                hw.apply(e, work).unwrap();
            } else {
                std::thread::sleep(Duration::from_millis(20));
            }
        }
    }

    #[test]
    #[ignore = "run via platform/windows/tests/test.ps1 with isolated fixture tools"]
    fn ios_diagnostics() {
        let bin = PathBuf::from(std::env::var_os("XPIN_TEST_TOOLS").unwrap());
        let collector = std::env::var_os("XPIN_TEST_COLLECTOR").unwrap();
        for (case, hint, visible) in [
            ("empty", "", false),
            ("untrusted", "信任", false),
            ("replaced", "身份", false),
            ("offline", "Apple", false),
            ("old", "17.4", true),
            ("disabled", "开发者模式", true),
            ("no-image", "开发者映像", true),
        ] {
            let mut cmd = Command::new(&collector);
            cmd.env("XPIN_TOOLS", &bin)
                .env("XPIN_TEST_APPLE", case)
                .env_remove("XPIN_HDC")
                .env_remove("XPIN_ADB")
                .env("ADB_SERVER_SOCKET", "disabled-in-tests")
                .env_remove("XPIN_MOCK_WIFI_RUN");
            let mut hw = Hardware {
                bridge: Some(Bridge::spawn(cmd).unwrap()),
                ..Default::default()
            };
            let mut work = desks();
            hw.scan().unwrap();
            pump(&mut hw, &mut work, |h, _| h.scanning == 0);
            let d = &hw.discovery;
            assert!(d.hdc);
            assert_eq!(d.apple, case != "offline", "{case}");
            assert_eq!(d.failed.iter().any(|p| p == "iOS"), case == "offline");
            assert_eq!(
                d.phones.iter().any(|p| p.platform == "iOS"),
                visible,
                "{case}"
            );
            let notes: Vec<_> = d.notices.iter().filter(|s| s.starts_with("iOS")).collect();
            if hint.is_empty() {
                assert!(notes.is_empty());
            } else {
                assert!(notes.iter().any(|s| s.contains(hint)), "{case} {notes:?}");
                if visible {
                    assert_eq!(notes.len(), 1);
                }
            }
        }
    }

    #[test]
    #[ignore = "run via platform/windows/tests/test.ps1 with isolated fixture tools"]
    fn capture_roundtrip() {
        let bin = PathBuf::from(std::env::var_os("XPIN_TEST_TOOLS").unwrap());
        let collector = std::env::var_os("XPIN_TEST_COLLECTOR").unwrap();
        for tool in ["adb", "hdc", "xpin-ios"] {
            assert!(bin.join(format!("{tool}.exe")).is_file());
        }
        let path = bin
            .parent()
            .unwrap()
            .join(format!("recordings-{}", std::process::id()));
        // The Windows client checks the running ADB protocol version before
        // every call. Serve it on a private loopback port, independent of 5037.
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            use std::io::{Read, Write};
            for mut stream in listener.incoming().flatten() {
                let mut bytes = [0; 16];
                if stream.read_exact(&mut bytes).is_ok() && &bytes == b"000chost:version" {
                    let _ = stream.write_all(b"OKAY00040029");
                }
            }
        });
        let mut cmd = Command::new(collector);
        cmd.env("XPIN_TOOLS", &bin)
            .env("XPIN_DATA_DIR", &path)
            .env_remove("ADB_SERVER_SOCKET")
            .env_remove("XPIN_HDC")
            .env_remove("XPIN_ADB")
            .env_remove("XPIN_MOCK_WIFI_RUN")
            .env("ANDROID_ADB_SERVER_ADDRESS", "127.0.0.1")
            .env("ANDROID_ADB_SERVER_PORT", port.to_string());
        let mut hw = Hardware {
            bridge: Some(Bridge::spawn(cmd).unwrap()),
            ..Default::default()
        };
        let mut work = desks();
        hw.scan().unwrap();
        pump(&mut hw, &mut work, |h, _| h.scanning == 0);
        assert_eq!(work[0].connected(), 3, "{:?}", hw.discovery.notices);
        assert_eq!(hw.discovery.apple_provider, "xpin-ios");
        let apple = work[0].devices[2].probe.as_ref().unwrap();
        assert!(apple.usb && apple.wifi);
        // A verified manual connection should select Wi-Fi on both tabs
        // without creating a second row for the same hardware.
        hw.query(Request {
            platform: "Android",
            address: "192.168.1.2:5555".into(),
            ..Request::new("connect")
        })
        .unwrap();
        pump(&mut hw, &mut work, |h, _| !h.menu_busy);
        assert!(
            work.iter()
                .all(|w| w.devices.len() == 3 && w.devices[0].wireless)
        );
        hw.query(device_request(&work[0].devices[0], "usb").unwrap())
            .unwrap();
        pump(&mut hw, &mut work, |h, _| !h.menu_busy);
        assert!(work.iter().all(|w| !w.devices[0].wireless));
        hw.query(device_request(&work[0].devices[0], "apps").unwrap())
            .unwrap();
        pump(&mut hw, &mut work, |h, _| !h.menu_busy);
        assert_eq!(hw.choices, ["org.test.game"]);
        hw.close_menu();
        hw.query(device_request(&work[0].devices[2], "wifi").unwrap())
            .unwrap();
        pump(&mut hw, &mut work, |h, _| !h.menu_busy);
        assert!(work.iter().all(|w| w.devices[2].wireless));
        hw.query(device_request(&work[0].devices[2], "apps").unwrap())
            .unwrap();
        pump(&mut hw, &mut work, |h, _| !h.menu_busy);
        assert_eq!(hw.choices, ["com.example.game"]);
        set_target(&mut work[0].devices[2], "com.example.game").unwrap();
        hw.query(device_request(&work[0].devices[2], "prepare_ios").unwrap())
            .unwrap();
        pump(&mut hw, &mut work, |h, _| !h.menu_busy);
        hw.query(device_request(&work[0].devices[2], "usb").unwrap())
            .unwrap();
        pump(&mut hw, &mut work, |h, _| !h.menu_busy);
        assert!(work.iter().all(|w| !w.devices[2].wireless));
        hw.close_menu();
        for (desk, count) in [(0, 3), (1, 3)] {
            for s in &mut work[desk].devices[..count] {
                hw.control(s, "start").unwrap();
                assert!(hw.control(s, "start").is_err());
            }
        }
        pump(&mut hw, &mut work, |_, w| {
            w[0].devices[..2]
                .iter()
                .all(|s| s.line.totals.frames >= 100)
                && w[0].devices[2].line.totals.frames >= 50
                && w[1].devices.iter().all(|s| s.line.rows.len() >= 2)
        });
        for s in &work[0].devices[..2] {
            let stats = &s.line.totals;
            assert!((stats.low.unwrap() - 60.).abs() < 0.05);
            assert_eq!(stats.cpu.average(), Some(20.));
            assert_eq!(stats.power.average(), Some(4.));
        }
        let ios = &work[0].devices[2].line;
        assert_eq!(ios.totals.fps.average(), Some(50.));
        assert_eq!(ios.totals.frames, 50);
        assert_eq!(ios.totals.cpu.average(), Some(24.));
        assert_eq!(ios.totals.power.average(), Some(3.8));
        assert_eq!(ios.rows[0].temp, Some(31.));
        for (i, sample) in work[1].devices[2].line.rows.iter().enumerate() {
            assert_eq!(sample.battery, Some(61. + i as f64));
            assert_eq!(sample.note, "充电中");
        }
        for s in &work[1].devices[..2] {
            assert_eq!(s.line.totals.last_level, Some(60.));
            assert!(s.line.totals.power.average().is_none());
        }
        hw.control(&mut work[0].devices[0], "pause").unwrap();
        pump(&mut hw, &mut work, |_, w| {
            w[0].devices[0].state == State::Paused
        });
        let n = work[0].devices[0].line.rows.len();
        let charge = work[1].devices[0].line.rows.len();
        pump(&mut hw, &mut work, |_, w| {
            w[1].devices[0].line.rows.len() > charge
        });
        assert_eq!(work[0].devices[0].line.rows.len(), n);
        hw.control(&mut work[0].devices[0], "resume").unwrap();
        pump(&mut hw, &mut work, |_, w| {
            w[0].devices[0].line.rows.len() >= n + 2
        });
        assert_eq!(work[0].devices[0].line.rows[n].segment, 2);
        for s in work
            .iter_mut()
            .flat_map(|d| &mut d.devices)
            .filter(|s| s.state.active())
        {
            hw.control(s, "stop").unwrap();
        }
        pump(&mut hw, &mut work, |_, w| {
            w[0].records.len() == 3 && w[1].records.len() == 3
        });
        let reopened = files::recent(&path.join("sessions"));
        assert_eq!(reopened.len(), 6);
        assert!(
            reopened
                .iter()
                .all(|s| !s.is_demo() && !s.imported && s.state == State::History)
        );
        for s in work.iter().flat_map(|d| &d.records) {
            let journal = s.path.as_ref().unwrap();
            assert!(journal.starts_with(&path) && !s.is_demo());
            let replay = files::load(journal).unwrap();
            assert_eq!(s.line.rows.len(), replay.line.rows.len());
            assert_eq!(s.line.totals.low, replay.line.totals.low);
            assert_eq!(s.line.totals.frames, replay.line.totals.frames);
            assert_eq!(s.line.end(), replay.line.end());
            fs::remove_file(journal).unwrap();
        }
        // Simulate closing the app during recording. EOF must close the journal.
        hw.control(&mut work[1].devices[0], "start").unwrap();
        pump(&mut hw, &mut work, |_, w| {
            w[1].devices[0].state == State::Running && !w[1].devices[0].line.rows.is_empty()
        });
        let active = work[1].devices[0].path.clone().unwrap();
        drop(hw);
        assert!(active.starts_with(&path));
        assert!(!files::load(&active).unwrap().line.rows.is_empty());
        fs::remove_file(active).unwrap();
        fs::remove_dir(path.join("sessions")).unwrap();
        fs::remove_dir(path).unwrap();
    }
}
