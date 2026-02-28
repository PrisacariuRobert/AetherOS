mod tracker;

use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{anyhow, Result};
use futures_util::SinkExt;
use tokio::time::{interval, Duration};
use tokio_tungstenite::connect_async;
use tokio_tungstenite::tungstenite::Message;
use url::Url;

use aether_protocol::{CursorMove, GestureEnvelope, GestureEvent, PROTOCOL_VERSION};
use tracker::{CameraTracker, SimulatedTracker, TrackerSample, VisionTracker};

#[derive(Debug, Clone, Copy)]
enum TrackerKind {
    Simulated,
    Camera,
}

#[derive(Debug, Clone, Copy)]
enum OutputMode {
    Headless,
    Overlay,
}

#[tokio::main]
async fn main() -> Result<()> {
    let args = Args::parse()?;

    let url = Url::parse(&args.ws_url)?;
    let (mut ws, _) = connect_async(url.as_str()).await?;

    let mut tracker: Box<dyn VisionTracker> = match args.tracker {
        TrackerKind::Simulated => Box::<SimulatedTracker>::default(),
        TrackerKind::Camera => Box::new(CameraTracker::new()?),
    };

    let frame_ms = (1000.0 / args.fps as f32).round() as u64;
    let mut tick = interval(Duration::from_millis(frame_ms.max(1)));

    loop {
        tick.tick().await;

        let sample = tracker.sample(now_secs())?;
        let envelope = sample_to_envelope(sample);
        let payload = serde_json::to_string(&envelope)?;
        ws.send(Message::Text(payload)).await?;

        if matches!(args.output_mode, OutputMode::Overlay) {
            eprintln!(
                "cursor x={:.3} y={:.3} z={:.3} confidence={:.2}",
                envelope_cursor(&envelope).x,
                envelope_cursor(&envelope).y,
                envelope_cursor(&envelope).z,
                envelope_cursor(&envelope).confidence,
            );
        }
    }
}

#[derive(Debug)]
struct Args {
    ws_url: String,
    fps: u16,
    tracker: TrackerKind,
    output_mode: OutputMode,
}

impl Args {
    fn parse() -> Result<Self> {
        let mut ws_url = "ws://127.0.0.1:9001".to_string();
        let mut fps: u16 = 30;
        let mut tracker = TrackerKind::Simulated;
        let mut output_mode = OutputMode::Headless;

        for arg in std::env::args().skip(1) {
            if let Some(value) = arg.strip_prefix("--ws=") {
                ws_url = value.to_string();
            } else if let Some(value) = arg.strip_prefix("--fps=") {
                fps = value.parse().map_err(|_| anyhow!("invalid --fps value"))?;
            } else if let Some(value) = arg.strip_prefix("--tracker=") {
                tracker = match value {
                    "simulated" => TrackerKind::Simulated,
                    "camera" => TrackerKind::Camera,
                    _ => return Err(anyhow!("--tracker must be simulated|camera")),
                };
            } else if let Some(value) = arg.strip_prefix("--mode=") {
                output_mode = match value {
                    "headless" => OutputMode::Headless,
                    "overlay" => OutputMode::Overlay,
                    _ => return Err(anyhow!("--mode must be headless|overlay")),
                };
            } else {
                return Err(anyhow!("unrecognized argument: {arg}"));
            }
        }

        Ok(Self {
            ws_url,
            fps,
            tracker,
            output_mode,
        })
    }
}

fn sample_to_envelope(sample: TrackerSample) -> GestureEnvelope {
    GestureEnvelope {
        version: PROTOCOL_VERSION,
        timestamp: now_secs(),
        event: GestureEvent::CursorMove(CursorMove {
            x: sample.x,
            y: sample.y,
            z: sample.z,
            confidence: sample.confidence,
        }),
    }
}

fn envelope_cursor(envelope: &GestureEnvelope) -> &CursorMove {
    match &envelope.event {
        GestureEvent::CursorMove(v) => v,
        _ => unreachable!("only cursor_move messages are emitted by this service"),
    }
}

fn now_secs() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock should be after unix epoch")
        .as_secs_f64()
}
