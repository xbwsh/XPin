//! Match the developer service transport to the OS. Reuse an active DDI and
//! refresh discovery after preparing a missing one. Never replace or unmount it.
use crate::{
    device::{Phone, matches_serial},
    dtx::Dtx,
    image, power,
};
use anyhow::{Context, Result, ensure};
use idevice::{
    IdeviceService, IdeviceSocket, RsdService,
    core_device_proxy::CoreDeviceProxy,
    cryptexd::{self, CryptexInstallRequest, CryptexdClient},
    mobile_image_mounter::ImageMounter,
    rsd::RsdHandshake,
    tcp::handle::AdapterHandle,
    tss::{self, TSSRequest},
};
use plist::{Dictionary, Value};
use sha2::{Digest, Sha384};

const DVT: &str = "com.apple.instruments.dtservicehub";
type Cryptex = CryptexdClient<IdeviceSocket>;

const VERSION_HINT: &str = "性能采集支持 iOS 16.x 或 17.4 及以上，仍可使用充电测试。";
const MODE_HINT: &str = "请在「设置 → 隐私与安全性」中启用开发者模式。";
const IMAGE_HINT: &str = "尚未挂载开发者映像，请在性能页准备映像后重试。";

fn supported(version: &str) -> bool {
    let mut parts = version.split('.');
    matches!(
        (
            parts.next().and_then(|s| s.parse::<u32>().ok()),
            parts.next().and_then(|s| s.parse::<u32>().ok()),
        ),
        (Some(16 | 18..), Some(_)) | (Some(17), Some(4..))
    )
}

async fn developer_mode(phone: &mut Phone) -> Result<bool> {
    let mode = phone
        .lockdown
        .get_value(
            Some("DeveloperModeStatus"),
            Some("com.apple.security.mac.amfi"),
        )
        .await?;
    Ok(power::flag(&mode) == Some(true))
}

// Scanning never connects to an image server, mounts software or changes settings.
pub async fn preflight(phone: &mut Phone) -> Result<Option<&'static str>> {
    if !supported(&phone.version) {
        return Ok(Some(VERSION_HINT));
    }
    if !developer_mode(phone).await? {
        return Ok(Some(MODE_HINT));
    }
    // A Cryptex DDI need not appear in MobileImageMounter. Check the
    // advertised Instruments service when actually opening that tunnel.
    if phone
        .version
        .split('.')
        .next()
        .and_then(|v| v.parse::<u32>().ok())
        .is_some_and(|v| v >= 27)
    {
        return Ok(None);
    }
    let mut mount = ImageMounter::connect(&*phone.provider).await?;
    let kind = if phone.version.starts_with("16.") {
        "Developer"
    } else {
        "Personalized"
    };
    match mount.lookup_image(kind).await {
        Ok(_) => Ok(None),
        Err(idevice::IdeviceError::NotFound) => Ok(Some(IMAGE_HINT)),
        Err(e) => Err(e.into()),
    }
}

pub async fn instruments(phone: &mut Phone, allow_prepare: bool) -> Result<Dtx> {
    ensure!(supported(&phone.version), VERSION_HINT);
    let major = phone
        .version
        .split('.')
        .next()
        .context(VERSION_HINT)?
        .parse::<u32>()?;
    ensure!(developer_mode(phone).await?, MODE_HINT);
    if major == 16 {
        return legacy(phone, allow_prepare).await;
    }
    let (mut handle, mut rsd) = tunnel(phone).await?;
    if !rsd.services.contains_key(DVT) && allow_prepare {
        let cryptex = major >= 27
            && rsd
                .services
                .get(Cryptex::rsd_service_name().as_ref())
                .is_some_and(|s| {
                    s.features
                        .as_ref()
                        .is_none_or(|f| f.iter().any(|v| v == cryptexd::FEATURE_CRYPTEX_INSTALL))
                });
        if cryptex {
            prepare_cryptex(&mut handle, &mut rsd).await?;
        } else {
            prepare_personalized(phone, &mut handle, &mut rsd).await?;
        }
        drop(handle);
        (handle, rsd) = tunnel(phone).await?;
    }
    let port = rsd
        .services
        .get(DVT)
        .context(if allow_prepare {
            "开发者映像已准备，诊断服务仍不可用，请解锁设备后重试"
        } else {
            IMAGE_HINT
        })?
        .port;
    Dtx::connect(Box::new(handle.connect(port).await?)).await
}

async fn tunnel(phone: &Phone) -> Result<(AdapterHandle, RsdHandshake)> {
    let proxy = CoreDeviceProxy::connect(&*phone.provider)
        .await
        .context("无法连接 iPhone 开发者服务，请检查开发者模式")?;
    let port = proxy.tunnel_info().server_rsd_port;
    let mut h = proxy.create_software_tunnel()?.to_async_handle();
    let rsd = RsdHandshake::new(h.connect(port).await?).await?;
    ensure!(
        matches_serial(
            rsd.properties
                .get("UniqueDeviceID")
                .and_then(Value::as_string),
            &phone.serial
        ),
        "iOS 开发者通道的设备身份不符，请重新查找"
    );
    Ok((h, rsd))
}

