use std::fmt;
use std::time::Duration;

pub const HXVID_MAGIC: [u8; 8] = *b"HXVID001";
pub const HXVID_HEADER_LEN: usize = 44;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VideoError {
    TruncatedHeader,
    InvalidMagic,
    InvalidDimensions,
    InvalidFps,
    EmptyVideo,
    OutOfBounds(&'static str),
    JpegDecode(String),
    AudioDecode(String),
}

impl fmt::Display for VideoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TruncatedHeader => write!(f, "hxvid header is truncated"),
            Self::InvalidMagic => write!(f, "invalid hxvid magic"),
            Self::InvalidDimensions => write!(f, "invalid video dimensions"),
            Self::InvalidFps => write!(f, "invalid video fps"),
            Self::EmptyVideo => write!(f, "hxvid archive contains zero frames"),
            Self::OutOfBounds(ctx) => write!(f, "hxvid slice out of bounds: {ctx}"),
            Self::JpegDecode(err) => write!(f, "jpeg decode error: {err}"),
            Self::AudioDecode(err) => write!(f, "audio decode error: {err}"),
        }
    }
}

impl std::error::Error for VideoError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HxvidHeader {
    pub width: u32,
    pub height: u32,
    pub fps_num: u32,
    pub fps_den: u32,
    pub frame_count: u32,
    pub audio_sample_rate: u32,
    pub audio_channels: u16,
    pub audio_zstd_offset: u32,
    pub audio_zstd_len: u32,
}

#[derive(Debug, Clone, Copy)]
struct FrameEntry {
    offset: usize,
    len: usize,
}

#[derive(Debug, Clone)]
pub struct HxvidArchive<'a> {
    bytes: &'a [u8],
    header: HxvidHeader,
    frames: Vec<FrameEntry>,
}

