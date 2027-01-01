#[cfg(target_os = "macos")]
use crate::bonjour;
use crate::{Provider, within};
use anyhow::{Context, Result, bail, ensure};
use idevice::{
    IdeviceService,
    installation_proxy::InstallationProxyClient,
    lockdown::LockdownClient,
    usbmuxd::{Connection, UsbmuxdAddr, UsbmuxdDevice},
};
use serde_json::{Value, json};
use std::{collections::BTreeSet, sync::Arc, time::Duration};
use tokio::{task::JoinHandle, time::timeout};

#[cfg(target_os = "macos")]
use {
    idevice::{heartbeat::HeartbeatClient, provider::TcpProvider},
    std::net::Ipv4Addr,
    tokio::task::JoinSet,
};

const LABEL: &str = "XPin";
const TRUST: &str = "请解锁 iPhone 并选择「信任此电脑」";

pub struct Phone {
    pub provider: Provider,
    pub version: String,
    pub serial: String,
    pub lockdown: LockdownClient,
    legacy: bool,
    heartbeat: Option<JoinHandle<()>>,
}

impl Drop for Phone {
    fn drop(&mut self) {
        if let Some(task) = self.heartbeat.take() {
            task.abort();
        }
    }
}

impl Phone {
    async fn trust(provider: Provider, serial: &str) -> Result<Self> {
        let mut lockdown = LockdownClient::connect(&*provider).await?;
        let pair = provider.get_pairing_file().await.context(TRUST)?;
        let legacy = lockdown.start_session(&pair).await.context(TRUST)?;
        let id = lockdown.get_value(Some("UniqueDeviceID"), None).await?;
        ensure!(
            matches_serial(id.as_string(), serial),
            "iOS 设备身份发生变化，请重新查找"
        );
        let version = lockdown
            .get_value(Some("ProductVersion"), None)
            .await?
            .into_string()
            .context("无法读取 iOS 系统版本")?;
        Ok(Self {
            provider,
            version,
            serial: canonical(serial).context("无效的 iOS 设备标识")?,
            lockdown,
            legacy,
            heartbeat: None,
        })
    }

    pub async fn name(&mut self) -> Result<String> {
        let product = self
            .lockdown
            .get_value(Some("ProductType"), None)
            .await?
            .into_string()
            .context("未能读取 iOS 设备型号")?;
        ensure!(
            product.starts_with("iPhone") || product.starts_with("iPad"),
            "仅支持 iPhone 或 iPad"
        );
        let name = self
            .lockdown
            .get_value(Some("DeviceName"), None)
            .await?
            .into_string()
            .unwrap_or_default();
        let name: String = name.chars().filter(|c| !c.is_control()).take(100).collect();
        Ok(if name.trim().is_empty() {
            product
        } else {
            name.trim().to_owned()
        })
    }

    // Start short-lived services on the already authenticated session. Using
    // S::connect here opens a separate lockdown session for every small request.
    async fn service<S: IdeviceService>(&mut self) -> Result<S> {
        let (port, ssl) = self.lockdown.start_service(S::service_name()).await?;
        let mut connection = self.provider.connect(port).await?;
        if ssl {
            let pair = self.provider.get_pairing_file().await?;
            connection.start_session(&pair, self.legacy).await?;
        }
        Ok(S::from_stream(connection).await?)
    }

    // usbmuxd handles its own heartbeats. Start just one for a direct LAN
    // session, never for background discovery or for each auxiliary service.
    #[cfg(target_os = "macos")]
    async fn keep_alive(&mut self) -> Result<()> {
        let mut client = self.service::<HeartbeatClient>().await?;
        self.heartbeat = Some(tokio::spawn(async move {
            let mut interval = 15;
            while let Ok(next) = client.get_marco(interval).await {
                if client.send_polo().await.is_err() {
                    break;
                }
                interval = next.saturating_add(5).max(15);
            }
        }));
        Ok(())
    }
}

