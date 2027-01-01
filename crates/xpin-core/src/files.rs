//! Shared recording format and sidecars. Exports use a new file.
use crate::{
    data::*,
    model::{Session, State},
};
use anyhow::{Context, Result, bail, ensure};
use chrono::{Local, TimeZone};
use rust_xlsxwriter::{Format, Workbook};
use serde_json::Value;
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
};

/// Local journals owned by the new app only. Limit eager replay so long tests
/// cannot make launching the desktop unbounded. Older files still open via Ctrl+O.
pub fn sessions_dir() -> Option<PathBuf> {
    std::env::var_os("XPIN_DATA_DIR")
        .map(PathBuf::from)
        .or_else(|| {
            if cfg!(target_os = "macos") {
                std::env::home_dir().map(|p| p.join("Library/Application Support/XPin"))
            } else {
                std::env::var_os("LOCALAPPDATA").map(|p| PathBuf::from(p).join("XPin"))
            }
        })
        .map(|p| p.join("sessions"))
}

pub fn recent(dir: &Path) -> Vec<Session> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut items: Vec<_> = entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            if !entry.file_type().ok()?.is_file() || path.extension()? != "jsonl" {
                return None;
            }
            let meta = entry.metadata().ok()?;
            Some((meta.modified().ok()?, meta.len(), path))
        })
        .collect();
    items.sort_unstable_by_key(|item| std::cmp::Reverse(item.0));
    let mut bytes = 0;
    items
        .into_iter()
        .take(20)
        .filter_map(|(_, length, path)| {
            if length > 32 * 1024 * 1024 - bytes {
                return None;
            }
            bytes += length;
            let mut s = load(&path).ok()?;
            s.imported = false;
            Some(s)
        })
        .collect()
}

pub fn load(path: &Path) -> Result<Session> {
    ensure!(
        path.extension()
            .is_some_and(|v| v.eq_ignore_ascii_case("jsonl")),
        "请选择 XPin 的 .jsonl 记录"
    );
    let file = fs::File::open(path).context("无法打开记录")?;
    let info = file.metadata()?;
    ensure!(
        info.is_file() && info.len() <= 128 * 1024 * 1024,
        "仅支持 128 MB 以内的本地记录"
    );
    let mut lines = BufReader::new(file).lines().peekable();
    let first = lines.next().context("记录为空")??;
    let header: Value =
        serde_json::from_str(first.trim_start_matches('\u{feff}')).context("记录头不完整")?;
    let mode = match header["Product"].as_str() {
        Some("PerfTest") => Mode::Perf,
        Some("ChargeTest") => Mode::Charge,
        _ => bail!("未识别的 XPin 记录类型"),
    };
    let mut session = Session::blank(mode);
    session.state = State::History;
    session.imported = true;
    session.path = Some(path.to_owned());
    session.wireless = header["Wireless"].as_bool().unwrap_or(false);
    session.device = field(&header, "Name", "已导入设备");
    session.platform = field(&header, "Platform", "未知平台");
    session.os = if session.platform == "Harmony" {
        "HarmonyOS".into()
    } else {
        session.platform.clone()
    };
    session.package = field(&header, "Target", "本地记录");
    session.app = if header["Source"] == "XPin" {
        session
            .package
            .rsplit('.')
            .next()
            .unwrap_or(&session.package)
            .to_owned()
    } else {
        session.package.clone()
    };
    let wall = header["Started"]
        .as_str()
        .and_then(|v| v.strip_prefix("/Date("))
        .and_then(|s| s.split(['+', '-', ')']).next()?.parse::<i64>().ok())
        .and_then(|t| Local.timestamp_millis_opt(t).single());
    session.stamp = wall.unwrap_or_else(|| {
        info.modified()
            .map(Into::into)
            .unwrap_or_else(|_| Local::now())
    });

    let side = PathBuf::from(format!("{}.edits", path.display()));
    let mut cuts = Vec::new();
    if side.try_exists()? {
        ensure!(side.metadata()?.len() <= 4 * 1024 * 1024, "剪辑信息过大");
        let raw = fs::read_to_string(&side)?;
        let edit: Value =
            serde_json::from_str(raw.trim_start_matches('\u{feff}')).context("无法读取剪辑信息")?;
        session.line.dual = mode == Mode::Perf && edit["Dual"].as_bool().unwrap_or(false);
        for cut in edit["Cuts"].as_array().context("无法识别剪辑信息")? {
            let from = cut["A"].as_u64().context("缺少选区起点")? as usize;
            let to = cut["B"].as_u64().context("缺少选区终点")? as usize;
            ensure!(from <= to, "无效剪辑范围");
            cuts.push((from, to));
        }
        cuts.sort_unstable();
    }
    let mut index = 0;
    let mut last = 0.;
    let mut cut = 0;
    while let Some(raw) = lines.next() {
        let raw = raw?;
        let v: Value = match serde_json::from_str(&raw) {
            Ok(v) => v,
            Err(_) if lines.peek().is_none() && !raw.trim_end().ends_with('}') => break,
            Err(e) => bail!("第 {} 行无法读取，{e}", index + 2),
        };
        let (time, sample) = parse_sample(&v, index, last, cuts.is_empty())?;
        last = time;
        let seq = index;
        index += 1;
        while cut < cuts.len() && seq > cuts[cut].1 {
            cut += 1;
        }
        if cut < cuts.len() && seq >= cuts[cut].0 {
            continue;
        }
        session.line.append(sample);
    }
    ensure!(cuts.iter().all(|&(_, b)| b < index), "剪辑范围超出原始记录");
    ensure!(!session.line.rows.is_empty(), "没有可显示的保留采样");
    session.meter = mode == Mode::Charge && session.line.totals.power.n > 0;
    session.level_chart = !session.meter;
    session.status = session
        .line
        .rows
        .last()
        .map(|row| row.note.clone())
        .unwrap_or_default();
    Ok(session)
}

