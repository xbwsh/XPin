//! A single paired lockdown session supplies one fresh reading per host tick.
use crate::within;
use anyhow::{Context, Result};
use idevice::lockdown::LockdownClient;
use plist::{Dictionary, Value};
use serde_json::json;

fn state(value: Option<&Value>) -> Option<bool> {
    match value? {
        Value::Boolean(b) => Some(*b),
        Value::Integer(i) => match i.as_unsigned()? {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        },
        _ => None,
    }
}

fn fields(values: &Dictionary) -> serde_json::Value {
    let level = values
        .get("BatteryCurrentCapacity")
        .or_else(|| values.get("CurrentCapacity"))
        .and_then(Value::as_unsigned_integer)
        .filter(|v| *v <= 100);
    let charging = state(
        values
            .get("BatteryIsCharging")
            .or_else(|| values.get("IsBatteryCharging")),
    );
    let external = state(values.get("ExternalConnected"));
    let note = match (level, charging, external) {
        (None, _, _) => "未读到有效电量",
        (Some(100), Some(true), _) => "已充满",
        (_, Some(true), _) => "充电中",
        (_, _, Some(true)) => "外接供电",
        (_, _, Some(false)) => "放电中",
        _ => "已读取电量",
    };
    json!({"Battery":level,"Charging":charging,"External":external,"Note":note})
}

pub async fn read(lockdown: &mut LockdownClient) -> Result<serde_json::Value> {
    within(3, "读取 iOS 电量", async {
        let value = lockdown
            .get_value(None, Some("com.apple.mobile.battery"))
            .await?;
        Ok(fields(
            value
                .as_dictionary()
                .context("未取得电池状态，请解锁并信任这台电脑")?,
        ))
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn charge_fields_preserve_unknown_and_zero() {
        let mut d = Dictionary::new();
        d.insert("CurrentCapacity".into(), 0u64.into());
        d.insert("IsBatteryCharging".into(), 0u64.into());
        d.insert("ExternalConnected".into(), false.into());
        assert_eq!(
            fields(&d),
            json!({"Battery":0,"Charging":false,"External":false,"Note":"放电中"})
        );
        d.insert("BatteryCurrentCapacity".into(), 101u64.into());
        d.insert("BatteryIsCharging".into(), 2u64.into());
        d.remove("ExternalConnected");
        for k in ["Battery", "Charging", "External"] {
            assert!(fields(&d)[k].is_null());
        }
        d.insert("BatteryCurrentCapacity".into(), 100u64.into());
        d.insert("BatteryIsCharging".into(), true.into());
        assert_eq!(fields(&d)["Note"], "已充满");
    }
}
