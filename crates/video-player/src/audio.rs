use std::sync::mpsc::{self, SyncSender};

use rodio::buffer::SamplesBuffer;
use rodio::{OutputStream, Sink};

enum AudioCmd {
    Start,
    Stop,
}

pub struct VideoAudioPlayer {
    tx: Option<SyncSender<AudioCmd>>,
}

impl VideoAudioPlayer {
    pub fn prepare(sample_rate: u32, channels: u16, samples: Vec<f32>, enabled: bool) -> Self {
        if !enabled || samples.is_empty() || sample_rate == 0 || channels == 0 {
            return Self { tx: None };
        }

        let (tx, rx) = mpsc::sync_channel::<AudioCmd>(4);
        let _ = std::thread::Builder::new()
            .name("dolphin-video-audio".to_string())
            .spawn(move || {
                let Ok((_stream, stream_handle)) = OutputStream::try_default() else {
                    return;
                };
                let Ok(sink) = Sink::try_new(&stream_handle) else {
                    return;
                };
                sink.pause();
                sink.append(SamplesBuffer::new(channels, sample_rate, samples));

                while let Ok(cmd) = rx.recv() {
                    match cmd {
                        AudioCmd::Start => sink.play(),
                        AudioCmd::Stop => {
                            sink.stop();
                            break;
                        }
                    }
                }
            });

        Self { tx: Some(tx) }
    }

    pub fn start(&self) {
        if let Some(tx) = &self.tx {
            let _ = tx.try_send(AudioCmd::Start);
        }
    }

    pub fn stop(&self) {
        if let Some(tx) = &self.tx {
            let _ = tx.try_send(AudioCmd::Stop);
        }
    }
}