/// The IPC stream and JSONL replay use exactly the same units and null handling.
/// Keep the wire timestamp separate from the trimmed zero-based chart timeline.
pub fn parse_sample(
    v: &Value,
    seq: usize,
    last: f64,
    allow_reported_low: bool,
) -> Result<(f64, Sample)> {
    let get = |key: &str| v[key].as_f64().filter(|v| v.is_finite());
    let time = get("Seconds").context("采样点缺少时间")?;
    ensure!((last..=315360000.).contains(&time), "无效时间轴");
    let frames: Vec<u64> = v["FrameMs"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_f64)
        .filter(|&ms| ms > 0. && ms <= 86400000.)
        .map(|ms| (ms * 1e6).round() as u64)
        .collect();
    let fps = get("Fps");
    let mut sample = Sample {
        sequence: seq,
        segment: v["Segment"].as_i64().unwrap_or(0),
        delta: time - last,
        utc_ms: v["UtcMs"].as_i64().filter(|n| *n > 0),
        meter_seconds: get("MeterSeconds"),
        battery_seconds: get("BatterySeconds"),
        layer: field(v, "Layer", ""),
        note: field(v, "Note", ""),
        fps,
        power: get("Power"),
        cpu: get("Cpu"),
        battery: get("Battery"),
        temp: get("Temperature"),
        voltage: get("Voltage"),
        current: get("Current"),
        reported_low: if allow_reported_low { get("Low") } else { None },
        frames,
        ..Default::default()
    };
    sample.gap = sample.frames.is_empty()
        && [
            sample.fps,
            sample.reported_low,
            sample.power,
            sample.cpu,
            sample.battery,
            sample.temp,
            sample.voltage,
            sample.current,
        ]
        .iter()
        .all(Option::is_none);
    Ok((time, sample))
}

fn field(v: &Value, key: &str, fallback: &str) -> String {
    v[key]
        .as_str()
        .filter(|s| !s.is_empty())
        .unwrap_or(fallback)
        .chars()
        .filter(|ch| !ch.is_control())
        .take(140)
        .collect()
}

pub fn export_name(s: &Session) -> String {
    format!(
        "XPin-{}-{}-{}.{}",
        if s.is_demo() {
            "demo"
        } else if s.mode == Mode::Perf {
            "perf"
        } else {
            "charge"
        },
        s.stamp.format("%Y%m%d-%H%M%S"),
        if s.line.selection.is_some() {
            "range"
        } else {
            "all"
        },
        if s.mode == Mode::Perf { "xlsx" } else { "csv" }
    )
}

pub fn save(s: &Session, mut path: PathBuf) -> Result<PathBuf> {
    let ext = if s.mode == Mode::Perf { "xlsx" } else { "csv" };
    if path
        .extension()
        .is_none_or(|e| !e.eq_ignore_ascii_case(ext))
    {
        path.set_extension(ext);
    }
    let data = if s.mode == Mode::Perf {
        performance_sheet(s)?
    } else {
        charge_table(s)?
    };
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .context("无法新建文件，请换一个未使用的文件名")?;
    file.write_all(&data)?;
    file.flush()?;
    Ok(path)
}

