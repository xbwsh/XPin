//! Application state shared by both products. Only explicit demo workspaces tick.
use crate::data::*;
use chrono::{DateTime, Duration, Local};
use std::path::PathBuf;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
    Devices,
    Records,
    Analysis,
}
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Source {
    Device(usize),
    Record(usize),
    Comparison,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum State {
    Ready,
    Running,
    Paused,
    Done,
    History,
}

impl State {
    pub fn label(self) -> &'static str {
        match self {
            Self::Ready => "待采集",
            Self::Running => "监控中",
            Self::Paused => "已暂停",
            Self::Done => "已停止",
            Self::History => "历史记录",
        }
    }
    pub fn active(self) -> bool {
        matches!(self, Self::Running | Self::Paused)
    }
}

pub const APPS: [(&str, &str); 5] = [
    ("星轨竞速", "com.xpin.demo.racing"),
    ("山海纪行", "com.xpin.demo.journey"),
    ("极光影像", "com.xpin.demo.camera"),
    ("风之谷", "com.xpin.demo.valley"),
    ("浏览器", "com.xpin.demo.browser"),
];

const PHONES: [(&str, &str, &str); 5] = [
    ("Xiaomi 15 Pro", "Android", "Android 15  ·  HyperOS 2.0"),
    ("iPhone 16 Pro", "iOS", "iOS 18.5"),
    ("HUAWEI Pura 70", "HarmonyOS", "HarmonyOS 5.0"),
    ("OnePlus 13", "Android", "Android 15  ·  ColorOS 15"),
    ("iPad Pro", "iOS", "iPadOS 18.5"),
];

pub const OPTIONAL: [Metric; 6] = [
    Metric::Cpu,
    Metric::Temp,
    Metric::Peak,
    Metric::Tail,
    Metric::P95,
    Metric::P99,
];

/// Transport identifiers are ephemeral. Only the journal's measurements and
/// display metadata survive the end of a recording.
#[derive(Clone, Default)]
pub struct Probe {
    pub key: String,
    pub usb: bool,
    pub wifi: bool,
    pub run: u64,
    pub pending: u64,
    pub last_seconds: f64,
    pub sequence: usize,
    pub layer: String,
    pub meter: String,
    pub meter_name: String,
    pub recorder: bool,
}

#[derive(Clone)]
pub struct Session {
    pub mode: Mode,
    pub device: String,
    pub os: String,
    pub platform: String,
    pub wireless: bool,
    pub app: String,
    pub package: String,
    pub layer: usize,
    pub stamp: DateTime<Local>,
    pub state: State,
    pub line: Timeline,
    pub extra: Vec<Metric>,
    pub exported: bool,
    pub imported: bool,
    pub probe: Option<Probe>,
    pub path: Option<PathBuf>,
    pub status: String,
    pub meter: bool,
    pub level_chart: bool,
    pub visible: bool,
    pub connected: bool,
    seed: u32,
    seq: usize,
    segment: i64,
}