/// Modern identifiers may arrive without a dash from the Windows mux.
/// Normalize for comparisons only. Keep the mux spelling for pairing records.
pub fn canonical(value: &str) -> Option<String> {
    if !value.is_ascii() {
        return None;
    }
    let hex = |s: &str| s.bytes().all(|b| b.is_ascii_hexdigit());
    match value.len() {
        40 if hex(value) => Some(value.to_ascii_lowercase()),
        24 | 25 => {
            let (prefix, suffix) = value.split_at(8);
            let suffix = suffix.strip_prefix('-').unwrap_or(suffix);
            (hex(prefix) && suffix.len() == 16 && hex(suffix))
                .then(|| format!("{prefix}-{suffix}").to_ascii_uppercase())
        }
        _ => None,
    }
}

pub fn matches_serial(observed: Option<&str>, wanted: &str) -> bool {
    observed
        .and_then(canonical)
        .is_some_and(|id| Some(id) == canonical(wanted))
}

pub fn target(serial: &str, route: &str) -> Result<String> {
    let id = canonical(serial).context("无效的 iOS 设备标识")?;
    match route {
        "USB" => Ok(id),
        "Network" => Ok(format!("wifi:{id}")),
        _ => bail!("无效的 iOS 连接方式"),
    }
}

fn key(d: &UsbmuxdDevice) -> Option<String> {
    let id = canonical(&d.udid)?;
    match d.connection_type {
        Connection::Usb => Some(id),
        Connection::Network(_) => Some(format!("wifi:{id}")),
        _ => None,
    }
}

#[derive(Default, Debug)]
pub struct Routes {
    pub usb: BTreeSet<String>,
    pub network: BTreeSet<String>,
}

fn routes(devices: &[UsbmuxdDevice]) -> Routes {
    let mut result = Routes::default();
    for id in devices.iter().filter_map(key) {
        if let Some(id) = id.strip_prefix("wifi:") {
            result.network.insert(id.to_owned());
        } else {
            result.usb.insert(id);
        }
    }
    result
}

pub async fn devices() -> Result<Routes> {
    let devices = within(5, "查找 iOS 设备", mux()).await?;
    Ok(routes(&devices))
}

fn wifi_route(available: &Routes, serial: &str, allow_bonjour: bool) -> Result<String> {
    ensure!(
        available.usb.contains(serial),
        "未找到原来的 iPhone 或 iPad，请连接 USB 并信任这台电脑。"
    );
    ensure!(
        allow_bonjour || available.network.contains(serial),
        "未找到这台设备的 Wi-Fi 连接，请先启用 Wi-Fi 同步并确认处于同一局域网。"
    );
    target(serial, "Network")
}

/// Explicit USB to Wi-Fi switch. A different paired phone on the LAN is
/// never an acceptable substitute. open_route verifies the live identity.
pub async fn wifi(serial: &str) -> Result<String> {
    within(15, "验证 iOS 无线连接", async {
        let snapshot = within(4, "查找 iOS 设备", mux()).await?;
        let route = wifi_route(&routes(&snapshot), serial, cfg!(target_os = "macos"))?;
        open_route(&route, &snapshot).await?.name().await
    })
    .await
}

async fn mux() -> Result<Vec<UsbmuxdDevice>> {
    let mut mux = UsbmuxdAddr::default()
        .connect(1)
        .await
        .context("无法连接 Apple 移动设备服务，请在「连接诊断」中查看 iOS 状态")?;
    mux.get_devices()
        .await
        .context("无法读取 Apple 移动设备列表")
}

async fn by_mux(d: &UsbmuxdDevice) -> Result<Phone> {
    Phone::trust(
        Arc::new(d.to_provider(UsbmuxdAddr::default(), LABEL)),
        &d.udid,
    )
    .await
}

#[cfg(target_os = "macos")]
async fn direct(ip: Ipv4Addr, allowed: &BTreeSet<String>) -> Result<Option<(String, Phone)>> {
    // iOS can hide the serial and use a private Wi-Fi MAC until StartSession.
    // Offer only existing system records for the requested phones. Never pair,
    // prompt, or accept a different device returned by a stale advertisement.
    for id in allowed {
        let Ok(pairing_file) = UsbmuxdAddr::default()
            .connect(1)
            .await?
            .get_pair_record(id)
            .await
        else {
            continue;
        };
        let provider = Arc::new(TcpProvider {
            addr: ip.into(),
            scope_id: None,
            pairing_file,
            label: LABEL.into(),
        });
        if let Ok(phone) = Phone::trust(provider, id).await {
            return Ok(Some((id.clone(), phone)));
        }
    }
    Ok(None)
}

