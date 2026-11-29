use std::borrow::Cow;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use crate::archive::{DlvidArchive, DlvidHeader, VideoError};
use crate::audio::VideoAudioPlayer;
use crate::decode::{DecodedBgraFrame, decode_audio_f32, decode_frame_bgra};

const PREFETCH_CAPACITY: usize = 4;

struct SharedBuffer {
    frames: Mutex<VecDeque<DecodedBgraFrame>>,
    condvar: Condvar,
    target_index: AtomicUsize,
    cancelled: AtomicBool,
}

pub struct VideoPlaybackHandle {
    header: DlvidHeader,
    duration: Duration,
    shared: Arc<SharedBuffer>,
    audio: VideoAudioPlayer,
    worker: Mutex<Option<JoinHandle<()>>>,
}

impl VideoPlaybackHandle {
    pub fn spawn(archive_bytes: Cow<'static, [u8]>, audio_enabled: bool) -> Result<Self, VideoError> {
        let archive = DlvidArchive::from_bytes(&archive_bytes)?;
        let header = *archive.header();
        let duration = archive.duration();

        let audio = if audio_enabled {
            let (rate, channels, samples) = decode_audio_f32(&archive)?;
            VideoAudioPlayer::prepare(rate, channels, samples, true)
        } else {
            VideoAudioPlayer::prepare(0, 0, Vec::new(), false)
        };

        let shared = Arc::new(SharedBuffer {
            frames: Mutex::new(VecDeque::with_capacity(PREFETCH_CAPACITY)),
            condvar: Condvar::new(),
            target_index: AtomicUsize::new(0),
            cancelled: AtomicBool::new(false),
        });

        let thread_shared = Arc::clone(&shared);
        let worker = std::thread::Builder::new()
            .name("dolphin-video-decode".to_string())
            .spawn(move || {
                let Ok(archive) = DlvidArchive::from_bytes(&archive_bytes) else {
                    return;
                };
                let frame_count = archive.header().frame_count as usize;
                let mut next_to_decode = 0usize;

                loop {
                    if thread_shared.cancelled.load(Ordering::Acquire) {
                        break;
                    }

                    let target = thread_shared.target_index.load(Ordering::Acquire);
                    if next_to_decode < target {
                        next_to_decode = target;
                    }

                    if next_to_decode >= frame_count {
                        let guard = thread_shared.frames.lock().expect("frames mutex poisoned");
                        if thread_shared.cancelled.load(Ordering::Acquire) {
                            break;
                        }
                        let _guard = thread_shared
                            .condvar
                            .wait_timeout(guard, Duration::from_millis(16))
                            .expect("frames condvar wait failed");
                        continue;
                    }

                    let should_wait = {
                        let mut guard = thread_shared.frames.lock().expect("frames mutex poisoned");
                        while guard
                            .front()
                            .is_some_and(|frame| frame.index < target)
                        {
                            guard.pop_front();
                        }
                        guard.len() >= PREFETCH_CAPACITY
                            || next_to_decode >= target.saturating_add(PREFETCH_CAPACITY)
                    };

                    if should_wait {
                        let guard = thread_shared.frames.lock().expect("frames mutex poisoned");
                        if thread_shared.cancelled.load(Ordering::Acquire) {
                            break;
                        }
                        let _guard = thread_shared
                            .condvar
                            .wait_timeout(guard, Duration::from_millis(8))
                            .expect("frames condvar wait failed");
                        continue;
                    }

                    if let Some(jpeg) = archive.frame_jpeg(next_to_decode)
                        && let Ok(decoded) = decode_frame_bgra(next_to_decode, jpeg)
                    {
                        let mut guard = thread_shared.frames.lock().expect("frames mutex poisoned");
                        if !thread_shared.cancelled.load(Ordering::Acquire) {
                            guard.push_back(decoded);
                        }
                    }
                    next_to_decode += 1;
                }
            })
            .map_err(|err| VideoError::JpegDecode(format!("failed to spawn decoder: {err}")))?;

        Ok(Self {
            header,
            duration,
            shared,
            audio,
            worker: Mutex::new(Some(worker)),
        })
    }

    pub fn header(&self) -> &DlvidHeader {
        &self.header
    }

    pub fn duration(&self) -> Duration {
        self.duration
    }

    pub fn start_audio_and_clock(&self) {
        self.audio.start();
    }

    pub fn poll_frame_for(&self, target_index: usize) -> Option<DecodedBgraFrame> {
        self.shared
            .target_index
            .store(target_index, Ordering::Release);
        self.shared.condvar.notify_one();

        let mut guard = self.shared.frames.lock().expect("frames mutex poisoned");
        let mut chosen = None;
        while let Some(front) = guard.front() {
            if front.index <= target_index {
                chosen = guard.pop_front();
            } else {
                break;
            }
        }
        chosen
    }

    pub fn stop(&self) {
        if let Ok(mut guard) = self.shared.frames.lock() {
            self.shared.cancelled.store(true, Ordering::SeqCst);
            guard.clear();
            self.shared.condvar.notify_all();
        } else {
            self.shared.cancelled.store(true, Ordering::SeqCst);
            self.shared.condvar.notify_all();
        }
        self.audio.stop();
        if let Ok(mut handle_guard) = self.worker.lock()
            && let Some(handle) = handle_guard.take()
        {
            let _ = handle.join();
        }
    }
}

impl Drop for VideoPlaybackHandle {
    fn drop(&mut self) {
        self.stop();
    }
}