impl Session {
    pub fn blank(mode: Mode) -> Self {
        Self {
            mode,
            device: String::new(),
            platform: String::new(),
            os: String::new(),
            wireless: false,
            app: String::new(),
            package: String::new(),
            layer: 0,
            state: State::Ready,
            stamp: Local::now(),
            line: Timeline::default(),
            extra: vec![],
            imported: false,
            exported: false,
            probe: None,
            path: None,
            status: String::new(),
            meter: false,
            level_chart: mode == Mode::Charge,
            visible: true,
            connected: false,
            seed: 0,
            seq: 0,
            segment: 0,
        }
    }
    pub fn new(mode: Mode, phone: usize) -> Self {
        let (name, platform, os) = PHONES[phone];
        Self {
            device: name.into(),
            platform: platform.into(),
            os: os.into(),
            wireless: phone != 1 || mode == Mode::Charge,
            app: APPS[0].0.into(),
            package: APPS[0].1.into(),
            meter: mode == Mode::Charge,
            level_chart: false,
            visible: phone < 2,
            connected: phone < 2,
            seed: phone as u32,
            ..Self::blank(mode)
        }
    }
    pub fn is_demo(&self) -> bool {
        !self.imported && self.probe.is_none() && self.path.is_none()
    }
    pub fn pending(&self) -> bool {
        self.probe.as_ref().is_some_and(|p| p.pending != 0)
    }
    pub fn source_label(&self) -> &'static str {
        if self.is_demo() {
            "演示数据"
        } else if self.imported {
            "本地记录"
        } else {
            "实测数据"
        }
    }
    pub fn choose_app(&mut self, n: usize) {
        self.app = APPS[n].0.into();
        self.package = APPS[n].1.into();
        self.layer = 0;
    }
    fn seed_demo(mut self, seconds: usize, state: State) -> Self {
        self.stamp = Local::now() - Duration::seconds(seconds as i64);
        for _ in 0..=seconds {
            self.tick();
        }
        self.state = state;
        self
    }
    fn tick(&mut self) {
        if !self.is_demo() {
            return;
        }
        let mut s = if self.mode == Mode::Perf {
            perf_sample(self.seq, self.seed)
        } else {
            charge_sample(self.seq, self.seed, self.meter)
        };
        s.segment = self.segment;
        self.line.append(s);
        self.seq += 1;
        self.exported = false;
    }
    pub fn reset(&mut self) {
        let dual = self.line.dual;
        self.line = Timeline::default();
        self.line.dual = dual;
        self.status.clear();
        self.path = None;
        self.seq = 0;
        self.segment = 0;
        self.stamp = Local::now();
        self.exported = false;
        if self.state != State::Running {
            self.state = State::Ready;
        }
    }
    pub fn toggle_pause(&mut self) {
        if !self.is_demo() {
            return;
        }
        match self.state {
            State::Paused => {
                self.segment += 1;
                self.state = State::Running;
            }
            State::Running => self.state = State::Paused,
            State::History => {}
            _ => {
                self.reset();
                self.state = State::Running;
                self.tick();
            }
        }
    }
    pub fn title(&self) -> &str {
        if self.mode == Mode::Perf && !self.app.is_empty() {
            &self.app
        } else {
            &self.device
        }
    }
    pub fn link(&self) -> &'static str {
        if self.wireless { "Wi-Fi" } else { "USB" }
    }
    pub fn metrics(&self) -> Vec<Metric> {
        if self.mode == Mode::Charge {
            return vec![Metric::Level, Metric::Power];
        }
        let mut items = vec![Metric::Fps, Metric::Low, Metric::Power];
        items.extend(OPTIONAL.into_iter().filter(|m| self.extra.contains(m)));
        items
    }
    pub fn toggle(&mut self, m: Metric) {
        if self.extra.contains(&m) {
            self.extra.retain(|v| *v != m);
        } else {
            self.extra.push(m);
        }
    }
}

pub struct Comparison {
    pub items: Vec<usize>,
    pub metric: Metric,
    pub selection: Option<Span>,
    pub zoom: Option<Span>,
    pub hover: Option<f64>,
    pub common: bool,
}

pub struct Desk {
    pub mode: Mode,
    pub devices: Vec<Session>,
    pub records: Vec<Session>,
    pub page: Page,
    pub device: usize,
    pub record: usize,
    pub board: bool,
    pub columns: usize,
    pub known: bool,
    pub compare: Comparison,
    pub filter: u8,
}