#[cfg(target_os = "macos")]
type LanJobs = JoinSet<Result<Option<(String, Phone)>>>;

#[cfg(target_os = "macos")]
async fn lan_jobs(allowed: BTreeSet<String>) -> Result<LanJobs> {
    let mut jobs = JoinSet::new();
    if allowed.is_empty() {
        return Ok(jobs);
    }
    let slots = Arc::new(tokio::sync::Semaphore::new(4));
    for ips in bonjour::targets().await? {
        let slots = slots.clone();
        let ids = allowed.clone();
        jobs.spawn(async move {
            let _slot = slots.acquire().await?;
            let mut timed_out = false;
            for ip in ips {
                match timeout(Duration::from_secs(2), direct(ip, &ids)).await {
                    Ok(Ok(Some(found))) => return Ok(Some(found)),
                    Ok(Ok(None)) => (),
                    _ => timed_out = true,
                }
            }
            ensure!(!timed_out, "iPhone 无线连接超时");
            Ok(None)
        });
    }
    Ok(jobs)
}

#[cfg(target_os = "macos")]
async fn on_lan(serial: &str) -> Result<Phone> {
    let mut jobs = lan_jobs(BTreeSet::from([serial.to_owned()])).await?;
    while let Some(job) = jobs.join_next().await {
        if let Ok(Ok(Some((_, phone)))) = job {
            return Ok(phone);
        }
    }
    bail!("未找到 iPhone，请检查无线连接和信任状态")
}

pub async fn open(target: &str) -> Result<Phone> {
    let devices = within(4, "查找 iOS 设备", mux()).await?;
    open_route(target, &devices).await
}

async fn open_route(target: &str, devices: &[UsbmuxdDevice]) -> Result<Phone> {
    let found = within(4, "连接 iOS 设备", async {
        let d = devices
            .iter()
            .find(|d| key(d).as_deref() == Some(target))
            .context("所选的 iOS 连接已断开，请重新查找")?;
        by_mux(d).await
    })
    .await;
    #[cfg(target_os = "macos")]
    if found.is_err()
        && let Some(id) = target.strip_prefix("wifi:")
    {
        // Only a known, paired identity may use the macOS Bonjour fallback.
        let mut phone = within(5, "连接 iOS 无线设备", on_lan(id)).await?;
        phone.keep_alive().await?;
        return Ok(phone);
    }
    found
}

async fn describe(mut phone: Phone, preflight: bool) -> Result<(String, Option<&'static str>)> {
    let name = phone.name().await?;
    // An unavailable developer service must never hide a paired phone from
    // the charge workspace. Run the read-only check just once per identity.
    let note = if preflight {
        timeout(
            Duration::from_secs(2),
            crate::developer::preflight(&mut phone),
        )
        .await
        .ok()
        .and_then(Result::ok)
        .flatten()
    } else {
        None
    };
    Ok((name, note))
}

#[derive(Default, serde::Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct DiscoveredPhone {
    pub serial: String,
    pub name: String,
    pub usb: bool,
    pub wifi: bool,
}

impl DiscoveredPhone {
    pub fn target(&self, wireless: bool) -> Result<String> {
        ensure!(
            if wireless { self.wifi } else { self.usb },
            "所选连接不可用，请重新查找设备"
        );
        target(&self.serial, if wireless { "Network" } else { "USB" })
    }

    fn accept(&mut self, wifi: bool, name: String) {
        if !wifi || self.name.is_empty() {
            self.name = name;
        }
        if wifi {
            self.wifi = true;
        } else {
            self.usb = true;
        }
    }
}

/// The private collector protocol carries serials only as far as the host.
/// Both hosts replace them with per-process aliases before notifying GPUI.
#[derive(Default, serde::Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct Scan {
    pub phones: Vec<DiscoveredPhone>,
    pub notices: BTreeSet<String>,
}