async fn prepare_cryptex(h: &mut AdapterHandle, rsd: &mut RsdHandshake) -> Result<()> {
    if cryptexd::installed_ddi(h, rsd).await?.is_some() {
        return Ok(());
    }
    let assets = image::cryptex().await?;
    let ids = Cryptex::connect_rsd(h, rsd)
        .await?
        .read_personalization_identifiers()
        .await?;
    let nonce = Cryptex::connect_rsd(h, rsd)
        .await?
        .cryptex_nonce(assets.nonce_domain()?)
        .await?;
    let mut request = TSSRequest::new();
    request.add_cryptex1_tags(&assets.build_identity, &ids, &nonce)?;
    let ticket =
        image::ticket(image::signing_fields(request, &assets.build_identity, &ids)).await?;
    let properties = assets.cryptex1_properties()?;
    let install = CryptexInstallRequest::new(
        assets.image,
        assets.trustcache,
        ticket,
        assets.info,
        assets.volumehash,
        properties,
    );
    Cryptex::connect_rsd(h, rsd)
        .await?
        .install(install)
        .await
        .context("iPhone 开发者映像安装失败")?;
    Ok(())
}

async fn prepare_personalized(
    phone: &mut Phone,
    h: &mut AdapterHandle,
    rsd: &mut RsdHandshake,
) -> Result<()> {
    let mut mount = ImageMounter::connect_rsd(h, rsd).await?;
    match mount.lookup_image("Personalized").await {
        Ok(_) => return Ok(()),
        Err(idevice::IdeviceError::NotFound) => (),
        Err(e) => return Err(e.into()),
    }
    let (manifest, dmg, cache) = image::personalized().await?;
    let ticket = match mount
        .query_personalization_manifest("DeveloperDiskImage", Sha384::digest(&dmg).to_vec())
        .await
    {
        Ok(ticket) => ticket,
        Err(_) => {
            // Missing cached tickets close the image-mounter connection.
            mount = ImageMounter::connect_rsd(h, rsd).await?;
            let ids = mount.query_personalization_identifiers(None).await?;
            let board = ids
                .get("BoardId")
                .and_then(Value::as_unsigned_integer)
                .context("缺少 BoardId")?;
            let chip = ids
                .get("ChipID")
                .and_then(Value::as_unsigned_integer)
                .context("缺少 ChipID")?;
            let ecid = phone
                .lockdown
                .get_value(Some("UniqueChipID"), None)
                .await?
                .as_unsigned_integer()
                .context("缺少 UniqueChipID")?;
            let identity = tss::select_build_identity(&manifest, board, chip, None)?;
            let nonce = mount.query_nonce(Some("DeveloperDiskImage")).await?;
            let mut request = TSSRequest::new();
            request.add_ap_personalization_identifiers(&ids);
            request.set_ap_img4_ticket(true);
            request.set_bb_ticket(true);
            request.add_common_tags(board, chip, ecid, Some(nonce), Some(vec![0; 20]));
            let params: Dictionary = ["ApProductionMode", "ApSecurityMode", "ApSupportsImg4"]
                .into_iter()
                .map(|k| (k.to_string(), Value::Boolean(true)))
                .collect();
            let rules = identity
                .get("Manifest")
                .and_then(Value::as_dictionary)
                .and_then(|d| d.get("LoadableTrustCache"))
                .and_then(Value::as_dictionary)
                .and_then(|d| d.get("Info"))
                .and_then(Value::as_dictionary)
                .and_then(|d| d.get("RestoreRequestRules"))
                .and_then(Value::as_array);
            request.populate_from_manifest(identity, &params, rules.map(Vec::as_slice))?;
            image::ticket(image::signing_fields(request, identity, &ids)).await?
        }
    };
    mount
        .upload_image("Personalized", &dmg, ticket.clone())
        .await?;
    mount
        .mount_image("Personalized", ticket, Some(cache), None)
        .await?;
    Ok(())
}

async fn legacy(phone: &mut Phone, allow_prepare: bool) -> Result<Dtx> {
    let mut mount = ImageMounter::connect(&*phone.provider).await?;
    match mount.lookup_image("Developer").await {
        Ok(_) => (),
        Err(idevice::IdeviceError::NotFound) if allow_prepare => {
            let (img, sig) = image::legacy(&phone.version).await?;
            mount.mount_developer(&img, sig).await?;
        }
        Err(idevice::IdeviceError::NotFound) => anyhow::bail!(IMAGE_HINT),
        Err(e) => return Err(e.into()),
    }
    let service = "com.apple.instruments.remoteserver.DVTSecureSocketProxy";
    let (port, ssl) = phone.lockdown.start_service(service).await?;
    let mut conn = phone.provider.connect(port).await?;
    if ssl {
        let pair = phone.provider.get_pairing_file().await?;
        conn.start_session(&pair, false).await?;
    }
    Dtx::connect(conn.get_socket().context("诊断连接已断开")?).await
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn versions_with_a_supported_transport() {
        for v in ["16.0", "16.7.1", "17.4", "18.1", "27.3.1"] {
            assert!(supported(v));
        }
        for v in ["", "x", "18.invalid", "15.2", "17.0", "17.3.9"] {
            assert!(!supported(v));
        }
    }
}
