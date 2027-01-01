//! Shared, short-lived iOS collector. The desktop owns the control pipe.
//! No pairing material, response plists or per-device logs are written here.
mod archive;
#[cfg(target_os = "macos")]
mod bonjour;
mod charge;
mod developer;
mod device;
mod dtx;
mod frames;
mod graphics;
mod host;
mod image;
mod journal;
mod power;
mod sample;

use anyhow::{Result, bail, ensure};
use serde_json::{Value, json};
use std::{
    env,
    io::{self, BufRead, Write},
    process::ExitCode,
    sync::Arc,
    time::Duration,
};
use tokio::{sync::mpsc, time::timeout};

type Provider = Arc<dyn idevice::provider::IdeviceProvider>;
type Sink<'a> = dyn FnMut(Value) -> Result<()> + 'a;

async fn within<T>(
    seconds: u64,
    operation: &str,
    work: impl Future<Output = Result<T>>,
) -> Result<T> {
    timeout(Duration::from_secs(seconds), work)
        .await
        .map_err(|_| anyhow::anyhow!("{operation}超时，请检查设备连接后重试"))?
}

fn emit(value: Value) -> Result<()> {
    let mut out = io::stdout().lock();
    serde_json::to_writer(&mut out, &value)?;
    out.write_all(b"\n")?;
    out.flush()?;
    Ok(())
}

// A blocking stdin reader owned by the process, never by the Tokio executor.
// Disconnect drops the sender and cancels the in-flight session even at setup.
fn input() -> mpsc::Receiver<String> {
    let (tx, rx) = mpsc::channel(16);
    std::thread::spawn(move || {
        for line in io::stdin().lock().lines().map_while(Result::ok) {
            if line.len() > 32768 || tx.blocking_send(line).is_err() {
                break;
            }
        }
    });
    rx
}

async fn charge_session(target: &str) -> Result<()> {
    let mut rx = input();
    let mut phone = within(10, "连接 iOS 电池服务", device::open(target)).await?;
    emit(json!({"Ready":true}))?;
    while let Some(line) = rx.recv().await {
        ensure!(
            line.trim_start_matches('\u{feff}').trim() == "read",
            "无法识别电量请求"
        );
        emit(charge::read(&mut phone.lockdown).await?)?;
    }
    Ok(())
}

// Preserve operational messages. Do not expose dependency errors containing
// raw device properties, pairing data or remote service responses.
fn message(error: &anyhow::Error) -> String {
    let text = error.to_string();
    if text.chars().any(|c| ('\u{3400}'..='\u{9fff}').contains(&c)) {
        text.lines()
            .next()
            .unwrap_or_default()
            .chars()
            .take(220)
            .collect()
    } else {
        "iOS 设备通信中断，请检查连接、解锁设备并确认信任这台电脑。".into()
    }
}

async fn prepare(target: &str) -> Result<()> {
    within(125, "准备开发者映像", async {
        let mut phone = device::open(target).await?;
        let _session = developer::instruments(&mut phone, true).await?;
        Ok(())
    })
    .await
}

async fn run(args: &[&str]) -> Result<()> {
    match args {
        ["--stdio"] => {
            tokio::task::LocalSet::new()
                .run_until(host::run(input()))
                .await
        }
        ["check"] | ["--check"] => emit(json!({"Ready":true,"Version":env!("CARGO_PKG_VERSION")})),
        ["scan"] => emit(serde_json::to_value(device::scan().await?)?),
        ["devices"] => {
            let d = device::devices().await?;
            emit(json!({"Usb":d.usb,"Network":d.network}))
        }
        [op, id, route, tail @ ..] => {
            let target = device::target(id, route)?;
            match (*op, tail) {
                ("wifi", []) if *route == "USB" => {
                    let name = device::wifi(&target).await?;
                    emit(json!({"Name":name,"Serial":target}))
                }
                ("info", []) => {
                    let name = within(11, "确认 iOS 设备", async {
                        device::open(&target).await?.name().await
                    })
                    .await?;
                    emit(json!({"Name":name}))
                }
                ("charge", []) => charge_session(&target).await,
                ("apps", []) => emit(
                    json!({"Apps":within(22,"读取 iOS 应用列表",device::apps(&target)).await?}),
                ),
                ("prepare", []) => {
                    prepare(&target).await?;
                    emit(json!({"Ready":true}))
                }
                ("graphics-check", []) => {
                    emit(within(19, "读取 Core Animation", graphics::check(&target)).await?)
                }
                ("sample", [bundle]) => {
                    let mut rx = input();
                    sample::run(
                        &target,
                        bundle,
                        async move {
                            let _ = rx.recv().await;
                        },
                        &mut emit,
                    )
                    .await
                }
                _ => bail!("不支持的 iOS 操作"),
            }
        }
        _ => bail!("请指定有效的 iOS 操作和连接方式"),
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    let args: Vec<_> = env::args().skip(1).collect();
    let args: Vec<_> = args.iter().map(String::as_str).collect();
    // In IPC mode a structured error is a valid response. CLI callers also
    // get a failing exit code so they can use the helper in shell scripts.
    let ipc = args.first() == Some(&"--ipc");
    if let Err(error) = run(&args[usize::from(ipc)..]).await {
        let sent = emit(json!({"Error":message(&error)}));
        if !ipc || sent.is_err() {
            return ExitCode::FAILURE;
        }
    }
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn invalid_request_and_timeout_return_localized_errors() {
        assert!(run(&["charge", "bad", "USB"]).await.is_err());
        assert!(
            run(&["sample", "00008110-00012345067890AB", "USB", "--bad"])
                .await
                .is_err()
        );
        let error = within::<()>(0, "设备测试", std::future::pending())
            .await
            .unwrap_err();
        assert!(message(&error).contains("设备测试超时"));
        assert!(!message(&anyhow::anyhow!("private diagnostic")).contains("private"));
    }
}
