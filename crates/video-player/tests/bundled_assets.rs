use std::borrow::Cow;
use std::path::PathBuf;
use std::time::Duration;

use dolphin_video_player::{
    DlvidArchive, VideoPlaybackHandle, decode_audio_f32, decode_frame_bgra,
};

fn asset_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../assets/videos")
        .join(name)
}

#[test]
fn decodes_first_frame_and_audio_from_bundled_startup_and_mode_transition_dlvid() {
    let cases = [
        ("startup.dlvid", 270u32),
        ("mode_transition.dlvid", 99u32),
    ];

    for (filename, expected_frames) in cases {
        let bytes = std::fs::read(asset_path(filename)).expect("read bundled dlvid");
        let archive = DlvidArchive::from_bytes(&bytes).expect("parse bundled dlvid");
        assert_eq!(archive.header().width, 1920);
        assert_eq!(archive.header().height, 1080);
        assert_eq!(archive.header().fps_num, 60);
        assert_eq!(archive.header().fps_den, 1);
        assert_eq!(archive.header().frame_count, expected_frames);

        let first_jpeg = archive.frame_jpeg(0).expect("frame 0 jpeg");
        let frame = decode_frame_bgra(0, first_jpeg).expect("decode frame 0 to bgra");
        assert_eq!(frame.width, 1920);
        assert_eq!(frame.height, 1080);
        assert_eq!(frame.bgra.len(), 1920 * 1080 * 4);

        let (rate, channels, samples) = decode_audio_f32(&archive).expect("decode audio");
        assert_eq!(rate, 48_000);
        assert_eq!(channels, 2);
        assert!(!samples.is_empty());

        let handle =
            VideoPlaybackHandle::spawn(Cow::Owned(bytes), false).expect("spawn playback handle");
        let mut polled = None;
        for _ in 0..50 {
            if let Some(f) = handle.poll_frame_for(0) {
                polled = Some(f);
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let polled = polled.expect("worker pre-decoded frame 0");
        assert_eq!(polled.index, 0);
        assert_eq!(polled.bgra.len(), 1920 * 1080 * 4);
        handle.stop();
    }
}
