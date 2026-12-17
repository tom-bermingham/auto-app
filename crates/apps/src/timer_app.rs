use async_trait::async_trait;
use auto_core::app_contract::*;
use auto_core::model::{EdgeKind, ResourceClass};
use serde_json::{json, Value};

pub struct TimerApp;

#[async_trait]
impl BoxApp for TimerApp {
    fn id(&self) -> &'static str {
        "timer"
    }

    fn name(&self) -> &'static str {
        "Timer"
    }

    fn description(&self) -> &'static str {
        "Exact UTC elapsed-time schedule source (anchor + offset + n × interval) with durable tick deduplication and misfire policies."
    }

    fn resource_class(&self) -> ResourceClass {
        ResourceClass::Signal
    }

    fn ports(&self) -> PortSpec {
        PortSpec {
            inputs: vec![],
            outputs: vec![PortDef {
                name: "tick".into(),
                kind: EdgeKind::Trigger,
                required: false,
                min_edges: 0,
                max_edges: None,
                description: "Trigger signal carrying scheduled UTC instant metadata".into(),
            }],
        }
    }

    fn config_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "interval_seconds": { "type": "integer", "minimum": 1, "default": 900, "title": "Interval (seconds)" },
                "offset_seconds": { "type": "integer", "minimum": 0, "default": 0, "title": "Offset (seconds)" },
                "anchor_utc_ms": { "type": "integer", "default": 0, "title": "UTC Anchor (ms since epoch)" },
                "misfire_policy": { "type": "string", "enum": ["coalesce", "skip", "bounded_replay"], "default": "coalesce", "title": "Misfire Policy" },
                "max_replay": { "type": "integer", "minimum": 1, "maximum": 100, "default": 5, "title": "Max Replay Ticks" },
                "enabled": { "type": "boolean", "default": true, "title": "Schedule Active" }
            }
        })
    }

    fn default_config(&self) -> Value {
        json!({
            "interval_seconds": 900,
            "offset_seconds": 0,
            "anchor_utc_ms": 0,
            "misfire_policy": "coalesce",
            "max_replay": 5,
            "enabled": true
        })
    }

    fn validate_config(&self, raw: &Value) -> Result<Value, AppError> {
        if !jsonschema::JSONSchema::compile(&self.config_schema())
            .unwrap()
            .is_valid(raw)
        {
            return Err(AppError::Validation("Invalid timer configuration".into()));
        }
        auto_core::calendar::parse(raw).map_err(|e| AppError::Validation(e.to_string()))?;
        let interval = if let Some(ms) = raw.get("interval_ms") {
            ms.as_i64()
        } else {
            raw.get("interval_seconds")
                .map_or(Some(900_000), |s| s.as_i64()?.checked_mul(1000))
        }
        .ok_or_else(|| AppError::Validation("Invalid timer interval".into()))?;
        if interval < 1000 {
            return Err(AppError::Validation(
                "timer interval must be at least 1 second (1000 ms)".into(),
            ));
        }
        let offset = if let Some(ms) = raw.get("offset_ms") {
            ms.as_i64()
        } else {
            raw.get("offset_seconds")
                .map_or(Some(0), |s| s.as_i64()?.checked_mul(1000))
        };
        if !offset.is_some_and(|ms| (0..interval).contains(&ms)) {
            return Err(AppError::Validation(
                "timer offset must be nonnegative and smaller than the interval".into(),
            ));
        }
        Ok(raw.clone())
    }

    async fn execute(&self, _ctx: &mut ExecutionContext<'_>) -> Result<AppOutput, AppError> {
        // Timer is a pure signal source — commits an empty generation (0 files) and pushes trigger edges!
        Ok(AppOutput::empty())
    }
}
