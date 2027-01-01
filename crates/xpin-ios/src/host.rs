//! GPUI stdio transport for macOS. Uses exactly the same device, lockdown,
//! DTX and sample code as the individual commands consumed by XPin.Capture.
use crate::{charge, device, emit, journal::Journal, message, prepare, sample, within};
use anyhow::{Context, Result, bail, ensure};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    cell::RefCell,
    collections::HashMap,
    rc::Rc,
    time::{Duration, Instant},
};
use tokio::{
    sync::{mpsc, oneshot},
    task::JoinHandle,
    time::{MissedTickBehavior, interval},
};
use xpin_core::files;

#[derive(Default, Deserialize, Clone)]
#[serde(default)]
struct Request {
    id: u64,
    op: String,
    key: String,
    mode: String,
    wireless: bool,
    run: u64,
    target: String,
    meter: String,
}

impl Request {
    fn send(&self, kind: &str, data: Value, msg: &str) -> Result<()> {
        emit(
            json!({"id":self.id,"op":self.op,"mode":self.mode,"key":self.key,"kind":kind,"data":data,"message":msg}),
        )
    }
}

struct Recording {
    start: Request,
    target: String,
    journal: Rc<RefCell<Journal>>,
    worker: Option<(oneshot::Sender<()>, JoinHandle<()>)>,
}

impl Recording {
    fn resume(&mut self, request: &Request) -> Result<()> {
        ensure!(self.worker.is_none(), "设备已在采集中");
        let start = self.start.clone();
        let journal = self.journal.clone();
        let target = self.target.clone();
        let (stop, closed) = oneshot::channel();
        request.send(
            if request.op == "start" {
                "started"
            } else {
                "resumed"
            },
            journal.borrow_mut().begin(start.id),
            "",
        )?;
        let worker = tokio::task::spawn_local(async move {
            let mut last = Instant::now();
            let mut publish = |row: Value| {
                if last.elapsed() > Duration::from_secs(45) {
                    bail!("连续 45 秒未收到有效数据，采集已停止");
                }
                if let Some(status) = row["Status"].as_str() {
                    return start.send("waiting", Value::Null, status);
                }
                let note = row["Note"]
                    .as_str()
                    .unwrap_or("正在等待有效数据")
                    .to_string();
                if let Some(data) = journal.borrow_mut().append(row)? {
                    last = Instant::now();
                    start.send("sample", data, "")
                } else {
                    start.send("waiting", Value::Null, &note)
                }
            };
            let result = if start.mode == "perf" {
                sample::run(
                    &target,
                    &start.target,
                    async move {
                        let _ = closed.await;
                    },
                    &mut publish,
                )
                .await
            } else {
                tokio::select! {
                    biased;
                    _=closed=>Ok(()),
                    result=charge_loop(&target,&mut publish)=>result,
                }
            };
            if let Err(e) = result {
                let _ = start.send("failed", json!({"run":start.id}), &message(&e));
            }
        });
        self.worker = Some((stop, worker));
        Ok(())
    }

    async fn pause(&mut self) -> Result<()> {
        if let Some((stop, task)) = self.worker.take() {
            let _ = stop.send(());
            task.await.context("iOS 采集任务中断")?;
            self.journal.borrow_mut().pause();
        }
        Ok(())
    }
}

async fn charge_loop(target: &str, sink: &mut crate::Sink<'_>) -> Result<()> {
    let mut phone = within(10, "连接 iOS 电池服务", device::open(target)).await?;
    let mut ticks = interval(Duration::from_secs(1));
    ticks.set_missed_tick_behavior(MissedTickBehavior::Skip);
    loop {
        ticks.tick().await;
        sink(charge::read(&mut phone.lockdown).await?)?;
    }
}

#[derive(Default)]
struct Host {
    // Stable in-process aliases. Neither filenames nor UI events contain a UDID.
    aliases: HashMap<String, String>,
    phones: HashMap<String, device::DiscoveredPhone>,
    sessions: HashMap<u64, Recording>,
    preparation: Option<(String, JoinHandle<()>)>,
}
impl Host {
    fn busy(&self, key: &str) -> bool {
        self.sessions.values().any(|s| s.start.key == key)
    }

    async fn scan(&mut self, r: &Request) -> Result<()> {
        let (scan, failed) = match device::scan().await {
            Ok(scan) => (scan, vec![]),
            Err(e) => {
                let mut scan = device::Scan::default();
                scan.notices.insert(format!("iOS · {}", message(&e)));
                (scan, vec!["iOS"])
            }
        };
        self.phones.clear();
        let mut listed = vec![];
        for p in scan.phones {
            let key = self
                .aliases
                .entry(p.serial.clone())
                .or_insert_with(|| uuid::Uuid::new_v4().to_string())
                .clone();
            listed
                .push(json!({"key":key,"name":p.name,"usb":p.usb,"wifi":p.wifi,"platform":"iOS"}));
            self.phones.insert(key, p);
        }
        r.send(
            "devices",
            json!({"phones":listed,"apple":failed.is_empty(),"apple_provider":"xpin-ios",
            "notices":scan.notices,"failed":failed,"adb":false,"hdc":false,"recorder":false}),
            "",
        )
    }