/// Share one mux snapshot across the entire scan. A phone may be reachable
/// via only one of its advertised transports. Authenticate each independently
/// and prefer USB for the name and the single developer-mode probe.
pub async fn scan() -> Result<Scan> {
    let snapshot = Arc::new(within(5, "查找 iOS 设备", mux()).await?);
    let routes = routes(&snapshot);
    let mut jobs = tokio::task::JoinSet::new();
    for serial in routes.usb.union(&routes.network) {
        let available = [routes.usb.contains(serial), routes.network.contains(serial)];
        let mut phone = DiscoveredPhone {
            serial: serial.clone(),
            ..Default::default()
        };
        let snapshot = snapshot.clone();
        jobs.spawn(async move {
            let mut notices = Vec::new();
            for (wifi, available) in [false, true].into_iter().zip(available) {
                if !available {
                    continue;
                }
                let result = within(11, "确认 iOS 设备", async {
                    let route = target(&phone.serial, if wifi { "Network" } else { "USB" })?;
                    let connection = open_route(&route, &snapshot).await?;
                    describe(connection, phone.name.is_empty()).await
                })
                .await;
                match result {
                    Ok((name, note)) => {
                        if let Some(note) = note {
                            notices.push(format!("iOS · {name} · {note}"));
                        }
                        phone.accept(wifi, name);
                    }
                    Err(e) => notices.push(format!("iOS · {}", crate::message(&e))),
                }
            }
            (phone, notices)
        });
    }
    let mut scan = Scan::default();
    while let Some(job) = jobs.join_next().await {
        let (phone, notices) = job?;
        scan.notices.extend(notices);
        if phone.usb || phone.wifi {
            scan.phones.push(phone);
        }
    }
    scan.phones.sort_by(|a, b| a.serial.cmp(&b.serial));
    Ok(scan)
}

pub fn valid_bundle(id: &str) -> bool {
    id.len() <= 255
        && id.as_bytes().first().is_some_and(u8::is_ascii_alphanumeric)
        && id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-'))
}

// The library's get_apps requests every Info.plist in full. Ask for only the
// fields consumed by app_list, including the visibility checks for system apps.
fn picker_request(bundle: Option<&str>) -> Value {
    let mut options = json!({
        "ApplicationType": "Any",
        "ReturnAttributes": [
            "CFBundleIdentifier", "CFBundleDisplayName", "CFBundleName",
            "CFBundleShortVersionString", "CFBundleVersion", "CFBundlePackageType",
            "IsPlaceholder", "IsLaunchProhibited", "SBAppIsHidden", "SBAppTags"
        ]
    });
    if let Some(id) = bundle {
        options["BundleIDs"] = json!([id]);
    }
    json!({"Command":"Lookup","ClientOptions":options})
}

async fn picker_entries(
    service: &mut InstallationProxyClient,
    bundle: Option<&str>,
) -> Result<std::collections::HashMap<String, plist::Value>> {
    let mut data = vec![0; 4];
    plist::to_writer_xml(&mut data, &picker_request(bundle))?;
    let length = u32::try_from(data.len() - 4)?;
    data[..4].copy_from_slice(&length.to_be_bytes());
    let channel = &mut service.idevice;
    channel.send_raw(&data).await?;
    let header = channel.read_raw(4).await?;
    let length = u32::from_be_bytes(header.try_into().ok().context("Lookup length")?);
    ensure!(
        (1..=16 * 1024 * 1024).contains(&length),
        "invalid Lookup size"
    );
    let mut result: plist::Dictionary =
        plist::from_bytes(&channel.read_raw(length as usize).await?)?;
    ensure!(!result.contains_key("Error"), "Lookup not supported");
    let entries = result
        .remove("LookupResult")
        .and_then(plist::Value::into_dictionary)
        .context("missing LookupResult")?;
    ensure!(
        bundle.is_some() || !entries.is_empty(),
        "empty LookupResult"
    );
    Ok(entries.into_iter().collect())
}

pub async fn apps(target: &str) -> Result<Vec<String>> {
    let result = if target.starts_with("wifi:") {
        match timeout(Duration::from_secs(6), read_apps(target)).await {
            Ok(Err(error)) if socket_failed(&error) => read_apps(target).await?,
            Ok(result) => result?,
            Err(_) => read_apps(target).await?,
        }
    } else {
        read_apps(target).await?
    };
    let mut apps: Vec<_> = result
        .as_array()
        .context("未读取到 iOS 应用列表")?
        .iter()
        .filter_map(|app| app["id"].as_str())
        .filter(|id| valid_bundle(id))
        .map(str::to_owned)
        .collect();
    apps.sort_unstable();
    Ok(apps)
}

