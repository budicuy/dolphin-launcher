mod synth;

pub use synth::synthesize_clip;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, SyncSender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rodio::buffer::SamplesBuffer;
use rodio::{OutputStream, Sink};
use synth::SAMPLE_RATE;

const DEDUP_WINDOW: Duration = Duration::from_millis(25);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiSfxKind {
    Move,
    Focus,
    Confirm,
    Back,
    Play,
    ToggleOn,
    ToggleOff,
    MenuOpen,
}

impl UiSfxKind {
    pub const COUNT: usize = 8;

    pub const fn index(self) -> usize {
        match self {
            Self::Move => 0,
            Self::Focus => 1,
            Self::Confirm => 2,
            Self::Back => 3,
            Self::Play => 4,
            Self::ToggleOn => 5,
            Self::ToggleOff => 6,
            Self::MenuOpen => 7,
        }
    }
}

struct DedupState {
    last_sent: [Option<Instant>; UiSfxKind::COUNT],
}

impl DedupState {
    fn new() -> Self {
        Self {
            last_sent: [None; UiSfxKind::COUNT],
        }
    }

    fn within_window(&self, kind: UiSfxKind, now: Instant) -> bool {
        self.last_sent[kind.index()]
            .is_some_and(|prev| now.saturating_duration_since(prev) < DEDUP_WINDOW)
    }

    fn should_emit(&mut self, kind: UiSfxKind, now: Instant) -> bool {
        if self.within_window(kind, now) {
            return false;
        }
        if kind == UiSfxKind::Confirm
            && [
                UiSfxKind::ToggleOn,
                UiSfxKind::ToggleOff,
                UiSfxKind::MenuOpen,
                UiSfxKind::Play,
                UiSfxKind::Back,
                UiSfxKind::Focus,
            ]
            .into_iter()
            .any(|specific| self.within_window(specific, now))
        {
            return false;
        }
        if kind == UiSfxKind::Focus && self.within_window(UiSfxKind::Move, now) {
            return false;
        }
        if kind == UiSfxKind::Move && self.within_window(UiSfxKind::Focus, now) {
            return false;
        }
        self.last_sent[kind.index()] = Some(now);
        true
    }
}

enum SfxCmd {
    Play(UiSfxKind),
    SetEnabled(bool),
}

fn apply_worker_cmd(cmd: SfxCmd, worker_enabled: &mut bool) -> Option<UiSfxKind> {
    match cmd {
        SfxCmd::SetEnabled(enabled) => {
            *worker_enabled = enabled;
            None
        }
        SfxCmd::Play(kind) => worker_enabled.then_some(kind),
    }
}

pub struct UiSfxEngine {
    enabled: Arc<AtomicBool>,
    dedup: Mutex<DedupState>,
    tx: Option<SyncSender<SfxCmd>>,
}

