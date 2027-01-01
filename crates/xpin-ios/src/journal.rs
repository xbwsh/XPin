//! JSONL writer for the native host. Windows' multi-platform host writes the
//! same schema. Create the file lazily, flush every row and never truncate it.
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    fs::{self, File},
    io::Write,
    path::PathBuf,
    time::{Instant, SystemTime, UNIX_EPOCH},
};
use xpin_core::files;

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}

pub struct Journal {
    path: PathBuf,
    header: Value,
    started: i64,
    writer: Option<File>,
    segment: u64,
    origin: f64,
    since: Instant,
    last: f64,
    count: usize,
}
impl Journal {
    pub fn new(dir: PathBuf, name: &str, wireless: bool, perf: bool, bundle: &str) -> Self {
        let started = now_ms();
        let path = dir.join(format!(
            "{}-{}.jsonl",
            started,
            uuid::Uuid::new_v4().simple()
        ));
        let header = json!({"Schema":1,"Source":"XPin","Product":if perf {"PerfTest"}else{"ChargeTest"},
            "Platform":"iOS","Name":name,"Wireless":wireless,"Target":if perf {bundle}else{""},
            "Started":format!("/Date({started})/")});
        Self {
            path,
            header,
            started,
            writer: None,
            segment: 0,
            origin: 0.,
            since: Instant::now(),
            last: 0.,
            count: 0,
        }
    }

    pub fn begin(&mut self, run: u64) -> Value {
        self.segment += 1;
        self.since = Instant::now();
        json!({"run":run,"file":self.path,"started":self.started})
    }

    pub fn pause(&mut self) {
        self.origin = (self.origin + self.since.elapsed().as_secs_f64()).max(self.last);
    }

    pub fn append(&mut self, mut row: Value) -> Result<Option<Value>> {
        let elapsed = self.since.elapsed().as_secs_f64();
        let time = self.origin + row["DeviceSeconds"].as_f64().unwrap_or(elapsed);
        ensure!(
            time.is_finite() && time >= self.last,
            "iOS 采样时间发生倒退"
        );
        row["Seconds"] = time.into();
        row["UtcMs"] = (now_ms() + ((time - self.origin - elapsed) * 1000.).round() as i64).into();
        row["Segment"] = self.segment.into();
        if row["Battery"].is_number() && self.header["Product"] == "ChargeTest" {
            row["BatterySeconds"] = time.into();
        }
        let (_, sample) = files::parse_sample(&row, self.count, self.last, true)?;
        if sample.gap {
            return Ok(None);
        }
        if self.writer.is_none() {
            let dir = self.path.parent().context("缺少本地记录目录")?;
            fs::create_dir_all(dir).context("无法创建本地记录目录")?;
            let mut file = File::create_new(&self.path).context("无法创建本地记录")?;
            writeln!(file, "{}", self.header)?;
            self.writer = Some(file);
        }
        let file = self.writer.as_mut().unwrap();
        writeln!(file, "{row}").context("无法保存本地记录，请检查剩余空间")?;
        file.flush()?;
        self.count += 1;
        self.last = time;
        Ok(Some(row))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn both_workspaces_replay_native_journals_without_phantom_or_pause_samples() {
        let dest = std::env::temp_dir().join(format!("XPin 记录 {}", uuid::Uuid::new_v4()));
        for perf in [true, false] {
            let mut log = Journal::new(dest.clone(), "手机", true, perf, "com.example.test");
            let meta = log.begin(8);
            assert_eq!(meta["run"], 8);
            assert!(log.append(json!({"Note":"准备中"})).unwrap().is_none());
            assert!(!log.path.exists());
            let row = if perf {
                json!({"DeviceSeconds":1.0,"Cpu":24.,"Fps":50.,"FrameMs":vec![20.;100]})
            } else {
                json!({"Battery":0,"Note":"充电中"})
            };
            log.append(row.clone()).unwrap();
            if perf {
                assert!(log.append(json!({"DeviceSeconds":0.5,"Cpu":26.})).is_err());
            }
            log.pause();
            assert_eq!(log.begin(8), meta);
            log.append(row).unwrap();
            let path = log.path.clone();
            drop(log);
            let replay = files::load(&path).unwrap();
            assert_eq!(replay.line.rows.len(), 2);
            assert_eq!(replay.line.rows[1].segment, 2);
            assert_eq!(replay.device, "手机");
            assert!(replay.wireless);
            if perf {
                assert_eq!(replay.line.totals.frames, 200);
                assert_eq!(replay.line.totals.low, Some(50.));
            } else {
                assert_eq!(replay.line.totals.last_level, Some(0.));
                assert!(replay.line.rows[0].battery_seconds.is_some());
            }
            fs::remove_file(path).unwrap();
        }
        fs::remove_dir(dest).unwrap();
    }
}
