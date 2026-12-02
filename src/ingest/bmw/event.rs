use std::{collections::HashMap, f64};

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct BmwEvent {
    pub vin: String,
    pub timestamp: Timestamp,
    pub data: Signal,
}

#[derive(Serialize, Deserialize, Debug)]
pub struct DataPoint<T> {
    pub timestamp: Timestamp,
    pub value: T,
    pub unit: Option<String>,
}

#[derive(Serialize, Deserialize, Debug)]
pub enum Signal {
    #[serde(rename = "vehicle.drivetrain.batteryManagement.header")]
    StateOfCharge(DataPoint<f64>),

    #[serde(rename = "vehicle.drivetrain.batteryManagement.maxEnergy")]
    BatteryMaxEnergy(DataPoint<f64>),

    #[serde(rename = "vehicle.drivetrain.lastRemainingRange")]
    RemainingRange(DataPoint<f64>),

    #[serde(rename = "vehicle.powertrain.electric.battery.stateOfCharge.target")]
    StateOfChargeTarget(DataPoint<u8>),

    #[serde(rename = "vehicle.vehicle.travelledDistance")]
    TravelledDistance(DataPoint<f64>),

    #[serde(untagged)]
    Other(HashMap<String, DataPoint<serde_json::Value>>),
}
