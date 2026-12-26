mod synth;

pub use synth::synthesize_clip;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, SyncSender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rodio::buffer::SamplesBuffer;
use rodio::{OutputStream, OutputStreamHandle, Sink};
use synth::SAMPLE_RATE;

const DEDUP_WINDOW: Duration = Duration::from_millis(25);
const IDLE_SUSPEND_TIMEOUT: Duration = Duration::from_secs(5);
const DRAIN_POLL_INTERVAL: Duration = Duration::from_millis(50);
const MAX_DRAIN_WAIT: Duration = Duration::from_millis(2500);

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
    SetSuspended(bool),
}

#[cfg(test)]
fn apply_worker_cmd(cmd: SfxCmd, worker_enabled: &mut bool) -> Option<UiSfxKind> {
    let mut suspended = false;
    apply_worker_cmd_with_suspend(cmd, worker_enabled, &mut suspended)
}

fn apply_worker_cmd_with_suspend(
    cmd: SfxCmd,
    worker_enabled: &mut bool,
    worker_suspended: &mut bool,
) -> Option<UiSfxKind> {
    match cmd {
        SfxCmd::SetEnabled(enabled) => {
            *worker_enabled = enabled;
            None
        }
        SfxCmd::SetSuspended(suspended) => {
            *worker_suspended = suspended;
            None
        }
        SfxCmd::Play(kind) => (*worker_enabled && !*worker_suspended).then_some(kind),
    }
}

/// Abstract audio stream backend allowing deterministic testing of lazy-open,
/// FIFO drain, and idle auto-suspend behavior without a physical sound server.
trait SfxAudioBackend {
    /// Returns `true` when an underlying audio output stream is currently open.
    fn is_open(&self) -> bool;
    /// Opens the stream lazily if needed and plays `samples` for `kind`.
    fn play_clip(&mut self, kind: UiSfxKind, samples: Arc<Vec<f32>>);
    /// Returns `true` while any previously started clip is still actively playing.
    fn has_active_playback(&mut self) -> bool;
    /// Releases active sinks and closes the underlying audio output stream.
    fn close_stream(&mut self);
}

struct RodioBackend {
    stream: Option<(OutputStream, OutputStreamHandle)>,
    active_sinks: Vec<Sink>,
}

impl RodioBackend {
    fn new() -> Self {
        Self {
            stream: None,
            active_sinks: Vec::new(),
        }
    }
}

impl SfxAudioBackend for RodioBackend {
    fn is_open(&self) -> bool {
        self.stream.is_some()
    }

    fn play_clip(&mut self, _kind: UiSfxKind, samples: Arc<Vec<f32>>) {
        self.active_sinks.retain(|sink| !sink.empty());
        if self.stream.is_none() {
            match OutputStream::try_default() {
                Ok(pair) => self.stream = Some(pair),
                Err(_) => return,
            }
        }
        if let Some((_, ref stream_handle)) = self.stream
            && let Ok(sink) = Sink::try_new(stream_handle)
        {
            let buf = SamplesBuffer::new(2, SAMPLE_RATE, (*samples).clone());
            sink.append(buf);
            self.active_sinks.push(sink);
        }
    }

    fn has_active_playback(&mut self) -> bool {
        self.active_sinks.retain(|sink| !sink.empty());
        !self.active_sinks.is_empty()
    }

    fn close_stream(&mut self) {
        self.active_sinks.clear();
        self.stream = None;
    }
}

/// Lazily synthesized PCM clip cache owned by the SFX worker thread.
struct ClipBank {
    move_clips: [Option<Arc<Vec<f32>>>; 3],
    focus_clips: [Option<Arc<Vec<f32>>>; 3],
    move_idx: usize,
    focus_idx: usize,
    singles: [Option<Arc<Vec<f32>>>; UiSfxKind::COUNT],
}

impl ClipBank {
    fn new() -> Self {
        Self {
            move_clips: [None, None, None],
            focus_clips: [None, None, None],
            move_idx: 0,
            focus_idx: 0,
            singles: [const { None }; UiSfxKind::COUNT],
        }
    }

    fn get_or_synth(&mut self, kind: UiSfxKind) -> Arc<Vec<f32>> {
        match kind {
            UiSfxKind::Move => {
                let idx = self.move_idx % self.move_clips.len();
                self.move_idx = self.move_idx.wrapping_add(1);
                if let Some(ref clip) = self.move_clips[idx] {
                    return Arc::clone(clip);
                }
                let clip = Arc::new(synthesize_clip(UiSfxKind::Move, idx));
                self.move_clips[idx] = Some(Arc::clone(&clip));
                clip
            }
            UiSfxKind::Focus => {
                let idx = self.focus_idx % self.focus_clips.len();
                self.focus_idx = self.focus_idx.wrapping_add(1);
                if let Some(ref clip) = self.focus_clips[idx] {
                    return Arc::clone(clip);
                }
                let clip = Arc::new(synthesize_clip(UiSfxKind::Focus, idx));
                self.focus_clips[idx] = Some(Arc::clone(&clip));
                clip
            }
            other => {
                let idx = other.index();
                if let Some(ref clip) = self.singles[idx] {
                    return Arc::clone(clip);
                }
                let clip = Arc::new(synthesize_clip(other, 0));
                self.singles[idx] = Some(Arc::clone(&clip));
                clip
            }
        }
    }
}

