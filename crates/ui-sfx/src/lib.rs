mod synth;

pub use synth::synthesize_clip;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, SyncSender};
use std::sync::Arc;

use rodio::buffer::SamplesBuffer;
use rodio::{OutputStream, Sink};
use synth::SAMPLE_RATE;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiSfxKind {
    Move,
    Confirm,
    Back,
    Play,
}

pub struct UiSfxEngine {
    enabled: Arc<AtomicBool>,
    tx: Option<SyncSender<UiSfxKind>>,
}

impl UiSfxEngine {
    pub fn new(enabled: bool) -> Self {
        let enabled_flag = Arc::new(AtomicBool::new(enabled));
        let (tx, rx) = mpsc::sync_channel::<UiSfxKind>(32);

        let thread_enabled = Arc::clone(&enabled_flag);
        let _ = std::thread::Builder::new()
            .name("dolphin-ui-sfx".to_string())
            .spawn(move || {
                // Pre-render all 6 clips once off the main thread.
                let move_clips = [
                    Arc::new(synthesize_clip(UiSfxKind::Move, 0)),
                    Arc::new(synthesize_clip(UiSfxKind::Move, 1)),
                    Arc::new(synthesize_clip(UiSfxKind::Move, 2)),
                ];
                let confirm_clip = Arc::new(synthesize_clip(UiSfxKind::Confirm, 0));
                let back_clip = Arc::new(synthesize_clip(UiSfxKind::Back, 0));
                let play_clip = Arc::new(synthesize_clip(UiSfxKind::Play, 0));

                let Ok((_stream, stream_handle)) = OutputStream::try_default() else {
                    // No audio output device available; drain silently.
                    while rx.recv().is_ok() {}
                    return;
                };

                let mut move_idx = 0usize;
                while let Ok(kind) = rx.recv() {
                    if !thread_enabled.load(Ordering::Relaxed) {
                        continue;
                    }
                    let clip = match kind {
                        UiSfxKind::Move => {
                            let c = Arc::clone(&move_clips[move_idx % move_clips.len()]);
                            move_idx = move_idx.wrapping_add(1);
                            c
                        }
                        UiSfxKind::Confirm => Arc::clone(&confirm_clip),
                        UiSfxKind::Back => Arc::clone(&back_clip),
                        UiSfxKind::Play => Arc::clone(&play_clip),
                    };

                    if let Ok(sink) = Sink::try_new(&stream_handle) {
                        let buf = SamplesBuffer::new(2, SAMPLE_RATE, (*clip).clone());
                        sink.append(buf);
                        sink.detach();
                    }
                }
            });

        Self {
            enabled: enabled_flag,
            tx: Some(tx),
        }
    }

    pub fn noop() -> Self {
        Self {
            enabled: Arc::new(AtomicBool::new(false)),
            tx: None,
        }
    }

    pub fn set_enabled(&self, enabled: bool) {
        self.enabled.store(enabled, Ordering::Relaxed);
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled.load(Ordering::Relaxed)
    }

    pub fn play(&self, kind: UiSfxKind) {
        if !self.is_enabled() {
            return;
        }
        if let Some(tx) = &self.tx {
            let _ = tx.try_send(kind);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rms(samples: &[f32]) -> f32 {
        if samples.is_empty() {
            return 0.0;
        }
        let sum_sq: f64 = samples.iter().map(|&s| (s as f64) * (s as f64)).sum();
        (sum_sq / samples.len() as f64).sqrt() as f32
    }

    #[test]
    fn synthesized_clips_are_finite_non_empty_and_within_headroom() {
        let cases = [
            (UiSfxKind::Move, 0),
            (UiSfxKind::Move, 1),
            (UiSfxKind::Move, 2),
            (UiSfxKind::Confirm, 0),
            (UiSfxKind::Back, 0),
            (UiSfxKind::Play, 0),
        ];

        for (kind, variant) in cases {
            let clip = synthesize_clip(kind, variant);
            assert!(!clip.is_empty(), "{kind:?} variant {variant} was empty");
            assert_eq!(clip.len() % 2, 0, "{kind:?} stereo length must be even");
            if kind == UiSfxKind::Play {
                assert!(
                    clip.len() >= (48_000.0 * 2.0 * 1.2) as usize,
                    "Play clip too short: {} samples",
                    clip.len()
                );
            }
            for &s in &clip {
                assert!(s.is_finite(), "{kind:?} produced non-finite sample");
                assert!(
                    s.abs() <= 1.0,
                    "{kind:?} exceeded headroom: {s}"
                );
            }
            let level = rms(&clip);
            assert!(level > 0.001, "{kind:?} RMS too quiet: {level}");
        }
    }

    #[test]
    fn move_variants_produce_distinct_waveforms() {
        let v0 = synthesize_clip(UiSfxKind::Move, 0);
        let v1 = synthesize_clip(UiSfxKind::Move, 1);
        let v2 = synthesize_clip(UiSfxKind::Move, 2);
        assert_ne!(v0, v1);
        assert_ne!(v1, v2);
        assert_ne!(v0, v2);
    }

    #[test]
    fn noop_engine_toggles_enabled_and_never_panics_on_rapid_playback() {
        let engine = UiSfxEngine::noop();
        assert!(!engine.is_enabled());

        for enabled in [true, false] {
            engine.set_enabled(enabled);
            assert_eq!(engine.is_enabled(), enabled);
            for _ in 0..100 {
                engine.play(UiSfxKind::Move);
                engine.play(UiSfxKind::Confirm);
                engine.play(UiSfxKind::Back);
                engine.play(UiSfxKind::Play);
            }
        }
    }
}
