//! Exercise actual wire encodings without opening a device or creating a pairing record.
use super::*;
use idevice::{Idevice, usbmuxd::UsbmuxdConnection};
use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream, duplex};

#[tokio::test]
async fn mux_normalizes_two_transports_for_one_phone() -> Result<()> {
    let (local, mut peer) = duplex(16 * 1024);
    let mut mux = UsbmuxdConnection::new(Box::new(local), 1);
    let simulated_mux = async {
        let len = peer.read_u32_le().await?;
        assert!((16..16384).contains(&len));
        assert_eq!(peer.read_u32_le().await?, 1);
        assert_eq!(peer.read_u32_le().await?, 8);
        let tag = peer.read_u32_le().await?;
        let mut request = vec![0; (len - 16) as usize];
        peer.read_exact(&mut request).await?;
        let value: plist::Dictionary = plist::from_bytes(&request)?;
        assert_eq!(value["MessageType"].as_string(), Some("ListDevices"));
        let mut list = plist::to_value(&json!({"DeviceList":[
            {"DeviceID":1, "Properties":{"ConnectionType":"USB","SerialNumber":"0000811000012345067890ab"}},
            {"DeviceID":2, "Properties":{"ConnectionType":"Network","SerialNumber":"00008110-00012345067890AB"}},
            {"DeviceID":3, "Properties":{"ConnectionType":"USB","SerialNumber":"bad"}}
        ]}))?;
        list.as_dictionary_mut().unwrap()["DeviceList"]
            .as_array_mut()
            .unwrap()[1]
            .as_dictionary_mut()
            .unwrap()["Properties"]
            .as_dictionary_mut()
            .unwrap()
            .insert(
                "NetworkAddress".into(),
                plist::Value::Data(vec![2, 0, 0, 0, 127, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0]),
            );
        let mut xml = Vec::new();
        plist::to_writer_xml(&mut xml, &list)?;
        for field in [xml.len() as u32 + 16, 1, 8, tag] {
            peer.write_u32_le(field).await?;
        }
        peer.write_all(&xml).await?;
        Ok::<_, anyhow::Error>(())
    };
    let (devices, ()) = tokio::try_join!(
        async { Ok::<_, anyhow::Error>(mux.get_devices().await?) },
        simulated_mux
    )?;
    let detected = routes(&devices);
    assert_eq!(
        detected.usb,
        BTreeSet::from(["00008110-00012345067890AB".into()])
    );
    assert_eq!(detected.network, detected.usb);
    Ok(())
}

async fn reply(peer: &mut DuplexStream, response: Value) -> Result<plist::Dictionary> {
    let len = peer.read_u32().await?;
    assert!((1..16384).contains(&len));
    let mut bytes = vec![0; len as usize];
    peer.read_exact(&mut bytes).await?;
    let request = plist::from_bytes(&bytes)?;
    let mut xml = Vec::new();
    plist::to_writer_xml(&mut xml, &response)?;
    peer.write_u32(xml.len() as u32).await?;
    peer.write_all(&xml).await?;
    Ok(request)
}

#[tokio::test]
async fn battery_reuses_lockdown_and_never_repeats_a_stale_reading() -> Result<()> {
    let (local, mut peer) = duplex(16 * 1024);
    let mut lockdown = LockdownClient::new(Idevice::new(Box::new(local), LABEL));
    let simulated_phone = async {
        for level in [Some(61), Some(62), None] {
            let values = match level {
                Some(n) => json!({"BatteryCurrentCapacity":n, "BatteryIsCharging":true}),
                None => json!({}),
            };
            let request = reply(&mut peer, json!({"Request":"GetValue","Value":values})).await?;
            assert_eq!(request["Request"].as_string(), Some("GetValue"));
            assert_eq!(
                request["Domain"].as_string(),
                Some("com.apple.mobile.battery")
            );
            assert!(!request.contains_key("Key"));
        }
        Ok::<_, anyhow::Error>(())
    };
    let client = async {
        for level in [61, 62] {
            let row = crate::charge::read(&mut lockdown).await?;
            assert_eq!(row["Battery"], level);
            assert_eq!(row["Charging"], true);
        }
        let missing = crate::charge::read(&mut lockdown).await?;
        assert!(missing["Battery"].is_null() && missing["Charging"].is_null());
        Ok::<_, anyhow::Error>(())
    };
    tokio::try_join!(client, simulated_phone)?;
    Ok(())
}

#[tokio::test]
async fn apps_decode_real_lookup_framing_and_discard_placeholders() -> Result<()> {
    let (local, mut peer) = duplex(16 * 1024);
    let mut service = InstallationProxyClient::new(Idevice::new(Box::new(local), LABEL));
    let result = json!({"Status":"Complete","LookupResult":{
        "app.example": {"CFBundleDisplayName":"测试应用","CFBundlePackageType":"APPL"},
        "app.placeholder": {"IsPlaceholder":true}
    }});
    let (entries, request) =
        tokio::try_join!(picker_entries(&mut service, None), reply(&mut peer, result))?;
    assert_eq!(request["Command"].as_string(), Some("Lookup"));
    assert!(
        request["ClientOptions"]
            .as_dictionary()
            .unwrap()
            .contains_key("ReturnAttributes")
    );
    let visible = app_list(entries);
    assert_eq!(visible.as_array().unwrap().len(), 1);
    assert_eq!(visible[0]["name"], "测试应用");
    Ok(())
}