impl Desk {
    pub fn new(mode: Mode) -> Self {
        let perf = mode == Mode::Perf;
        let mut devices = vec![
            Session::new(mode, 0).seed_demo(if perf { 186 } else { 1242 }, State::Running),
            Session::new(mode, 1).seed_demo(if perf { 183 } else { 1091 }, State::Done),
            Session::new(mode, 2),
            Session::new(mode, 3),
            Session::new(mode, 4),
        ];
        if !perf {
            devices[1].connected = false;
            devices[1].visible = false;
        }
        let records = (0..4)
            .map(|i| {
                let mut s = Session::new(mode, [0, 1, 3, 2][i]);
                s.seed += 5;
                s.choose_app([0, 0, 1, 2][i]);
                let mut s = s.seed_demo(
                    if perf {
                        [241, 219, 369, 460][i]
                    } else {
                        [2530, 2210, 1660, 1990][i]
                    },
                    State::History,
                );
                s.stamp -= Duration::hours([1, 3, 26, 48][i]);
                s.exported = i % 2 != 0;
                s
            })
            .collect();
        let mut desk = Self::empty(mode);
        desk.devices = devices;
        desk.records = records;
        desk.compare.items = vec![0, 1];
        desk
    }
    pub fn empty(mode: Mode) -> Self {
        Self {
            mode,
            devices: Vec::new(),
            records: Vec::new(),
            page: Page::Devices,
            device: 0,
            record: 0,
            board: false,
            columns: 2,
            known: true,
            filter: 0,
            compare: Comparison {
                items: Vec::new(),
                metric: if mode == Mode::Perf {
                    Metric::Fps
                } else {
                    Metric::Power
                },
                hover: None,
                selection: None,
                zoom: None,
                common: false,
            },
        }
    }
    pub fn advance(&mut self) {
        for s in &mut self.devices {
            if s.state == State::Running {
                s.tick();
            }
        }
    }
    pub fn live(&self) -> usize {
        self.devices
            .iter()
            .filter(|s| s.state == State::Running)
            .count()
    }
    pub fn connected(&self) -> usize {
        self.devices.iter().filter(|s| s.connected).count()
    }
    pub fn selected(&self) -> Source {
        match self.page {
            Page::Devices => Source::Device(self.device),
            Page::Records => Source::Record(self.record),
            Page::Analysis => Source::Comparison,
        }
    }
    pub fn get(&self, src: Source) -> &Session {
        match src {
            Source::Device(i) => &self.devices[i],
            Source::Record(i) => &self.records[i],
            Source::Comparison => unreachable!("comparison contains multiple sessions"),
        }
    }
    pub fn get_mut(&mut self, src: Source) -> &mut Session {
        match src {
            Source::Device(i) => &mut self.devices[i],
            Source::Record(i) => &mut self.records[i],
            Source::Comparison => unreachable!("comparison contains multiple sessions"),
        }
    }
    pub fn add_record(&mut self, mut s: Session) {
        s.state = State::History;
        s.probe = None;
        s.line.hover = None;
        s.line.set_selection(None);
        s.line.zoom = None;
        // Stable indices keep open charts and pending exports attached to their session.
        self.records.push(s);
    }
    pub fn stop(&mut self, i: usize) {
        if self.devices[i].state.active() {
            self.devices[i].state = State::Done;
            if !self.devices[i].line.rows.is_empty() {
                self.add_record(self.devices[i].clone());
            }
        }
    }
    pub fn comparison_end(&self) -> f64 {
        self.compare
            .items
            .iter()
            .map(|&i| self.records[i].line.end())
            .reduce(if self.compare.common {
                f64::min
            } else {
                f64::max
            })
            .unwrap_or(0.)
            .max(1.)
    }
    pub fn end(&self, src: Source) -> f64 {
        if src == Source::Comparison {
            self.comparison_end()
        } else {
            self.get(src).line.end().max(1.)
        }
    }
    pub fn viewport(&self, src: Source) -> Span {
        if src == Source::Comparison {
            self.compare.zoom.unwrap_or((0., self.comparison_end()))
        } else {
            self.get(src).line.viewport()
        }
    }
    pub fn set_zoom(&mut self, src: Source, zoom: Option<Span>) {
        if src == Source::Comparison {
            self.compare.zoom = zoom;
        } else {
            self.get_mut(src).line.zoom = zoom;
        }
        self.set_hover(src, None);
    }
    pub fn set_selection(&mut self, src: Source, sel: Option<Span>) {
        if src == Source::Comparison {
            self.compare.selection = sel;
            self.compare.hover = None;
        } else {
            let line = &mut self.get_mut(src).line;
            line.set_selection(sel.map(|(a, b)| line.snapped(a, b)));
        }
    }
    pub fn set_hover(&mut self, src: Source, hover: Option<f64>) {
        if src == Source::Comparison {
            self.compare.hover = hover;
        } else {
            self.get_mut(src).line.hover = hover;
        }
    }
    pub fn reset_comparison(&mut self) {
        self.compare.hover = None;
        self.compare.selection = None;
        self.compare.zoom = None;
    }
}

