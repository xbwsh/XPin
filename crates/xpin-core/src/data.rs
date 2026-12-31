//! Shared, UI-independent time series. A sample owns its batch of frame intervals;
//! deleting a span never invents an interval across the splice.
use std::{cmp::Reverse, collections::BinaryHeap, ops::Range};

pub const LOW_N: usize = 100;
pub type Span = (f64, f64);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Mode {
    Perf,
    Charge,
}

impl Mode {
    pub fn title(self) -> &'static str {
        match self {
            Self::Perf => "XPin PerfTest",
            Self::Charge => "XPin ChargeTest",
        }
    }
    pub fn other(self) -> Self {
        if self == Self::Perf {
            Self::Charge
        } else {
            Self::Perf
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Metric {
    Fps,
    Low,
    Power,
    Cpu,
    Temp,
    Peak,
    Tail,
    P95,
    P99,
    Level,
    Volts,
    Amps,
}
use Metric::*;

impl Metric {
    pub fn name(self, mode: Mode) -> &'static str {
        match self {
            Fps => "帧率",
            Low => "1% Low",
            Power if mode == Mode::Charge => "输入功率",
            Power => "整机功耗",
            Cpu => "整机 CPU",
            Temp => "电池温度",
            Peak => "帧时间",
            Tail => "0.1% Low",
            P95 => "P95 帧时间",
            P99 => "P99 帧时间",
            Level => "电量",
            Volts => "输入电压",
            Amps => "输入电流",
        }
    }
    pub fn unit(self) -> &'static str {
        match self {
            Fps | Low | Tail => "fps",
            Power => "W",
            Cpu | Level => "%",
            Temp => "°C",
            Peak | P95 | P99 => "ms",
            Volts => "V",
            Amps => "A",
        }
    }
    pub fn format(self, value: Option<f64>) -> String {
        let Some(v) = value else { return "—".into() };
        match self {
            Level => format!("{v:.0}"),
            Amps | Volts => format!("{v:.3}"),
            Power => format!("{v:.2}"),
            _ => format!("{v:.1}"),
        }
    }
    pub fn is_frame_rate(self) -> bool {
        matches!(self, Fps | Low | Tail)
    }
}

/// Slowest ceil(N / divisor) real intervals, in nanoseconds. Keep the prefix
/// state so that receiving a new tick doesn't re-sort the recording.
#[derive(Clone, Default)]
struct SlowFrames {
    tail: BinaryHeap<Reverse<u64>>,
    rest: BinaryHeap<u64>,
    total: u128,
}

impl SlowFrames {
    fn push(&mut self, ns: u64, divisor: usize) {
        if let Some(&Reverse(min)) = self.tail.peek()
            && ns > min
        {
            self.tail.pop();
            self.rest.push(min);
            self.total += (ns - min) as u128;
            self.tail.push(Reverse(ns));
        } else {
            self.rest.push(ns);
        }
        if self.tail.len() < self.count().div_ceil(divisor) {
            let v = self.rest.pop().unwrap();
            self.tail.push(Reverse(v));
            self.total += v as u128;
        }
    }
    fn count(&self) -> usize {
        self.tail.len() + self.rest.len()
    }
    fn fps(&self, divisor: usize) -> Option<f64> {
        if self.count() < divisor || self.total == 0 {
            return None;
        }
        Some(1e9 * self.tail.len() as f64 / self.total as f64)
    }
}

#[derive(Default, Clone, Debug)]
pub struct Sample {
    pub sequence: usize,
    pub segment: i64,
    pub delta: f64,
    pub time: f64,
    pub utc_ms: Option<i64>,
    pub meter_seconds: Option<f64>,
    pub battery_seconds: Option<f64>,
    pub layer: String,
    pub note: String,
    pub fps: Option<f64>,
    pub power: Option<f64>,
    pub cpu: Option<f64>,
    pub battery: Option<f64>,
    pub temp: Option<f64>,
    pub voltage: Option<f64>,
    pub current: Option<f64>,
    pub frames: Vec<u64>,
    pub reported_low: Option<f64>,
    pub gap: bool,
    pub frame_count: usize,
    pub low: Option<f64>,
    pub tail: Option<f64>,
    pub peak: Option<f64>,
    pub p95: Option<f64>,
    pub p99: Option<f64>,
}