fn socket_failed(error: &anyhow::Error) -> bool {
    matches!(
        error.downcast_ref::<idevice::IdeviceError>(),
        Some(idevice::IdeviceError::Socket(_))
    )
}

async fn read_apps(target: &str) -> Result<Value> {
    let bundle = None;
    let mut phone = open(target).await?;
    let mut service = phone.service::<InstallationProxyClient>().await?;
    let entries = match picker_entries(&mut service, bundle).await {
        Ok(entries) => entries,
        Err(error) if socket_failed(&error) => return Err(error),
        Err(_) => {
            // Preserve support for services without attribute projection.
            let mut legacy = InstallationProxyClient::connect(&*phone.provider).await?;
            let ids = bundle.map(|id| vec![id.to_owned()]);
            match legacy.get_apps(Some("Any"), ids.clone()).await {
                Ok(entries) => entries,
                Err(_) => {
                    let mut user = InstallationProxyClient::connect(&*phone.provider).await?;
                    user.get_apps(Some("User"), ids).await?
                }
            }
        }
    };
    Ok(app_list(entries))
}

fn app_list(entries: std::collections::HashMap<String, plist::Value>) -> Value {
    let mut list = vec![];
    for (id, app) in entries {
        let Some(info) = app.as_dictionary() else {
            continue;
        };
        let text = |k: &str| {
            info.get(k)
                .and_then(plist::Value::as_string)
                .filter(|s| !s.is_empty())
        };
        // Do not expose hidden helper apps, extensions or offloaded stubs.
        // A com.apple prefix alone says nothing about launchability.
        if id.trim().is_empty()
            || ["IsPlaceholder", "IsLaunchProhibited", "SBAppIsHidden"]
                .iter()
                .any(|key| info.get(key).and_then(plist::Value::as_boolean) == Some(true))
            || info
                .get("SBAppTags")
                .and_then(plist::Value::as_array)
                .is_some_and(|tags| tags.iter().any(|tag| tag.as_string() == Some("hidden")))
            || text("CFBundlePackageType").is_some_and(|kind| kind != "APPL")
        {
            continue;
        }
        let name = text("CFBundleDisplayName")
            .or_else(|| text("CFBundleName"))
            .unwrap_or(&id);
        let version = match (text("CFBundleShortVersionString"), text("CFBundleVersion")) {
            (Some(s), Some(b)) if s != b => Some(format!("{s}({b})")),
            (a, b) => a.or(b).map(str::to_owned),
        };
        list.push(json!({"id":id,"name":name,"version":version}));
    }
    Value::Array(list)
}