fn noise(index: u32, seed: u32) -> f64 {
    let mut x = index
        .wrapping_mul(747796405)
        .wrapping_add(seed.wrapping_mul(2891336453));
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb352d);
    x ^= x >> 15;
    (x as f64 / u32::MAX as f64) * 2. - 1.
}

fn perf_sample(i: usize, seed: u32) -> Sample {
    let t = i as f64;
    let r = seed as f64;
    let x = (t + r * 8.) % 203.;
    let hill = |mid: f64, width: f64| (-((x - mid) / width).powi(2)).exp();
    let load = 0.49
        + 0.17 * (t / 8.7 + r).sin()
        + 0.13 * (t / 3.7 - r).cos()
        + 0.09 * (t / 1.86).sin()
        + 0.19 * noise(i as u32, seed + 42);
    let spikes = hill(31., 1.5) * 18.
        + hill(67., 3.6) * 23.
        + hill(89., 1.1) * 9.
        + hill(128., 1.9) * 17.
        + hill(152., 2.2) * 31.
        + hill(174., 0.9) * 13.;
    let cap = if seed % 5 == 2 { 90. } else { 120. };
    let fps = (cap - 0.9 - (load * 2.8).powi(2) - spikes + 2.8 * noise(i as u32, seed + 3)
        - 1.8 * (r % 5.))
        .clamp(20., cap);
    let n = if i == 0 {
        (cap / 2.) as usize
    } else {
        fps.round() as usize
    };
    let mut frames: Vec<u64> = (0..n)
        .map(|j| {
            let w = noise((i * 133 + j) as u32, seed + 7);
            let cost = if j == n / 2 {
                1.16 + load.max(0.) * 0.42 + spikes / 9. + (w * 0.07)
            } else {
                1. + w * 0.055
            };
            (cost * 1e9 / fps) as u64
        })
        .collect();
    let sum = frames.iter().sum::<u64>() as f64;
    let duration = if i == 0 { n as f64 / fps } else { 1. };
    for ns in &mut frames {
        *ns = (*ns as f64 * 1e9 * duration / sum).round() as u64;
    }
    Sample {
        sequence: i,
        delta: 1.,
        fps: Some(fps),
        frames,
        cpu: Some(18. + load * 32. + spikes * 0.34 + noise(i as u32, seed + 4) * 4.),
        power: Some(2.61 + load * 2.75 + 0.29 * (t / 13.).sin() + spikes / 28. + 0.21 * (r % 5.)),
        temp: Some(33. + 6.8 * (1. - (-t / 132.).exp()) + 0.15 * load),
        battery: Some((87. - (t / 162.).floor()).max(0.)),
        ..Default::default()
    }
}
fn charge_sample(i: usize, seed: u32, meter: bool) -> Sample {
    let t = i as f64;
    let x = t / (1. + (seed % 5) as f64 / 7.);
    let pct = (12. + 88. * (1. - (1. - x / 2490.).max(0.).powf(1.6))).floor();
    let base = match x as u64 {
        0..=5 => 8.,
        6..=260 => 59.,
        261..=550 => 51.,
        551..=815 => 43.,
        816..=1160 => 35.,
        1161..=1460 => 29.,
        1461..=1680 => 23.,
        1681..=1910 => 18.,
        1911..=2200 => 12.,
        2201..=2470 => 7.,
        _ => 1.4,
    };
    let watts = base + 0.37 * (x / 12.).sin() + 0.54 * noise(i as u32, seed + 6);
    let volts = (if base >= 23. {
        11.
    } else if base > 10. {
        9.
    } else {
        5.
    }) + 0.04 * noise(i as u32, seed + 5);
    Sample {
        sequence: i,
        delta: 1.,
        power: meter.then_some(watts),
        voltage: meter.then_some(volts),
        current: meter.then_some(watts / volts),
        battery: Some(pct),
        temp: Some(28. + watts / 6.),
        ..Default::default()
    }
}