fn performance_sheet(s: &Session) -> Result<Vec<u8>> {
    let mut book = Workbook::new();
    let head = Format::new()
        .set_bold()
        .set_background_color(0xE2EFFF)
        .set_font_color(0x1555A8);
    let label = s.source_label();
    let stats = s.line.stats();
    ensure!(
        stats.n > 0 && stats.n < 1_048_576,
        "选区为空或数据超出 Excel 行数限制"
    );
    let sum = book.add_worksheet();
    sum.set_name("统计")?;
    sum.set_column_width(0, 24)?.set_column_width(1, 44)?;
    sum.write_string_with_format(0, 0, "XPin PerfTest", &head)?
        .write_string_with_format(0, 1, label, &head)?;
    sum.write_string(1, 0, "设备")?
        .write_string(1, 1, &s.device)?;
    sum.write_string(2, 0, "应用")?
        .write_string(2, 1, &s.package)?;
    for (index, (name, value)) in [
        ("采样数", Some(stats.n as f64)),
        ("平均帧率", stats.fps.average()),
        ("最低帧率", stats.fps.minimum()),
        ("最高帧率", stats.fps.maximum()),
        ("有效帧间隔", Some(stats.frames as f64)),
        ("1% Low FPS", stats.low),
        ("0.1% Low FPS", stats.tail),
        ("平均功耗 (W)", stats.power.average()),
        ("平均 CPU (%)", stats.cpu.average()),
        ("首次有效 (s)", stats.first_low),
    ]
    .iter()
    .enumerate()
    {
        let row = 3 + index as u32;
        sum.write_string(row, 0, *name)?;
        if let Some(v) = value {
            sum.write_number(row, 1, *v)?;
        }
    }
    let table = book.add_worksheet();
    table.set_name("采样明细")?.set_freeze_panes(1, 0)?;
    for (i, title) in [
        "用时 (s)",
        "FPS",
        "1% Low FPS",
        "功耗 (W)",
        "CPU (%)",
        "温度 (°C)",
        "有效帧间隔数",
    ]
    .iter()
    .enumerate()
    {
        table
            .set_column_width(i as u16, 18.)?
            .write_string_with_format(0, i as u16, *title, &head)?;
    }
    // The exported Low series restarts at the first selected batch.
    let mut subset = Timeline::default();
    for (i, srow) in s.line.selected_rows().iter().enumerate() {
        let low = if s.line.selection.is_some() {
            let mut v = srow.clone();
            v.reported_low = None;
            subset.append(v);
            subset.totals.low.filter(|_| !srow.gap)
        } else {
            srow.low
        };
        for (col, value) in [
            Some(srow.time),
            srow.fps,
            low,
            srow.value(Metric::Power, s.line.dual),
            srow.cpu,
            srow.temp,
            Some(srow.frames.len() as f64),
        ]
        .into_iter()
        .enumerate()
        {
            if let Some(v) = value {
                table.write_number(i as u32 + 1, col as u16, v)?;
            }
        }
    }
    Ok(book.save_to_buffer()?)
}

