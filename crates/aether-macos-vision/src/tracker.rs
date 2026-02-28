#[cfg(not(target_os = "macos"))]
use anyhow::anyhow;
use anyhow::Result;

#[derive(Debug, Clone, Copy)]
pub struct TrackerSample {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub confidence: f32,
}

pub trait VisionTracker: Send {
    fn sample(&mut self, now_secs: f64) -> Result<TrackerSample>;
}

#[derive(Debug)]
pub struct SimulatedTracker {
    phase: f32,
}

impl Default for SimulatedTracker {
    fn default() -> Self {
        Self { phase: 0.0 }
    }
}

impl VisionTracker for SimulatedTracker {
    fn sample(&mut self, _now_secs: f64) -> Result<TrackerSample> {
        self.phase += 0.05;
        Ok(TrackerSample {
            x: 0.5 + self.phase.sin() * 0.2,
            y: 0.5 + self.phase.cos() * 0.2,
            z: 0.2,
            confidence: 0.95,
        })
    }
}

#[derive(Debug)]
pub struct CameraTracker {
    #[allow(dead_code)]
    started_at: f64,
}

impl CameraTracker {
    pub fn new() -> Result<Self> {
        #[cfg(target_os = "macos")]
        {
            return Ok(Self { started_at: 0.0 });
        }

        #[cfg(not(target_os = "macos"))]
        {
            Err(anyhow!(
                "camera tracker is only available on macOS builds; use --tracker=simulated"
            ))
        }
    }
}

impl VisionTracker for CameraTracker {
    fn sample(&mut self, now_secs: f64) -> Result<TrackerSample> {
        #[cfg(target_os = "macos")]
        {
            // Placeholder cursor derived from time until camera capture backend is wired.
            // Keeps the public interface stable for later AVFoundation integration.
            let phase = now_secs as f32;
            return Ok(TrackerSample {
                x: 0.5 + (phase * 0.7).sin() * 0.15,
                y: 0.5 + (phase * 0.9).cos() * 0.15,
                z: 0.25,
                confidence: 0.7,
            });
        }

        #[cfg(not(target_os = "macos"))]
        {
            let _ = now_secs;
            Err(anyhow!(
                "camera tracker sampling is unavailable on this platform"
            ))
        }
    }
}