impl Sample {
    pub fn value(&self, metric: Metric, dual: bool) -> Option<f64> {
        if self.gap {
            return None;
        }
        match metric {
            Fps => self.fps,
            Low => self.low,
            Power => self.power.map(|v| if dual { v * 2. } else { v }),
            Cpu => self.cpu,
            Temp => self.temp,
            Peak => self.peak,
            Tail => self.tail,
            P95 => self.p95,
            P99 => self.p99,
            Level => self.battery,
            Volts => self.voltage,
            Amps => self.current,
        }
    }
    pub fn follows(&self, earlier: &Self) -> bool {
        !self.gap
            && !earlier.gap
            && self.segment == earlier.segment
            && self.sequence == earlier.sequence + 1
            && self.delta > 0.
            && self.delta <= 1.5
    }
    fn integration_seconds(&self, earlier: &Self) -> Option<f64> {
        if self.gap
            || earlier.gap
            || self.segment != earlier.segment
            || self.sequence != earlier.sequence + 1
        {
            return None;
        }
        let dt = match (earlier.meter_seconds, self.meter_seconds) {
            (Some(a), Some(b)) => b - a,
            (None, None) => self.delta,
            _ => return None,
        };
        (dt > 0.0 && dt <= 1.5).then_some(dt)
    }
    pub fn prepare(&mut self) {
        self.frames.retain(|&v| v > 0);
        if !self.frames.is_empty() {
            let mut sorted = self.frames.clone();
            sorted.sort_unstable();
            let rank = |p: usize| Some(sorted[(p * sorted.len()).div_ceil(100) - 1] as f64 / 1e6);
            self.peak = rank(100);
            self.p95 = rank(95);
            self.p99 = rank(99);
        }
    }
}