fn charge_table(s: &Session) -> Result<Vec<u8>> {
    use std::fmt::Write as _;
    let mut rows =
        String::from("\u{feff}数据来源,用时(s),电量(%),功率(W),电压(V),电流(A),温度(°C)\r\n");
    let kind = s.source_label();
    let samples = s.line.selected_rows();
    ensure!(!samples.is_empty(), "没有可导出的数据");
    for row in samples {
        write!(rows, "{kind},{:.3}", row.time)?;
        for v in [row.battery, row.power, row.voltage, row.current, row.temp] {
            rows.push(',');
            if let Some(n) = v {
                write!(rows, "{n:.4}")?;
            }
        }
        rows.push_str("\r\n");
    }
    Ok(rows.into_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::SystemTime;

    // Fixtures live under one fresh test directory. Never use a client data folder.
    struct Fixture(PathBuf);
    impl Fixture {
        fn new() -> Self {
            let id = SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let dir = std::env::temp_dir().join(format!("xpin-gpui-{}-{id}", std::process::id()));
            fs::create_dir(&dir).unwrap();
            Self(dir)
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn opened_edits_never_write_through() -> Result<()> {
        let dir = Fixture::new();
        let path = dir.0.join("性能.jsonl");
        let side = dir.0.join("性能.jsonl.edits");
        let mut raw =
            "\u{feff}{\"Product\":\"PerfTest\",\"Name\":\"模拟手机\",\"Target\":\"org.example\"}\n"
                .to_string();
        for (i, n) in [108, 60, 62, 40, 85].into_iter().enumerate() {
            let v = serde_json::json!({"Seconds":i as f64*1.01,"Power":2.25,"Fps":60.,"FrameMs":vec![16.;n],"Low":99.0});
            raw.push_str(&format!("{v}\n"));
        }
        let edits = r#"{"Cuts":[{"A":0,"B":0}],"Dual":true}"#;
        fs::write(&path, &raw)?;
        fs::write(&side, edits)?;
        let mut s = load(&path)?;
        assert!(s.imported && s.line.dual);
        assert_eq!(s.line.rows.len(), 4);
        assert_eq!(s.line.rows[0].time, 0.);
        assert_eq!(s.line.rows[0].low, None);
        assert_eq!(s.line.rows[1].low, Some(62.5));
        assert_eq!(s.line.totals.first_low, Some(1.01));
        assert_eq!(s.line.totals.power.average(), Some(4.5));
        s.line.set_selection(Some((0., 1.01)));
        s.line.cut();
        assert_eq!(s.line.rows.len(), 2);
        assert_eq!(s.line.rows[0].frame_count, 40);
        s.line.undo();
        s.line.set_selection(Some((1., 2.1)));
        let out = save(&s, dir.0.join("测试"))?;
        assert!(out.ends_with("测试.xlsx"));
        let bytes = fs::read(&out)?;
        assert!(bytes.starts_with(b"PK\x03\x04"));
        assert!(save(&s, out.clone()).is_err());
        assert_eq!(fs::read(out)?, bytes);
        assert_eq!(fs::read_to_string(&path)?, raw);
        assert_eq!(fs::read_to_string(&side)?, edits);
        Ok(())
    }
    #[test]
    fn charge_export_keeps_zero_and_missing_distinct() -> Result<()> {
        let dir = Fixture::new();
        let path = dir.0.join("充电.jsonl");
        fs::write(
            &path,
            concat!(
                "{\"Product\":\"ChargeTest\"}\n",
                "{\"Seconds\":0,\"Battery\":43,\"Power\":0}\n",
                "{\"Seconds\":1,\"Battery\":44,\"Power\":20}\n",
                "{\"Seconds\":2,\"Battery\":45}\n",
                "{\"Seconds\":3"
            ),
        )?;
        let mut s = load(&path)?;
        assert_eq!(s.line.totals.energy, Some(10. / 3600.));
        assert!(s.meter);
        let csv = String::from_utf8(charge_table(&s)?)?;
        assert_eq!(csv.lines().count(), 4);
        assert!(csv.contains("本地记录,0.000,43.0000,0.0000,,,"));
        s.line.set_selection(Some((2., 2.)));
        let out = save(&s, dir.0.join("结果.csv"))?;
        let selected = fs::read_to_string(out)?;
        assert_eq!(selected.lines().count(), 2);
        assert!(selected.contains("本地记录,2.000,45.0000,,,,"));
        Ok(())
    }
    #[test]
    fn invalid_journals_are_rejected() -> Result<()> {
        let dir = Fixture::new();
        let path = dir.0.join("bad.jsonl");
        for body in [
            "",
            "{}",
            "{\"Product\":\"PerfTest\"}\n{\"Seconds\":2}\n{\"Seconds\":1}",
            "{\"Product\":\"ChargeTest\"}\n{bad}\n{\"Seconds\":1}",
        ] {
            fs::write(&path, body)?;
            assert!(load(&path).is_err());
        }
        Ok(())
    }

    #[test]
    #[ignore = "supply explicit read-only journal paths in XPIN_TEST_INPUTS"]
    fn inspect_local_journal() -> Result<()> {
        let files = std::env::var_os("XPIN_TEST_INPUTS").context("XPIN_TEST_INPUTS")?;
        for path in std::env::split_paths(&files) {
            let original = fs::read(&path)?;
            let mut s = load(&path)?;
            let prefix = s
                .line
                .rows
                .iter()
                .take(4)
                .map(|p| p.frame_count)
                .collect::<Vec<_>>();
            println!(
                "mode={:?} rows={} prefix={prefix:?} first_low={:?}",
                s.mode,
                s.line.rows.len(),
                s.line.totals.first_low
            );
            let start = s.line.totals.clone();
            s.line.set_selection(Some((0., s.line.end() / 3.)));
            s.line.cut();
            s.line.undo();
            assert_eq!(start.n, s.line.totals.n);
            assert_eq!(start.low, s.line.totals.low);
            assert_eq!(fs::read(&path)?, original);
            let bytes = if s.mode == Mode::Perf {
                performance_sheet(&s)?
            } else {
                charge_table(&s)?
            };
            assert!(!bytes.is_empty());
        }
        Ok(())
    }
}
