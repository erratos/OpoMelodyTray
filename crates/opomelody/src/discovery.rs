//! Finds earbuds known to BlueZ that announce the OPO service.

use bluer::{Address, Uuid};

use crate::Result;

/// Service UUID of the OPO protocol (RFCOMM service "enco link").
pub const OPO_UUID: Uuid = Uuid::from_u128(0x0000079a_d102_11e1_9b23_00025b00a5a5);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Model {
    /// OnePlus Buds 4: verified, read and write.
    Buds4,
    /// Another OPO device: values are model specific and unverified, so it is not driven.
    Unsupported(String),
}

impl Model {
    pub fn from_name(name: &str) -> Self {
        match name {
            "OnePlus Buds 4" => Model::Buds4,
            other => Model::Unsupported(other.to_string()),
        }
    }

    /// RFCOMM channel of the OPO service (from the SDP record of the earbuds).
    pub fn rfcomm_channel(&self) -> Option<u8> {
        match self {
            Model::Buds4 => Some(15),
            Model::Unsupported(_) => None,
        }
    }

    pub fn is_supported(&self) -> bool {
        self.rfcomm_channel().is_some()
    }
}

#[derive(Debug, Clone)]
pub struct DeviceInfo {
    pub address: Address,
    pub name: String,
    pub connected: bool,
    pub model: Model,
}

/// Lists paired/known devices of the default adapter that announce the OPO service.
pub async fn find_devices() -> Result<Vec<DeviceInfo>> {
    let session = bluer::Session::new().await?;
    find_devices_on(&session.default_adapter().await?).await
}

/// Same as [`find_devices`], on an adapter the caller already holds.
pub async fn find_devices_on(adapter: &bluer::Adapter) -> Result<Vec<DeviceInfo>> {
    let mut found = Vec::new();
    for address in adapter.device_addresses().await? {
        let device = adapter.device(address)?;
        let uuids = device.uuids().await?.unwrap_or_default();
        if !uuids.contains(&OPO_UUID) {
            continue;
        }
        let name = device.name().await?.unwrap_or_default();
        let connected = device.is_connected().await?;
        found.push(DeviceInfo { address, model: Model::from_name(&name), name, connected });
    }
    Ok(found)
}