#[cfg(test)]
#[path = "device_protocol_tests.rs"]
mod protocol_tests;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn switch_requires_the_original_identity_on_each_transport() {
        let serial = "00008110-00012345067890AB";
        let other = "00008110-00012345067890CD";
        let mut seen = Routes::default();
        seen.usb.insert(serial.into());
        assert!(wifi_route(&seen, serial, false).is_err());
        seen.network.insert(other.into());
        assert!(wifi_route(&seen, serial, false).is_err());
        assert!(wifi_route(&seen, other, true).is_err());
        assert_eq!(
            wifi_route(&seen, serial, true).unwrap(),
            format!("wifi:{serial}")
        );
        seen.network.insert(serial.into());
        assert_eq!(
            wifi_route(&seen, serial, false).unwrap(),
            format!("wifi:{serial}")
        );
        let mut phone = DiscoveredPhone {
            serial: serial.into(),
            ..Default::default()
        };
        phone.accept(false, "USB phone".into());
        phone.accept(true, "Wi-Fi alias".into());
        let reply = serde_json::to_value(Scan {
            phones: vec![phone],
            ..Default::default()
        })
        .unwrap();
        assert_eq!(
            reply,
            json!({"Phones":[{"Name":"USB phone","Serial":serial,"Wifi":true,"Usb":true}],"Notices":[]})
        );
    }

    #[test]
    fn picker_retries_socket_errors_only() {
        let lost: idevice::IdeviceError =
            std::io::Error::from(std::io::ErrorKind::BrokenPipe).into();
        assert!(socket_failed(&anyhow::Error::new(lost)));
        assert!(!socket_failed(&anyhow::anyhow!(TRUST)));
        assert!(!socket_failed(&anyhow::anyhow!("device identity mismatch")));
    }

    #[test]
    fn picker_limits_metadata_and_only_targets_the_selected_app() {
        let all = picker_request(None);
        assert!(all["ClientOptions"].get("BundleIDs").is_none());
        let fields = all["ClientOptions"]["ReturnAttributes"].as_array().unwrap();
        for field in [
            "CFBundleName",
            "CFBundleShortVersionString",
            "IsPlaceholder",
            "SBAppTags",
            "SBAppIsHidden",
        ] {
            assert!(fields.iter().any(|s| s == field));
        }
        let one = picker_request(Some("com.example.a-b"));
        assert_eq!(
            one["ClientOptions"]["BundleIDs"],
            json!(["com.example.a-b"])
        );
        assert_eq!(
            one["ClientOptions"]["ReturnAttributes"],
            all["ClientOptions"]["ReturnAttributes"]
        );
    }
    #[test]
    fn app_picker_keeps_real_system_and_user_apps() {
        let entries = [
            (
                "com.apple.Preferences",
                json!({"ApplicationType":"System","CFBundleName":"Settings","CFBundlePackageType":"APPL"}),
            ),
            (
                "com.apple.mobileslideshow",
                json!({"ApplicationType":"System","CFBundleDisplayName":"照片","CFBundleName":"MobileSlideShow"}),
            ),
            (
                "game.test",
                json!({"ApplicationType":"User","CFBundleShortVersionString":"2","CFBundleVersion":"3"}),
            ),
            ("hidden", json!({"SBAppTags":["hidden"]})),
            ("stub", json!({"IsPlaceholder":true})),
            ("blocked", json!({"IsLaunchProhibited":true})),
            ("extension", json!({"CFBundlePackageType":"XPC!"})),
        ];
        let result = app_list(
            entries
                .into_iter()
                .map(|(id, v)| (id.to_string(), serde_json::from_value(v).unwrap()))
                .collect(),
        );
        let apps = result.as_array().unwrap();
        assert_eq!(apps.len(), 3);
        assert!(apps.iter().any(|v| v["name"] == "Settings"));
        assert!(apps.iter().any(|v| v["name"] == "照片"));
        assert!(
            apps.iter()
                .any(|v| v["name"] == "game.test" && v["version"] == "2(3)")
        );
        assert_eq!(app_list(Default::default()), json!([]));
    }

    #[test]
    fn normalize_compare_and_route_without_crossing_phones() {
        const ID: &str = "00008110-00012345067890AB";
        let raw = "0000811000012345067890ab";
        assert!(matches_serial(Some(raw), ID));
        assert!(!matches_serial(None, ""));
        assert!(!matches_serial(Some(&"0".repeat(40)), ID));
        assert_eq!(canonical(&"A".repeat(40)), Some("a".repeat(40)));
        for bad in [
            "not-an-id",
            "1234567-8901234567890abc",
            "壹贰叁肆伍陆柒捌",
            "00008110--0012345067890ab",
        ] {
            assert!(canonical(bad).is_none());
        }
        let device = |id: &str, connection_type| UsbmuxdDevice {
            connection_type,
            udid: id.to_string(),
            device_id: 1,
        };
        let wifi = device(ID, Connection::Network("127.0.0.1".parse().unwrap()));
        let usb = device(raw, Connection::Usb);
        assert_eq!(key(&wifi).unwrap(), target(raw, "Network").unwrap());
        assert_ne!(key(&wifi), key(&usb));
        let all = routes(&[wifi, usb.clone(), usb, device("bad", Connection::Usb)]);
        assert_eq!(all.usb, BTreeSet::from([ID.to_string()]));
        assert_eq!(all.usb, all.network);
        assert!(target(raw, "WiFi").is_err());
        assert!(!valid_bundle("--args") && !valid_bundle("a b") && valid_bundle("com.apple.App-1"));
    }
}