impl UiSfxEngine {
    pub fn new(enabled: bool) -> Self {
        let enabled_flag = Arc::new(AtomicBool::new(enabled));
        let (tx, rx) = mpsc::sync_channel::<SfxCmd>(64);

        let _ = std::thread::Builder::new()
            .name("dolphin-ui-sfx".to_string())
            .spawn(move || {
                // Pre-render all 12 clips once off the main thread.
                let move_clips = [
                    Arc::new(synthesize_clip(UiSfxKind::Move, 0)),
                    Arc::new(synthesize_clip(UiSfxKind::Move, 1)),
                    Arc::new(synthesize_clip(UiSfxKind::Move, 2)),
                ];
                let focus_clips = [
                    Arc::new(synthesize_clip(UiSfxKind::Focus, 0)),
                    Arc::new(synthesize_clip(UiSfxKind::Focus, 1)),
                    Arc::new(synthesize_clip(UiSfxKind::Focus, 2)),
                ];
                let confirm_clip = Arc::new(synthesize_clip(UiSfxKind::Confirm, 0));
                let back_clip = Arc::new(synthesize_clip(UiSfxKind::Back, 0));
                let play_clip = Arc::new(synthesize_clip(UiSfxKind::Play, 0));
                let toggle_on_clip = Arc::new(synthesize_clip(UiSfxKind::ToggleOn, 0));
                let toggle_off_clip = Arc::new(synthesize_clip(UiSfxKind::ToggleOff, 0));
                let menu_open_clip = Arc::new(synthesize_clip(UiSfxKind::MenuOpen, 0));

                let Ok((_stream, stream_handle)) = OutputStream::try_default() else {
                    // No audio output device available; drain silently.
                    while rx.recv().is_ok() {}
                    return;
                };

                let mut worker_enabled = enabled;
                let mut move_idx = 0usize;
                let mut focus_idx = 0usize;
                while let Ok(cmd) = rx.recv() {
                    let Some(kind) = apply_worker_cmd(cmd, &mut worker_enabled) else {
                        continue;
                    };
                    let clip = match kind {
                        UiSfxKind::Move => {
                            let c = Arc::clone(&move_clips[move_idx % move_clips.len()]);
                            move_idx = move_idx.wrapping_add(1);
                            c
                        }
                        UiSfxKind::Focus => {
                            let c = Arc::clone(&focus_clips[focus_idx % focus_clips.len()]);
                            focus_idx = focus_idx.wrapping_add(1);
                            c
                        }
                        UiSfxKind::Confirm => Arc::clone(&confirm_clip),
                        UiSfxKind::Back => Arc::clone(&back_clip),
                        UiSfxKind::Play => Arc::clone(&play_clip),
                        UiSfxKind::ToggleOn => Arc::clone(&toggle_on_clip),
                        UiSfxKind::ToggleOff => Arc::clone(&toggle_off_clip),
                        UiSfxKind::MenuOpen => Arc::clone(&menu_open_clip),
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
            dedup: Mutex::new(DedupState::new()),
            tx: Some(tx),
        }
    }

    pub fn noop() -> Self {
        Self {
            enabled: Arc::new(AtomicBool::new(false)),
            dedup: Mutex::new(DedupState::new()),
            tx: None,
        }
    }

    pub fn set_enabled(&self, enabled: bool) {
        self.enabled.store(enabled, Ordering::Relaxed);
        if let Some(tx) = &self.tx {
            let _ = tx.try_send(SfxCmd::SetEnabled(enabled));
        }
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled.load(Ordering::Relaxed)
    }

    pub fn play(&self, kind: UiSfxKind) {
        if !self.is_enabled() {
            return;
        }
        let allowed = match self.dedup.lock() {
            Ok(mut guard) => guard.should_emit(kind, Instant::now()),
            Err(poisoned) => poisoned.into_inner().should_emit(kind, Instant::now()),
        };
        if !allowed {
            return;
        }
        if let Some(tx) = &self.tx {
            let _ = tx.try_send(SfxCmd::Play(kind));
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
            (UiSfxKind::Focus, 0),
            (UiSfxKind::Focus, 1),
            (UiSfxKind::Focus, 2),
            (UiSfxKind::Confirm, 0),
            (UiSfxKind::Back, 0),
            (UiSfxKind::Play, 0),
            (UiSfxKind::ToggleOn, 0),
            (UiSfxKind::ToggleOff, 0),
            (UiSfxKind::MenuOpen, 0),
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
    fn focus_variants_produce_distinct_waveforms() {
        let v0 = synthesize_clip(UiSfxKind::Focus, 0);
        let v1 = synthesize_clip(UiSfxKind::Focus, 1);
        let v2 = synthesize_clip(UiSfxKind::Focus, 2);
        assert_ne!(v0, v1);
        assert_ne!(v1, v2);
        assert_ne!(v0, v2);
    }

    #[test]
    fn focus_variants_match_original_move_bit_for_bit() {
        for variant in 0..3 {
            assert_eq!(
                synthesize_clip(UiSfxKind::Focus, variant),
                synthesize_clip(UiSfxKind::Move, variant),
                "Focus variant {variant} must stay bit-identical to original Move"
            );
        }
    }

    #[test]
    fn opsi_d_clips_match_natural_master_rms_levels() {
        let targets = [
            (UiSfxKind::Focus, 0, -25.35_f32),
            (UiSfxKind::Focus, 1, -25.19_f32),
            (UiSfxKind::Focus, 2, -25.29_f32),
            (UiSfxKind::ToggleOn, 0, -21.20_f32),
            (UiSfxKind::ToggleOff, 0, -23.60_f32),
            (UiSfxKind::MenuOpen, 0, -24.95_f32),
        ];

        for (kind, variant, target_db) in targets {
            let clip = synthesize_clip(kind, variant);
            let actual_db = 20.0 * rms(&clip).max(1e-6).log10();
            let peak = clip.iter().fold(0.0_f32, |m, &s| m.max(s.abs()));
            assert!(
                (actual_db - target_db).abs() <= 0.5,
                "{kind:?} v{variant} RMS {actual_db:.2} dB missed target {target_db:.2} dB"
            );
            assert!(peak <= 0.9601, "{kind:?} v{variant} peak {peak} exceeded 0.96");
        }
    }

    #[test]
    fn dedup_state_suppresses_duplicates_and_generic_confirm_within_25ms() {
        let mut dedup = DedupState::new();
        let t0 = std::time::Instant::now();
        let ms = std::time::Duration::from_millis;

        assert!(dedup.should_emit(UiSfxKind::Focus, t0));
        assert!(!dedup.should_emit(UiSfxKind::Focus, t0 + ms(10)));
        assert!(dedup.should_emit(UiSfxKind::Focus, t0 + ms(80)));

        // ToggleOn suppresses trailing generic Confirm within 25ms, allows after.
        assert!(dedup.should_emit(UiSfxKind::ToggleOn, t0 + ms(100)));
        assert!(!dedup.should_emit(UiSfxKind::Confirm, t0 + ms(110)));
        assert!(dedup.should_emit(UiSfxKind::Confirm, t0 + ms(140)));

        // Every specific cue suppresses trailing generic Confirm within 25ms.
        let mut base = 200u64;
        for specific in [
            UiSfxKind::ToggleOff,
            UiSfxKind::MenuOpen,
            UiSfxKind::Play,
            UiSfxKind::Back,
            UiSfxKind::Focus,
        ] {
            assert!(dedup.should_emit(specific, t0 + ms(base)));
            assert!(
                !dedup.should_emit(UiSfxKind::Confirm, t0 + ms(base + 10)),
                "Confirm should be suppressed right after {specific:?}"
            );
            base += 50;
        }

        // Move and Focus cross-suppress within 25ms.
        assert!(dedup.should_emit(UiSfxKind::Move, t0 + ms(500)));
        assert!(!dedup.should_emit(UiSfxKind::Focus, t0 + ms(510)));
        assert!(dedup.should_emit(UiSfxKind::Focus, t0 + ms(540)));
        assert!(!dedup.should_emit(UiSfxKind::Move, t0 + ms(550)));

        // Generic Confirm never suppresses a specific cue.
        assert!(dedup.should_emit(UiSfxKind::Confirm, t0 + ms(600)));
        assert!(dedup.should_emit(UiSfxKind::MenuOpen, t0 + ms(605)));
    }

    #[test]
    fn fifo_sfx_cmd_delivers_toggle_off_before_disable_and_drops_after() {
        let mut enabled = true;
        let mut played = Vec::new();
        let queue = [
            SfxCmd::Play(UiSfxKind::ToggleOff),
            SfxCmd::SetEnabled(false),
            SfxCmd::Play(UiSfxKind::Confirm),
            SfxCmd::SetEnabled(true),
            SfxCmd::Play(UiSfxKind::ToggleOn),
        ];
        for cmd in queue {
            if let Some(kind) = apply_worker_cmd(cmd, &mut enabled) {
                played.push(kind);
            }
        }
        assert_eq!(played, vec![UiSfxKind::ToggleOff, UiSfxKind::ToggleOn]);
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

    #[test]
    fn all_clips_match_pre_oncelock_bit_exact_checksum() {
        let cases = [
            (UiSfxKind::Move, 0),
            (UiSfxKind::Move, 1),
            (UiSfxKind::Move, 2),
            (UiSfxKind::Focus, 0),
            (UiSfxKind::Focus, 1),
            (UiSfxKind::Focus, 2),
            (UiSfxKind::Confirm, 0),
            (UiSfxKind::Back, 0),
            (UiSfxKind::Play, 0),
            (UiSfxKind::ToggleOn, 0),
            (UiSfxKind::ToggleOff, 0),
            (UiSfxKind::MenuOpen, 0),
        ];

        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        for (kind, variant) in cases {
            for sample in synthesize_clip(kind, variant) {
                for b in sample.to_bits().to_le_bytes() {
                    hash ^= u64::from(b);
                    hash = hash.wrapping_mul(0x0100_0000_01b3);
                }
            }
        }
        assert_eq!(
            hash, 5_932_982_844_506_474_736,
            "synthesized clips changed relative to pre-OnceLock baseline"
        );
    }
}