fn read_u32_le(bytes: &[u8], offset: usize) -> Result<u32, VideoError> {
    let slice = bytes
        .get(offset..offset + 4)
        .ok_or(VideoError::TruncatedHeader)?;
    Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn read_u16_le(bytes: &[u8], offset: usize) -> Result<u16, VideoError> {
    let slice = bytes
        .get(offset..offset + 2)
        .ok_or(VideoError::TruncatedHeader)?;
    Ok(u16::from_le_bytes([slice[0], slice[1]]))
}

impl<'a> HxvidArchive<'a> {
    pub fn from_bytes(bytes: &'a [u8]) -> Result<Self, VideoError> {
        if bytes.len() < HXVID_HEADER_LEN {
            return Err(VideoError::TruncatedHeader);
        }
        if bytes[0..8] != HXVID_MAGIC {
            return Err(VideoError::InvalidMagic);
        }

        let width = read_u32_le(bytes, 8)?;
        let height = read_u32_le(bytes, 12)?;
        let fps_num = read_u32_le(bytes, 16)?;
        let fps_den = read_u32_le(bytes, 20)?;
        let frame_count = read_u32_le(bytes, 24)?;
        let audio_sample_rate = read_u32_le(bytes, 28)?;
        let audio_channels = read_u16_le(bytes, 32)?;
        let _flags = read_u16_le(bytes, 34)?;
        let audio_zstd_offset = read_u32_le(bytes, 36)?;
        let audio_zstd_len = read_u32_le(bytes, 40)?;

        if width == 0 || height == 0 {
            return Err(VideoError::InvalidDimensions);
        }
        if fps_num == 0 || fps_den == 0 {
            return Err(VideoError::InvalidFps);
        }
        if frame_count == 0 {
            return Err(VideoError::EmptyVideo);
        }

        let audio_end = (audio_zstd_offset as usize)
            .checked_add(audio_zstd_len as usize)
            .ok_or(VideoError::OutOfBounds("audio_zstd_offset + len overflow"))?;
        if audio_end > bytes.len() {
            return Err(VideoError::OutOfBounds("audio_zstd exceeds archive"));
        }

        let table_bytes = (frame_count as usize)
            .checked_mul(8)
            .ok_or(VideoError::OutOfBounds("frame table size overflow"))?;
        let table_end = HXVID_HEADER_LEN
            .checked_add(table_bytes)
            .ok_or(VideoError::OutOfBounds("frame table end overflow"))?;
        if table_end > bytes.len() {
            return Err(VideoError::OutOfBounds("frame table exceeds archive"));
        }

        let mut frames = Vec::with_capacity(frame_count as usize);
        for i in 0..(frame_count as usize) {
            let entry_off = HXVID_HEADER_LEN + i * 8;
            let offset = read_u32_le(bytes, entry_off)? as usize;
            let len = read_u32_le(bytes, entry_off + 4)? as usize;
            let end = offset
                .checked_add(len)
                .ok_or(VideoError::OutOfBounds("frame offset + len overflow"))?;
            if end > bytes.len() {
                return Err(VideoError::OutOfBounds("frame slice exceeds archive"));
            }
            frames.push(FrameEntry { offset, len });
        }

        Ok(Self {
            bytes,
            header: HxvidHeader {
                width,
                height,
                fps_num,
                fps_den,
                frame_count,
                audio_sample_rate,
                audio_channels,
                audio_zstd_offset,
                audio_zstd_len,
            },
            frames,
        })
    }

    pub fn header(&self) -> &HxvidHeader {
        &self.header
    }

    pub fn duration(&self) -> Duration {
        let total_nanos = (self.header.frame_count as u128)
            .saturating_mul(self.header.fps_den as u128)
            .saturating_mul(1_000_000_000u128)
            / (self.header.fps_num as u128);
        Duration::from_nanos(total_nanos.min(u64::MAX as u128) as u64)
    }

    pub fn frame_jpeg(&self, index: usize) -> Option<&'a [u8]> {
        let entry = self.frames.get(index)?;
        self.bytes.get(entry.offset..entry.offset + entry.len)
    }

    pub fn audio_zstd(&self) -> &'a [u8] {
        let start = self.header.audio_zstd_offset as usize;
        let end = start + self.header.audio_zstd_len as usize;
        &self.bytes[start..end]
    }

    pub fn frame_index_at(&self, elapsed: Duration) -> usize {
        let max_idx = (self.header.frame_count as usize).saturating_sub(1);
        let idx = elapsed
            .as_nanos()
            .saturating_mul(self.header.fps_num as u128)
            / (1_000_000_000u128.saturating_mul(self.header.fps_den as u128));
        (idx.min(max_idx as u128)) as usize
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_test_hxvid(
        width: u32,
        height: u32,
        fps_num: u32,
        fps_den: u32,
        frames: &[&[u8]],
        audio_zstd: &[u8],
    ) -> Vec<u8> {
        let frame_count = frames.len() as u32;
        let table_len = frames.len() * 8;
        let audio_offset = (HXVID_HEADER_LEN + table_len) as u32;
        let audio_len = audio_zstd.len() as u32;

        let mut out = Vec::new();
        out.extend_from_slice(&HXVID_MAGIC);
        out.extend_from_slice(&width.to_le_bytes());
        out.extend_from_slice(&height.to_le_bytes());
        out.extend_from_slice(&fps_num.to_le_bytes());
        out.extend_from_slice(&fps_den.to_le_bytes());
        out.extend_from_slice(&frame_count.to_le_bytes());
        out.extend_from_slice(&48_000u32.to_le_bytes());
        out.extend_from_slice(&2u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&audio_offset.to_le_bytes());
        out.extend_from_slice(&audio_len.to_le_bytes());

        let mut cursor = audio_offset as usize + audio_zstd.len();
        for f in frames {
            out.extend_from_slice(&(cursor as u32).to_le_bytes());
            out.extend_from_slice(&(f.len() as u32).to_le_bytes());
            cursor += f.len();
        }
        out.extend_from_slice(audio_zstd);
        for f in frames {
            out.extend_from_slice(f);
        }
        out
    }

    #[test]
    fn parses_valid_hxvid_roundtrip_and_frame_index_at() {
        let bytes = build_test_hxvid(
            1920,
            1080,
            60,
            1,
            &[b"frame0", b"frame1", b"frame2"],
            b"zstd_audio",
        );
        let archive = HxvidArchive::from_bytes(&bytes).expect("valid hxvid");
        assert_eq!(archive.header().width, 1920);
        assert_eq!(archive.header().height, 1080);
        assert_eq!(archive.header().frame_count, 3);
        assert_eq!(archive.frame_jpeg(0), Some(b"frame0".as_slice()));
        assert_eq!(archive.frame_jpeg(2), Some(b"frame2".as_slice()));
        assert_eq!(archive.frame_jpeg(3), None);
        assert_eq!(archive.audio_zstd(), b"zstd_audio");
        assert_eq!(archive.duration(), Duration::from_millis(50));
        assert_eq!(archive.frame_index_at(Duration::ZERO), 0);
        assert_eq!(archive.frame_index_at(Duration::from_millis(20)), 1);
        assert_eq!(archive.frame_index_at(Duration::from_secs(10)), 2);
    }

    #[test]
    fn rejects_bad_magic_truncated_header_zero_fps_and_oob_offsets() {
        assert!(HxvidArchive::from_bytes(b"SHORT").is_err());

        let mut bad_magic = build_test_hxvid(16, 16, 60, 1, &[b"a"], b"b");
        bad_magic[0] = b'X';
        assert!(HxvidArchive::from_bytes(&bad_magic).is_err());

        let zero_fps = build_test_hxvid(16, 16, 60, 0, &[b"a"], b"b");
        assert!(HxvidArchive::from_bytes(&zero_fps).is_err());

        let zero_frames = build_test_hxvid(16, 16, 60, 1, &[], b"b");
        assert!(HxvidArchive::from_bytes(&zero_frames).is_err());

        let mut oob = build_test_hxvid(16, 16, 60, 1, &[b"a"], b"b");
        oob[HXVID_HEADER_LEN..HXVID_HEADER_LEN + 4].copy_from_slice(&u32::MAX.to_le_bytes());
        oob[HXVID_HEADER_LEN + 4..HXVID_HEADER_LEN + 8].copy_from_slice(&16u32.to_le_bytes());
        assert!(HxvidArchive::from_bytes(&oob).is_err());
    }
}
