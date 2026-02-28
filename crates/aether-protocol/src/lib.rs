use serde::{Deserialize, Serialize};
use thiserror::Error;

pub const PROTOCOL_VERSION: u32 = 1;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Hand {
    Left,
    Right,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CursorMove {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub confidence: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PinchStart {
    pub hand: Hand,
    pub strength: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PinchEnd {
    pub hand: Hand,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TwoHandScale {
    pub scale_delta: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub enum GestureEvent {
    CursorMove(CursorMove),
    PinchStart(PinchStart),
    PinchEnd(PinchEnd),
    TwoHandScale(TwoHandScale),
    OpenPalm,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct GestureEnvelope {
    pub version: u32,
    pub timestamp: f64,
    #[serde(flatten)]
    pub event: GestureEvent,
}

#[derive(Debug, Error)]
pub enum ProtocolError {
    #[error("json decode failed: {0}")]
    Decode(#[from] serde_json::Error),
    #[error("unsupported protocol version: {0}")]
    UnsupportedVersion(u32),
    #[error("invalid numeric range: {0}")]
    InvalidRange(&'static str),
}

impl GestureEnvelope {
    pub fn validate(&self) -> Result<(), ProtocolError> {
        if self.version != PROTOCOL_VERSION {
            return Err(ProtocolError::UnsupportedVersion(self.version));
        }

        match &self.event {
            GestureEvent::CursorMove(move_evt) => {
                validate_unit_interval(move_evt.x, "cursor_move.x")?;
                validate_unit_interval(move_evt.y, "cursor_move.y")?;
                validate_unit_interval(move_evt.z, "cursor_move.z")?;
                validate_unit_interval(move_evt.confidence, "cursor_move.confidence")?;
            }
            GestureEvent::PinchStart(evt) => {
                validate_unit_interval(evt.strength, "pinch_start.strength")?;
            }
            GestureEvent::PinchEnd(_) | GestureEvent::TwoHandScale(_) | GestureEvent::OpenPalm => {}
        }

        Ok(())
    }
}

pub fn parse_event(raw: &str) -> Result<GestureEnvelope, ProtocolError> {
    let envelope: GestureEnvelope = serde_json::from_str(raw)?;
    envelope.validate()?;
    Ok(envelope)
}

fn validate_unit_interval(value: f32, label: &'static str) -> Result<(), ProtocolError> {
    if (0.0..=1.0).contains(&value) {
        Ok(())
    } else {
        Err(ProtocolError::InvalidRange(label))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_cursor_move() {
        let raw = r#"{
            "version": 1,
            "timestamp": 1712345678.123,
            "type": "cursor_move",
            "data": {"x": 0.5, "y": 0.5, "z": 0.2, "confidence": 0.9}
        }"#;

        let parsed = parse_event(raw).expect("valid payload should parse");
        assert!(matches!(parsed.event, GestureEvent::CursorMove(_)));
    }

    #[test]
    fn rejects_invalid_strength() {
        let raw = r#"{
            "version": 1,
            "timestamp": 1712345678.123,
            "type": "pinch_start",
            "data": {"hand": "left", "strength": 2.0}
        }"#;

        let err = parse_event(raw).expect_err("invalid strength should fail");
        assert!(matches!(
            err,
            ProtocolError::InvalidRange("pinch_start.strength")
        ));
    }
}