    async fn control(&mut self, r: &Request) -> Result<()> {
        let s = self.sessions.get_mut(&r.run).context("采集任务已结束")?;
        ensure!(
            s.start.key == r.key && s.start.mode == r.mode,
            "设备身份或测试类型不符"
        );
        if r.op == "resume" {
            return s.resume(r);
        }
        s.pause().await?;
        if r.op == "stop" {
            self.sessions.remove(&r.run);
        }
        r.send(
            if r.op == "stop" { "stopped" } else { "paused" },
            json!({"run":r.run}),
            "",
        )
    }

    async fn handle(&mut self, r: &Request) -> Result<()> {
        self.sessions.retain(|_, s| {
            s.worker
                .as_ref()
                .is_none_or(|(_, task)| !task.is_finished())
        });
        match r.op.as_str() {
            "scan" => return self.scan(r).await,
            "pause" | "resume" | "stop" => return self.control(r).await,
            "meters" => return r.send("meters", json!([]), ""),
            "connect" | "pair" | "thermal" | "thermal_stop" => {
                bail!("当前 macOS 采集程序支持 iPhone 和 iPad")
            }
            _ => {}
        }
        let phone = self.phones.get(&r.key).context("请重新查找并选择设备")?;
        if let Some((key, task)) = &self.preparation
            && !task.is_finished()
            && (key == &r.key || r.op == "prepare_ios")
        {
            bail!("开发者映像正在准备中，请稍候");
        }
        let target = phone.target(r.wireless)?;
        match r.op.as_str() {
            "wifi" | "usb" => {
                ensure!(!self.busy(&r.key), "请先结束测试再切换连接");
                let wifi = r.op == "wifi";
                if wifi {
                    ensure!(!r.wireless, "请先连接 USB 设备");
                    device::wifi(&phone.serial).await?;
                } else {
                    let route = device::target(&phone.serial, "USB")?;
                    within(11, "验证设备连接", device::open(&route)).await?;
                }
                let p = self.phones.get_mut(&r.key).unwrap();
                if wifi {
                    p.wifi = true;
                } else {
                    p.usb = true;
                }
                r.send("route", json!({"wireless":wifi}), "")
            }
            "apps" => r.send(
                "apps",
                json!(within(22, "读取 iOS 应用列表", device::apps(&target)).await?),
                "",
            ),
            "prepare_ios" => {
                ensure!(!self.busy(&r.key), "请先结束这台设备上的测试");
                let request = r.clone();
                let task = tokio::task::spawn_local(async move {
                    let _ = match prepare(&target).await {
                        Ok(()) => request.send(
                            "ios_ready",
                            Value::Null,
                            "开发者映像已就绪，可以开始性能采集。",
                        ),
                        Err(e) => request.send("error", Value::Null, &message(&e)),
                    };
                });
                self.preparation = Some((r.key.clone(), task));
                Ok(())
            }
            "start" => {
                ensure!(
                    matches!(r.mode.as_str(), "perf" | "charge") && r.meter.is_empty(),
                    "无效的 iOS 测试配置"
                );
                ensure!(
                    !self
                        .sessions
                        .values()
                        .any(|s| s.start.key == r.key && s.start.mode == r.mode),
                    "设备已在采集中"
                );
                let perf = r.mode == "perf";
                ensure!(!perf || device::valid_bundle(&r.target), "请选择 iOS 应用");
                let dir = files::sessions_dir().context("未找到本地记录目录")?;
                let journal = Journal::new(dir, &phone.name, r.wireless, perf, &r.target);
                let mut s = Recording {
                    start: r.clone(),
                    target,
                    journal: Rc::new(RefCell::new(journal)),
                    worker: None,
                };
                s.resume(r)?;
                self.sessions.insert(r.id, s);
                Ok(())
            }
            _ => bail!("这项操作不适用于 iOS 设备"),
        }
    }
}

pub async fn run(mut input: mpsc::Receiver<String>) -> Result<()> {
    let mut host = Host::default();
    let mut previous = 0;
    while let Some(line) = input.recv().await {
        let r: Request = serde_json::from_str(&line).context("无效的采集请求")?;
        if r.op == "quit" {
            break;
        }
        ensure!(r.id > previous && !r.op.is_empty(), "无效的采集请求序号");
        previous = r.id;
        if let Err(error) = host.handle(&r).await {
            r.send("error", Value::Null, &message(&error))?;
        }
    }
    if let Some((_, task)) = host.preparation.take() {
        task.abort();
    }
    for (_, mut recording) in host.sessions.drain() {
        recording.pause().await?;
    }
    Ok(())
}
