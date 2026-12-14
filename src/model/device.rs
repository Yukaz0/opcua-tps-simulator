use serde::{Deserialize, Serialize};
use ua_wire::{StatusCode, Variant};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum DataType {
    Boolean,
    Int32,
    UInt32,
    Float,
    #[default]
    Double,
    String,
}

impl DataType {
    #[must_use]
    pub const fn opcua_type_id(self) -> u32 {
        match self {
            Self::Boolean => 1,
            Self::Int32 => 6,
            Self::UInt32 => 7,
            Self::Float => 10,
            Self::Double => 11,
            Self::String => 12,
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Boolean => "Boolean",
            Self::Int32 => "Int32",
            Self::UInt32 => "UInt32",
            Self::Float => "Float",
            Self::Double => "Double",
            Self::String => "String",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Access {
    #[default]
    ReadOnly,
    ReadWrite,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum QualityCode {
    #[default]
    Good,
    GoodLocalOverride,
    Uncertain,
    UncertainLastUsable,
    Bad,
    BadSensorFailure,
    BadCommError,
    BadOutOfService,
}

impl QualityCode {
    #[must_use]
    pub const fn status_code(self) -> StatusCode {
        match self {
            Self::Good => StatusCode::GOOD,
            Self::GoodLocalOverride => StatusCode::GOOD_LOCAL_OVERRIDE,
            Self::Uncertain => StatusCode::UNCERTAIN,
            Self::UncertainLastUsable => StatusCode::UNCERTAIN_LAST_USABLE_VALUE,
            Self::Bad => StatusCode::BAD,
            Self::BadSensorFailure => StatusCode::BAD_SENSOR_FAILURE,
            Self::BadCommError => StatusCode::BAD_NO_COMMUNICATION,
            Self::BadOutOfService => StatusCode::BAD_OUT_OF_SERVICE,
        }
    }

    #[must_use]
    pub const fn is_bad(self) -> bool {
        self.status_code().is_bad()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum CommandMode {
    #[default]
    SingleOperate,
    SeparateOpen,
    SeparateClose,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RelayParam {
    OverCurrent,
    TimeDelay,
    Enabled,
    TripStatus,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PointRole {
    BreakerStatus,
    BreakerCommand {
        #[serde(default)]
        feedback_id: Option<u64>,
        #[serde(default = "default_travel_ms")]
        travel_ms: u64,
        #[serde(default)]
        lr_id: Option<u64>,
        #[serde(default)]
        local: bool,
        #[serde(default)]
        command_mode: CommandMode,
        #[serde(default)]
        pulse_ms: Option<u64>,
    },
    LocalRemote {
        #[serde(default)]
        invert: bool,
    },
    TapPosition {
        #[serde(default)]
        ratio_id: Option<u64>,
        #[serde(default = "default_min_tap")]
        min_tap: i32,
        #[serde(default = "default_max_tap")]
        max_tap: i32,
        #[serde(default = "default_nominal_tap")]
        nominal_tap: i32,
        #[serde(default = "default_nominal_kv")]
        nominal_kv: f64,
        #[serde(default = "default_step_pct")]
        step_pct: f64,
        #[serde(default = "default_tap_travel_ms")]
        travel_ms: u64,
    },
    RelaySetting {
        relay_group: String,
        param: RelayParam,
        #[serde(default)]
        monitored_current_id: Option<u64>,
    },
    Setpoint {
        #[serde(default)]
        feedback_id: Option<u64>,
        #[serde(default = "default_setpoint_travel_ms")]
        travel_ms: u64,
        #[serde(default)]
        lr_id: Option<u64>,
        #[serde(default)]
        local: bool,
    },
    Telesignal,
    #[default]
    Telemetry,
    Counter,
}

const fn default_travel_ms() -> u64 {
    1500
}
const fn default_min_tap() -> i32 {
    1
}
const fn default_max_tap() -> i32 {
    17
}
const fn default_nominal_tap() -> i32 {
    9
}
const fn default_nominal_kv() -> f64 {
    20.0
}
const fn default_step_pct() -> f64 {
    1.25
}
const fn default_tap_travel_ms() -> u64 {
    800
}
const fn default_setpoint_travel_ms() -> u64 {
    500
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SimMode {
    Random,
    Sine,
    Ramp,
    Toggle,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Simulation {
    pub mode: SimMode,
    pub min: f64,
    pub max: f64,
    pub period_s: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum PointValue {
    Num(f64),
    Text(String),
}

impl Default for PointValue {
    fn default() -> Self {
        Self::Num(0.0)
    }
}

impl PointValue {
    #[must_use]
    pub fn as_f64(&self) -> f64 {
        match self {
            Self::Num(n) => *n,
            Self::Text(s) => s.parse::<f64>().unwrap_or(0.0),
        }
    }

    #[must_use]
    pub fn to_variant(&self, dt: DataType) -> Variant {
        match dt {
            DataType::Boolean => Variant::Boolean(self.as_f64() != 0.0),
            DataType::Int32 => Variant::Int32(self.as_f64().round() as i32),
            DataType::UInt32 => Variant::UInt32(self.as_f64().max(0.0).round() as u32),
            DataType::Float => Variant::Float(self.as_f64() as f32),
            DataType::Double => Variant::Double(self.as_f64()),
            DataType::String => match self {
                Self::Text(s) => Variant::String(s.clone()),
                Self::Num(n) => Variant::String(n.to_string()),
            },
        }
    }
}
