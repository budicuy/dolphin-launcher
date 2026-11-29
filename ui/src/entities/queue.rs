//! GPUI entity wrapper for [`QueueState`].

use std::ops::{Deref, DerefMut};

pub use dolphin_app_state::{
    MAX_TELEMETRY_SAMPLES, QueueState, move_job_down, move_job_up, reorder_queue_jobs,
};
use dolphin_domain::TelemetrySample;

/// GPUI entity wrapper for [`QueueState`].
#[derive(Debug, Default, Clone, PartialEq)]
pub struct QueueUiEntity(pub QueueState);

impl Deref for QueueUiEntity {
    type Target = QueueState;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl DerefMut for QueueUiEntity {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl QueueUiEntity {
    /// Creates a new queue UI entity.
    pub fn new() -> Self {
        Self(QueueState::default())
    }

    /// Appends a telemetry sample.
    pub fn push_telemetry(&mut self, sample: TelemetrySample) {
        self.0.push_telemetry(sample);
    }
}
