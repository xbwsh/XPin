//! Process boundary between GPUI and the desktop collectors. All pipe I/O runs
//! outside the UI thread. Each operation and every sample carries a request ID.
pub mod apple;

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    io::{BufRead, BufReader, Write},
    process::{Child, Command, Stdio},
    sync::mpsc::{self, Receiver, SyncSender, TryRecvError, TrySendError},
    thread,
    time::{Duration, Instant},
};

#[derive(Default, Serialize)]
pub struct Request {
    pub id: u64,
    pub op: &'static str,
    pub mode: &'static str,
    pub key: String,
    pub wireless: bool,
    pub run: u64,
    pub platform: &'static str,
    pub address: String,
    pub code: String,
    pub confirmation: String,
    pub target: String,
    pub layer: String,
    pub meter: String,
    pub recorder: bool,
    pub save: bool,
}

impl Request {
    pub fn new(op: &'static str) -> Self {
        Self {
            op,
            ..Self::default()
        }
    }
}

#[derive(Deserialize)]
pub struct Event {
    pub id: u64,
    pub op: String,
    pub mode: String,
    pub key: String,
    pub kind: String,
    pub data: Value,
    pub message: String,
}

#[derive(Deserialize, Clone, Debug)]
pub struct Phone {
    pub key: String,
    pub name: String,
    pub platform: String,
    pub usb: bool,
    pub wifi: bool,
}

#[derive(Deserialize, Default)]
pub struct Discovery {
    #[serde(default)]
    pub preferred: String,
    pub phones: Vec<Phone>,
    pub notices: Vec<String>,
    pub recorder: bool,
    pub adb: bool,
    #[serde(default)]
    pub adb_bundled: bool,
    pub hdc: bool,
    pub apple: bool,
    #[serde(default)]
    pub apple_provider: String,
    #[serde(default)]
    pub failed: Vec<String>,
}

#[derive(Deserialize, Clone)]
pub struct Meter {
    pub key: String,
    pub name: String,
}

pub struct Bridge {
    child: Child,
    tx: Option<SyncSender<Vec<u8>>>,
    rx: Receiver<Result<Event>>,
    sequence: u64,
}

impl Bridge {
    pub fn start() -> Result<Self> {
        let name = if cfg!(windows) {
            "XPin.Capture.exe"
        } else if cfg!(target_os = "macos") {
            "xpin-ios"
        } else {
            bail!("当前系统尚未接入设备采集");
        };
        let exe = std::env::current_exe()?.with_file_name(name);
        Self::spawn(Command::new(exe))
    }

    pub fn spawn(mut cmd: Command) -> Result<Self> {
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        }
        let mut child = cmd
            .arg("--stdio")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .context("无法启动设备采集程序，请检查 XPin 是否完整")?;
        let mut input = child.stdin.take().unwrap();
        let output = BufReader::new(child.stdout.take().unwrap());
        let (tx, requests) = mpsc::sync_channel::<Vec<u8>>(32);
        let (events, rx) = mpsc::sync_channel(512);
        thread::spawn(move || {
            for bytes in requests {
                if input.write_all(&bytes).is_err() || input.flush().is_err() {
                    break;
                }
            }
            // EOF tells the helper to cancel all sessions and close journal handles.
        });
        thread::spawn(move || {
            for line in output.lines() {
                let event = line.map_err(anyhow::Error::from).and_then(|line| {
                    serde_json::from_str::<Event>(&line).context("设备采集程序返回了无法识别的消息")
                });
                let failed = event.is_err();
                if events.send(event).is_err() || failed {
                    break;
                }
            }
        });
        Ok(Self {
            child,
            tx: Some(tx),
            rx,
            sequence: 0,
        })
    }

    pub fn send(&mut self, mut r: Request) -> Result<u64> {
        self.sequence += 1;
        r.id = self.sequence;
        let mut bytes = serde_json::to_vec(&r)?;
        if bytes.len() > 32768 {
            bail!("参数太长，请检查输入");
        }
        bytes.push(b'\n');
        match self.tx.as_ref().unwrap().try_send(bytes) {
            Ok(()) => Ok(r.id),
            Err(TrySendError::Full(_)) => bail!("请求过多，请稍后再试"),
            Err(TrySendError::Disconnected(_)) => bail!("采集进程已退出，请重新查找设备"),
        }
    }

    pub fn poll(&self) -> Result<Option<Event>> {
        match self.rx.try_recv() {
            Ok(event) => event.map(Some),
            Err(TryRecvError::Empty) => Ok(None),
            Err(TryRecvError::Disconnected) => {
                bail!("采集进程已退出，已保留收到的数据。请重新查找设备")
            }
        }
    }
}

impl Drop for Bridge {
    fn drop(&mut self) {
        drop(self.tx.take());
        // GPUI can exit immediately after this callback. Allow the helper to
        // finish shutting down the camera and optional phone-side worker.
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            while self.rx.try_recv().is_ok() {}
            if self.child.try_wait().ok().flatten().is_some() {
                return;
            }
            if Instant::now() >= deadline {
                let _ = self.child.kill();
                let _ = self.child.wait();
                return;
            }
            thread::sleep(Duration::from_millis(20));
        }
    }
}