/// Runs the SFX worker state machine: blocks with zero wakeups while the stream
/// is closed, drains any active FIFO clip before closing on disable/suspend,
/// cancels teardown if re-enabled/resumed during drain, and closes after
/// `idle_timeout` once playback finishes.
fn run_worker_loop<B: SfxAudioBackend>(
    rx: mpsc::Receiver<SfxCmd>,
    initial_enabled: bool,
    idle_timeout: Duration,
    drain_poll: Duration,
    max_drain: Duration,
    backend: &mut B,
) {
    let mut clips = ClipBank::new();
    let mut worker_enabled = initial_enabled;
    let mut worker_suspended = false;
    let mut idle_deadline: Option<Instant> = None;
    let mut drain_deadline: Option<Instant> = None;

    loop {
        let should_allow = worker_enabled && !worker_suspended;

        let next_cmd = if !backend.is_open() {
            idle_deadline = None;
            drain_deadline = None;
            match rx.recv() {
                Ok(cmd) => Some(cmd),
                Err(_) => break,
            }
        } else if !should_allow {
            idle_deadline = None;
            let now = Instant::now();
            let active = backend.has_active_playback();
            let deadline = *drain_deadline.get_or_insert(now + max_drain);
            if !active || now >= deadline {
                backend.close_stream();
                drain_deadline = None;
                continue;
            }
            let wait = deadline.saturating_duration_since(now).min(drain_poll);
            match rx.recv_timeout(wait) {
                Ok(cmd) => Some(cmd),
                Err(mpsc::RecvTimeoutError::Timeout) => None,
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        } else {
            drain_deadline = None;
            if backend.has_active_playback() {
                idle_deadline = None;
                match rx.recv_timeout(drain_poll) {
                    Ok(cmd) => Some(cmd),
                    Err(mpsc::RecvTimeoutError::Timeout) => None,
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                }
            } else {
                let now = Instant::now();
                let deadline = *idle_deadline.get_or_insert(now + idle_timeout);
                if now >= deadline {
                    backend.close_stream();
                    idle_deadline = None;
                    continue;
                }
                let wait = deadline.saturating_duration_since(now);
                match rx.recv_timeout(wait) {
                    Ok(cmd) => Some(cmd),
                    Err(mpsc::RecvTimeoutError::Timeout) => {
                        backend.close_stream();
                        idle_deadline = None;
                        None
                    }
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                }
            }
        };

        if let Some(cmd) = next_cmd
            && let Some(kind) =
                apply_worker_cmd_with_suspend(cmd, &mut worker_enabled, &mut worker_suspended)
        {
            idle_deadline = None;
            let clip = clips.get_or_synth(kind);
            backend.play_clip(kind, clip);
        }
    }
}

/// Thread-safe UI sound effects engine backed by a lazy, auto-suspending audio worker.
pub struct UiSfxEngine {
    enabled: Arc<AtomicBool>,
    suspended: Arc<AtomicBool>,
    dedup: Mutex<DedupState>,
    tx: Option<SyncSender<SfxCmd>>,
}

impl UiSfxEngine {
    /// Creates a new engine that lazily synthesizes clips and opens the audio stream
    /// only when enabled, unsuspended, and actually playing a cue.
    pub fn new(enabled: bool) -> Self {
        let enabled_flag = Arc::new(AtomicBool::new(enabled));
        let suspended_flag = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::sync_channel::<SfxCmd>(64);

        let _ = std::thread::Builder::new()
            .name("dolphin-ui-sfx".to_string())
            .spawn(move || {
                let mut backend = RodioBackend::new();
                run_worker_loop(
                    rx,
                    enabled,
                    IDLE_SUSPEND_TIMEOUT,
                    DRAIN_POLL_INTERVAL,
                    MAX_DRAIN_WAIT,
                    &mut backend,
                );
            });

        Self {
            enabled: enabled_flag,
            suspended: suspended_flag,
            dedup: Mutex::new(DedupState::new()),
            tx: Some(tx),
        }
    }

    /// Creates a no-op engine that tracks enabled/suspended flags without spawning a thread.
    pub fn noop() -> Self {
        Self {
            enabled: Arc::new(AtomicBool::new(false)),
            suspended: Arc::new(AtomicBool::new(false)),
            dedup: Mutex::new(DedupState::new()),
            tx: None,
        }
    }

    /// Enables or disables UI sound playback, draining any in-flight clip before closing the stream.
    pub fn set_enabled(&self, enabled: bool) {
        self.enabled.store(enabled, Ordering::Relaxed);
        if let Some(tx) = &self.tx {
            let _ = tx.try_send(SfxCmd::SetEnabled(enabled));
        }
    }

    /// Returns whether UI sound playback is enabled by user settings.
    pub fn is_enabled(&self) -> bool {
        self.enabled.load(Ordering::Relaxed)
    }

    /// Temporarily suspends or resumes audio output (e.g. while unfocused or a game is running),
    /// draining any preceding launch chime before releasing the audio stream.
    pub fn set_suspended(&self, suspended: bool) {
        let prev = self.suspended.swap(suspended, Ordering::AcqRel);
        if prev == suspended {
            return;
        }
        if let Some(tx) = &self.tx {
            let _ = tx.try_send(SfxCmd::SetSuspended(suspended));
        }
    }

    /// Returns whether audio output is currently suspended for low-power mode.
    pub fn is_suspended(&self) -> bool {
        self.suspended.load(Ordering::Acquire)
    }

    /// Queues playback of `kind` if enabled, unsuspended, and outside the dedup window.
    pub fn play(&self, kind: UiSfxKind) {
        if !self.is_enabled() || self.is_suspended() {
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

    struct FakeAudioBackend {
        is_open: bool,
        open_count: usize,
        close_count: usize,
        close_count_shared: Arc<std::sync::atomic::AtomicUsize>,
        played: Vec<UiSfxKind>,
        active_polls_remaining: Arc<std::sync::atomic::AtomicUsize>,
        played_notify: Option<mpsc::Sender<UiSfxKind>>,
    }

    impl FakeAudioBackend {
        fn new(active_polls_remaining: Arc<std::sync::atomic::AtomicUsize>) -> Self {
            Self {
                is_open: false,
                open_count: 0,
                close_count: 0,
                close_count_shared: Arc::new(std::sync::atomic::AtomicUsize::new(0)),
                played: Vec::new(),
                active_polls_remaining,
                played_notify: None,
            }
        }
    }

    impl SfxAudioBackend for FakeAudioBackend {
        fn is_open(&self) -> bool {
            self.is_open
        }

        fn play_clip(&mut self, kind: UiSfxKind, _samples: Arc<Vec<f32>>) {
            if !self.is_open {
                self.is_open = true;
                self.open_count += 1;
            }
            self.played.push(kind);
            if let Some(ref tx) = self.played_notify {
                let _ = tx.send(kind);
            }
        }

        fn has_active_playback(&mut self) -> bool {
            let rem = self.active_polls_remaining.load(Ordering::Acquire);
            if rem > 0 {
                self.active_polls_remaining.store(rem - 1, Ordering::Release);
                true
            } else {
                false
            }
        }

        fn close_stream(&mut self) {
            if self.is_open {
                self.is_open = false;
                self.close_count += 1;
                self.close_count_shared.fetch_add(1, Ordering::Release);
            }
        }
    }

    #[test]
    fn worker_never_opens_stream_when_started_disabled() {
        let (tx, rx) = mpsc::channel();
        tx.send(SfxCmd::Play(UiSfxKind::Move)).unwrap();
        drop(tx);
        let active = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let mut backend = FakeAudioBackend::new(active);
        run_worker_loop(
            rx,
            false,
            Duration::from_millis(60),
            Duration::from_millis(10),
            Duration::from_millis(200),
            &mut backend,
        );
        assert_eq!(backend.open_count, 0);
        assert!(!backend.is_open);
        assert!(backend.played.is_empty());
    }

    #[test]
    fn worker_suspends_stream_after_idle_timeout_and_reopens_on_next_play() {
        let (tx, rx) = mpsc::channel();
        let active = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let closes_shared = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let closes_worker = Arc::clone(&closes_shared);
        let (played_tx, played_rx) = mpsc::channel();
        let (done_tx, done_rx) = mpsc::channel();
        let worker = std::thread::spawn(move || {
            let mut backend = FakeAudioBackend::new(active);
            backend.close_count_shared = closes_worker;
            backend.played_notify = Some(played_tx);
            run_worker_loop(
                rx,
                true,
                Duration::from_millis(60),
                Duration::from_millis(10),
                Duration::from_millis(200),
                &mut backend,
            );
            done_tx
                .send((backend.open_count, backend.close_count, backend.is_open, backend.played))
                .unwrap();
        });

        tx.send(SfxCmd::Play(UiSfxKind::Move)).unwrap();
        assert_eq!(played_rx.recv_timeout(Duration::from_secs(2)).unwrap(), UiSfxKind::Move);
        let deadline = Instant::now() + Duration::from_secs(2);
        while closes_shared.load(Ordering::Acquire) < 1 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(closes_shared.load(Ordering::Acquire), 1, "expected idle close");

        tx.send(SfxCmd::Play(UiSfxKind::Confirm)).unwrap();
        assert_eq!(played_rx.recv_timeout(Duration::from_secs(2)).unwrap(), UiSfxKind::Confirm);
        drop(tx);
        worker.join().unwrap();

        let (opens, closes, is_open, played) = done_rx.recv().unwrap();
        assert_eq!(opens, 2, "stream should suspend on idle and reopen on next play");
        assert_eq!(closes, 1, "stream should close once after idle timeout");
        assert!(is_open, "stream should be open after second play until timeout");
        assert_eq!(played, vec![UiSfxKind::Move, UiSfxKind::Confirm]);
    }

    #[test]
    fn worker_drains_preceding_clip_before_closing_on_disable_or_suspend() {
        for cmd in [SfxCmd::SetEnabled(false), SfxCmd::SetSuspended(true)] {
            let (tx, rx) = mpsc::channel();
            let active = Arc::new(std::sync::atomic::AtomicUsize::new(2));
            let active_for_assert = Arc::clone(&active);
            let closes_shared = Arc::new(std::sync::atomic::AtomicUsize::new(0));
            let closes_worker = Arc::clone(&closes_shared);
            let worker = std::thread::spawn(move || {
                let mut backend = FakeAudioBackend::new(active);
                backend.close_count_shared = closes_worker;
                run_worker_loop(
                    rx,
                    true,
                    Duration::from_secs(5),
                    Duration::from_millis(15),
                    Duration::from_millis(300),
                    &mut backend,
                );
                (backend.open_count, backend.close_count, backend.is_open, backend.played)
            });

            tx.send(SfxCmd::Play(if matches!(cmd, SfxCmd::SetEnabled(false)) {
                UiSfxKind::ToggleOff
            } else {
                UiSfxKind::Play
            }))
            .unwrap();
            tx.send(cmd).unwrap();
            tx.send(SfxCmd::Play(UiSfxKind::Confirm)).unwrap();
            let deadline = Instant::now() + Duration::from_secs(5);
            while closes_shared.load(Ordering::Acquire) < 1 && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(10));
            }
            drop(tx);
            let (opens, closes, is_open, played) = worker.join().unwrap();
            assert_eq!(active_for_assert.load(Ordering::Acquire), 0, "must drain active playback");
            assert_eq!(opens, 1);
            assert_eq!(closes, 1);
            assert!(!is_open);
            assert_eq!(played.len(), 1, "subsequent Play after disable/suspend must be dropped");
        }
    }

    #[test]
    fn worker_cancels_pending_teardown_if_resumed_during_drain() {
        let (tx, rx) = mpsc::channel();
        let active = Arc::new(std::sync::atomic::AtomicUsize::new(8));
        let (played_tx, played_rx) = mpsc::channel();
        let worker = std::thread::spawn(move || {
            let mut backend = FakeAudioBackend::new(active);
            backend.played_notify = Some(played_tx);
            run_worker_loop(
                rx,
                true,
                Duration::from_secs(5),
                Duration::from_millis(20),
                Duration::from_millis(500),
                &mut backend,
            );
            (backend.open_count, backend.close_count, backend.is_open, backend.played)
        });

        tx.send(SfxCmd::Play(UiSfxKind::Play)).unwrap();
        assert_eq!(played_rx.recv_timeout(Duration::from_secs(5)).unwrap(), UiSfxKind::Play);
        tx.send(SfxCmd::SetSuspended(true)).unwrap();
        std::thread::sleep(Duration::from_millis(25));
        tx.send(SfxCmd::SetSuspended(false)).unwrap();
        tx.send(SfxCmd::Play(UiSfxKind::Focus)).unwrap();
        assert_eq!(played_rx.recv_timeout(Duration::from_secs(5)).unwrap(), UiSfxKind::Focus);
        drop(tx);

        let (opens, closes, is_open, played) = worker.join().unwrap();
        assert_eq!(opens, 1, "resume during drain must keep existing stream open");
        assert_eq!(closes, 0, "resume during drain must cancel pending close");
        assert!(is_open);
        assert_eq!(played, vec![UiSfxKind::Play, UiSfxKind::Focus]);
    }

    #[test]
    fn noop_engine_toggles_suspended_state_safely() {
        let engine = UiSfxEngine::noop();
        assert!(!engine.is_suspended());
        engine.set_suspended(true);
        assert!(engine.is_suspended());
        engine.set_suspended(false);
        assert!(!engine.is_suspended());
    }
}