#[derive(Clone, Default)]
struct Accumulator {
    low: SlowFrames,
    tail: SlowFrames,
    first: Option<f64>,
}
impl Accumulator {
    fn add(&mut self, row: &mut Sample, allow_reported: bool) {
        if !row.gap {
            for &ns in &row.frames {
                self.low.push(ns, LOW_N);
                self.tail.push(ns, 1000);
            }
        }
        row.frame_count = self.low.count();
        row.low = if row.gap {
            None
        } else if row.frame_count == 0 && allow_reported {
            row.reported_low
        } else {
            self.low.fps(LOW_N)
        };
        row.tail = if row.gap { None } else { self.tail.fps(1000) };
        if row.low.is_some() && self.first.is_none() {
            self.first = Some(row.time);
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Distribution {
    pub n: usize,
    pub min: f64,
    pub max: f64,
    sum: f64,
}
impl Distribution {
    pub fn add(&mut self, v: Option<f64>) {
        if let Some(x) = v.filter(|x| x.is_finite()) {
            self.min = if self.n == 0 { x } else { self.min.min(x) };
            self.max = if self.n == 0 { x } else { self.max.max(x) };
            self.n += 1;
            self.sum += x;
        }
    }
    pub fn average(&self) -> Option<f64> {
        if self.n == 0 {
            None
        } else {
            Some(self.sum / self.n as f64)
        }
    }
    pub fn minimum(&self) -> Option<f64> {
        (self.n > 0).then_some(self.min)
    }
    pub fn maximum(&self) -> Option<f64> {
        (self.n > 0).then_some(self.max)
    }
}

#[derive(Clone, Default, Debug)]
pub struct Stats {
    pub n: usize,
    pub fps: Distribution,
    pub power: Distribution,
    pub cpu: Distribution,
    pub temp: Distribution,
    pub voltage: Distribution,
    pub current: Distribution,
    pub first_level: Option<f64>,
    pub last_level: Option<f64>,
    pub frames: usize,
    pub low: Option<f64>,
    pub tail: Option<f64>,
    pub first_low: Option<f64>,
    pub energy: Option<f64>,
    pub seconds: f64,
}

impl Stats {
    pub fn average_watts(&self) -> Option<f64> {
        if self.seconds > 0. {
            self.energy.map(|wh| wh * 3600. / self.seconds)
        } else {
            None
        }
    }
    pub fn low_label(&self) -> (String, &'static str) {
        if self.low.is_none() && (1..LOW_N).contains(&self.frames) {
            return (format!("{}/{LOW_N}", self.frames), "间隔");
        }
        (Low.format(self.low), "fps")
    }

    pub fn add(&mut self, s: &Sample, before: Option<&Sample>, dual: bool) {
        self.n += 1;
        if s.gap {
            return;
        }
        self.fps.add(s.fps);
        self.cpu.add(s.cpu);
        self.power.add(s.value(Power, dual));
        self.temp.add(s.temp);
        self.voltage.add(s.voltage);
        self.current.add(s.current);
        self.first_level = self.first_level.or(s.battery);
        self.last_level = s.battery.or(self.last_level);
        self.frames += s.frames.len();
        if let Some(a) = before
            && let Some(dt) = s.integration_seconds(a)
            && let (Some(p), Some(q)) = (a.value(Power, dual), s.value(Power, dual))
        {
            self.seconds += dt;
            *self.energy.get_or_insert(0.) += (p + q) * 0.5 * dt / 3600.;
        }
    }

    /// A selected Low can never be the average of cumulative Low readings.
    fn collect(rows: &[Sample], dual: bool) -> Self {
        let mut stats = Self::default();
        let mut times = Vec::new();
        for (i, row) in rows.iter().enumerate() {
            stats.add(row, i.checked_sub(1).map(|k| &rows[k]), dual);
            if !row.gap {
                times.extend_from_slice(&row.frames);
            }
            if stats.first_low.is_none() && times.len() >= LOW_N {
                stats.first_low = Some(row.time);
            }
        }
        // Partition only the tail, so dragging through a long trace stays responsive.
        let slowest = |t: &mut [u64], divisor: usize| {
            if t.len() < divisor {
                return None;
            }
            let k = t.len().div_ceil(divisor);
            let index = t.len() - k;
            t.select_nth_unstable(index);
            Some(1e9 * k as f64 / t[index..].iter().map(|&v| v as u128).sum::<u128>() as f64)
        };
        stats.low = slowest(&mut times, LOW_N);
        stats.tail = slowest(&mut times, 1000);
        stats
    }
}

#[derive(Default, Clone)]
pub struct Timeline {
    pub rows: Vec<Sample>,
    pub dual: bool,
    pub totals: Stats,
    pub selection: Option<Span>,
    selected: Option<Stats>,
    pub zoom: Option<Span>,
    pub hover: Option<f64>,
    undo: Vec<(usize, Vec<Sample>)>,
    accumulator: Accumulator,
}

impl Timeline {
    pub fn append(&mut self, mut sample: Sample) {
        sample.prepare();
        self.add(sample);
    }
    fn add(&mut self, mut s: Sample) {
        s.time = self.rows.last().map_or(0., |p| p.time + s.delta);
        self.accumulator.add(&mut s, self.undo.is_empty());
        self.totals.add(&s, self.rows.last(), self.dual);
        self.totals.low = s.low.or(self.totals.low);
        self.totals.tail = s.tail.or(self.totals.tail);
        self.totals.first_low = self.accumulator.first;
        self.rows.push(s);
    }
    pub fn end(&self) -> f64 {
        self.rows.last().map_or(0., |s| s.time)
    }
    pub fn viewport(&self) -> Span {
        self.zoom.unwrap_or((0., self.end().max(1.)))
    }
    pub fn range(&self, span: Span) -> Range<usize> {
        self.rows.partition_point(|s| s.time < span.0 - 1e-8)
            ..self.rows.partition_point(|s| s.time <= span.1 + 1e-8)
    }
    pub fn nearest(&self, time: f64) -> Option<&Sample> {
        let i = self.rows.partition_point(|s| s.time < time);
        let before = i.checked_sub(1).map(|k| &self.rows[k]);
        match (before, self.rows.get(i)) {
            (Some(left), Some(right)) if time - left.time <= right.time - time => Some(left),
            (_, Some(right)) => Some(right),
            (left, None) => left,
        }
    }
    pub fn set_selection(&mut self, span: Option<Span>) {
        let next = span.map(|(a, b)| (a.min(b), a.max(b)));
        if self.selection == next {
            return;
        }
        self.selection = next;
        self.selected = next.map(|t| Stats::collect(&self.rows[self.range(t)], self.dual));
        self.hover = None;
    }
    pub fn snapped(&self, a: f64, b: f64) -> Span {
        let x = self.nearest(a).map_or(0., |s| s.time);
        let y = self.nearest(b).map_or(0., |s| s.time);
        (x.min(y), x.max(y))
    }
    pub fn stats(&self) -> &Stats {
        self.selected.as_ref().unwrap_or(&self.totals)
    }
    pub fn stats_in(&self, span: Option<Span>) -> Stats {
        match span {
            Some(range) => Stats::collect(&self.rows[self.range(range)], self.dual),
            None => self.totals.clone(),
        }
    }
    pub fn selected_rows(&self) -> &[Sample] {
        self.selection
            .map_or(&self.rows, |s| &self.rows[self.range(s)])
    }
    pub fn toggle_dual(&mut self) {
        self.dual = !self.dual;
        let scale = if self.dual { 2. } else { 0.5 };
        for stats in std::iter::once(&mut self.totals).chain(self.selected.as_mut()) {
            stats.power.min *= scale;
            stats.power.max *= scale;
            stats.power.sum *= scale;
            stats.energy = stats.energy.map(|w| w * scale);
        }
    }
    pub fn remaining(&self) -> f64 {
        let Some(span) = self.selection else {
            return self.end();
        };
        let r = self.range(span);
        if r.is_empty() {
            return self.end();
        }
        if r.start == 0 {
            self.rows.get(r.end).map_or(0., |s| self.end() - s.time)
        } else {
            self.end() - (self.rows[r.end - 1].time - self.rows[r.start - 1].time)
        }
    }
    pub fn cut(&mut self) {
        if let Some(span) = self.selection {
            let range = self.range(span);
            if !range.is_empty() {
                self.undo
                    .push((range.start, self.rows.drain(range).collect()));
                self.rebuild();
            }
        }
    }
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
    pub fn undo(&mut self) {
        if let Some((at, batch)) = self.undo.pop() {
            self.rows.splice(at..at, batch);
            self.rebuild();
        }
    }
    fn rebuild(&mut self) {
        self.zoom = None;
        self.hover = None;
        self.set_selection(None);
        self.accumulator = Accumulator::default();
        self.totals = Stats::default();
        for row in std::mem::take(&mut self.rows) {
            self.add(row);
        }
    }
}

pub fn zoom_range(range: Span, end: f64, pivot: f64, scale: f64) -> Option<Span> {
    let whole = end.max(1.);
    let width = (range.1 - range.0).max(0.001);
    let span = (width * scale).clamp(whole.min(3.), whole);
    if span + 0.00001 >= whole {
        return None;
    }
    let left = (pivot - (pivot - range.0) * span / width).clamp(0., whole - span);
    Some((left, left + span))
}
pub fn pan_range(range: Span, end: f64, offset: f64) -> Option<Span> {
    let width = range.1 - range.0;
    if width <= 0. || width >= end {
        return None;
    }
    let left = (range.0 + offset).clamp(0., end - width);
    Some((left, left + width))
}
pub fn clock(seconds: f64) -> String {
    let t = seconds.round().max(0.) as u64;
    if t >= 3600 {
        format!("{:02}:{:02}:{:02}", t / 3600, t % 3600 / 60, t % 60)
    } else {
        format!("{:02}:{:02}", t / 60, t % 60)
    }
}
pub fn precise(seconds: f64) -> String {
    format!("{seconds:.3}")
        .trim_end_matches('0')
        .trim_end_matches('.')
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn make(counts: &[usize]) -> Timeline {
        let mut run = Timeline::default();
        for (i, &n) in counts.iter().enumerate() {
            run.append(Sample {
                sequence: i,
                delta: 1.,
                frames: vec![20_000_000; n],
                power: Some(4.),
                ..Sample::default()
            });
        }
        run
    }
    #[test]
    fn first_batch_is_not_backfilled() {
        let mut l = make(&[100, 60, 62, 99, 1, 100]);
        assert_eq!(l.totals.first_low, Some(0.));
        l.set_selection(Some((0., 0.)));
        l.cut();
        assert_eq!(l.rows[0].time, 0.);
        assert_eq!(l.rows[0].low, None);
        assert_eq!(l.rows[0].frame_count, 60);
        assert_eq!(l.totals.first_low, Some(1.));
        assert_eq!(l.rows[1].low, Some(50.));
        l.set_selection(Some((2., 2.)));
        assert_eq!(l.stats().low_label().0, "99/100");
        l.set_selection(Some((3., 2.)));
        assert_eq!(l.stats().first_low, Some(3.));
        assert_eq!(l.stats().low, Some(50.));
        l.set_selection(Some((0., 1.)));
        l.cut();
        assert_eq!(l.totals.first_low, Some(1.));
        l.set_selection(Some((0., 1.)));
        l.cut();
        assert_eq!(l.totals.first_low, Some(0.));
        l.undo();
        l.undo();
        l.undo();
        assert_eq!(l.rows.len(), 6);
        assert_eq!(l.end(), 5.);
    }
    #[test]
    fn slowest_frames_are_the_same_in_streaming_and_selection() {
        let mut l = Timeline::default();
        for i in 0..66 {
            l.append(Sample {
                sequence: i,
                delta: 1.01,
                frames: (0..i + 3)
                    .map(|j| (i * j + i + j + 1) as u64 * 15_000)
                    .collect(),
                ..Default::default()
            });
            let subset = l.stats_in(Some((0., l.end())));
            assert_eq!(l.totals.low, subset.low);
            assert_eq!(l.totals.tail, subset.tail);
        }
        assert_eq!(precise(3.10499999999), "3.105");
    }
    #[test]
    fn energy_does_not_cross_cuts_or_pauses() {
        let mut l = make(&[2, 2, 2, 2, 2, 2]);
        l.set_selection(Some((2., 3.)));
        assert_eq!(l.stats().seconds, 1.);
        assert_eq!(l.remaining(), 3.);
        l.cut();
        assert_eq!(l.totals.seconds, 2.);
        assert_eq!(l.end(), 3.);
        l.toggle_dual();
        assert_eq!(l.totals.power.average(), Some(8.));
        l.undo();
        l.append(Sample {
            sequence: 6,
            delta: 1.,
            power: Some(4.),
            segment: 1,
            ..Default::default()
        });
        assert_eq!(l.totals.seconds, 5.);
        assert!((l.totals.energy.unwrap() - 40. / 3600.).abs() < 1e-8);
        l.set_selection(Some((0., l.end())));
        l.cut();
        assert!(l.nearest(0.).is_none());
        assert_eq!(l.totals.power.average(), None);
        l.undo();
        assert_eq!(l.rows.len(), 7);
    }
    #[test]
    fn usb_average_uses_instrument_timestamps_and_excludes_discontinuities() {
        let mut line = Timeline::default();
        for (i, (meter, watts, segment)) in [
            (0.1, 0., 1),
            (0.9, 8., 1),
            (2.1, 20., 1),
            (3.1, 200., 2),
            (5.2, 1., 2),
        ]
        .into_iter()
        .enumerate()
        {
            line.append(Sample {
                sequence: i,
                delta: 1.,
                segment,
                meter_seconds: Some(meter),
                power: Some(watts),
                ..Default::default()
            });
        }
        assert!((line.totals.seconds - 2.).abs() < 1e-8);
        assert!((line.totals.energy.unwrap() * 3600. - 20.).abs() < 1e-8);
        assert!((line.totals.average_watts().unwrap() - 10.).abs() < 1e-8);
        assert_eq!(line.stats_in(Some((1., 1.))).average_watts(), None);
    }

    #[test]
    fn navigation_is_clamped_and_reversible() {
        let l = make(&[1, 2, 3, 4, 5]);
        assert_eq!(l.snapped(3.8, 1.2), (1., 4.));
        assert_eq!(l.range((0., 1.)), 0..2);
        assert_eq!(zoom_range((0., 60.), 60., 30., 0.5), Some((15., 45.)));
        assert_eq!(pan_range((15., 45.), 60., 100.), Some((30., 60.)));
        assert_eq!(zoom_range((30., 60.), 60., 30., 2.), None);
    }
}
