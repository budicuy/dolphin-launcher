use zune_core::bytestream::ZCursor;
use zune_core::colorspace::ColorSpace;
use zune_core::options::DecoderOptions;
use zune_jpeg::JpegDecoder;

use crate::archive::{HxvidArchive, VideoError};

#[derive(Debug, Clone)]
pub struct DecodedBgraFrame {
    pub index: usize,
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

pub fn decode_frame_bgra(index: usize, jpeg_bytes: &[u8]) -> Result<DecodedBgraFrame, VideoError> {
    let options = DecoderOptions::new_fast().jpeg_set_out_colorspace(ColorSpace::BGRA);
    let mut decoder = JpegDecoder::new_with_options(ZCursor::new(jpeg_bytes), options);
    let bgra = decoder
        .decode()
        .map_err(|err| VideoError::JpegDecode(format!("{err:?}")))?;
    let (width, height) = decoder
        .dimensions()
        .ok_or_else(|| VideoError::JpegDecode("missing decoded dimensions".to_string()))?;

    Ok(DecodedBgraFrame {
        index,
        width: width as u32,
        height: height as u32,
        bgra,
    })
}

pub fn decode_audio_f32(archive: &HxvidArchive<'_>) -> Result<(u32, u16, Vec<f32>), VideoError> {
    let compressed = archive.audio_zstd();
    let header = archive.header();
    if compressed.is_empty() {
        return Ok((header.audio_sample_rate, header.audio_channels, Vec::new()));
    }

    let raw_pcm = zstd::decode_all(compressed)
        .map_err(|err| VideoError::AudioDecode(format!("zstd decode failed: {err}")))?;
    if !raw_pcm.len().is_multiple_of(2) {
        return Err(VideoError::AudioDecode(
            "decoded PCM byte length is not even".to_string(),
        ));
    }

    let mut samples = Vec::with_capacity(raw_pcm.len() / 2);
    let (chunks, _) = raw_pcm.as_chunks::<2>();
    for chunk in chunks {
        let sample = i16::from_le_bytes(*chunk);
        samples.push(sample as f32 / 32768.0);
    }

    Ok((header.audio_sample_rate, header.audio_channels, samples))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::archive::{HXVID_HEADER_LEN, HXVID_MAGIC, HxvidArchive};

    #[test]
    fn decodes_minimal_jpeg_to_bgra8_and_zstd_pcm_to_f32() {
        let img = image::RgbImage::from_fn(4, 2, |x, _y| {
            if x < 2 {
                image::Rgb([255, 0, 0])
            } else {
                image::Rgb([0, 0, 255])
            }
        });
        let mut jpeg_buf = Vec::new();
        image::DynamicImage::ImageRgb8(img)
            .write_to(
                &mut std::io::Cursor::new(&mut jpeg_buf),
                image::ImageFormat::Jpeg,
            )
            .expect("encode jpeg");

        let decoded = decode_frame_bgra(7, &jpeg_buf).expect("decode bgra");
        assert_eq!(decoded.index, 7);
        assert_eq!(decoded.width, 4);
        assert_eq!(decoded.height, 2);
        assert_eq!(decoded.bgra.len(), 4 * 2 * 4);
        assert!(decoded.bgra[2] > decoded.bgra[0]);
        assert_eq!(decoded.bgra[3], 255);

        let pcm_i16: [i16; 4] = [0, 16384, -16384, i16::MAX];
        let mut raw_pcm = Vec::new();
        for s in pcm_i16 {
            raw_pcm.extend_from_slice(&s.to_le_bytes());
        }
        let compressed_audio = zstd::encode_all(raw_pcm.as_slice(), 3).expect("zstd encode");

        let table_len = 8u32;
        let audio_offset = (HXVID_HEADER_LEN as u32) + table_len;
        let audio_len = compressed_audio.len() as u32;
        let frame_offset = audio_offset + audio_len;
        let frame_len = jpeg_buf.len() as u32;

        let mut hxvid = Vec::new();
        hxvid.extend_from_slice(&HXVID_MAGIC);
        hxvid.extend_from_slice(&4u32.to_le_bytes());
        hxvid.extend_from_slice(&2u32.to_le_bytes());
        hxvid.extend_from_slice(&60u32.to_le_bytes());
        hxvid.extend_from_slice(&1u32.to_le_bytes());
        hxvid.extend_from_slice(&1u32.to_le_bytes());
        hxvid.extend_from_slice(&48_000u32.to_le_bytes());
        hxvid.extend_from_slice(&2u16.to_le_bytes());
        hxvid.extend_from_slice(&0u16.to_le_bytes());
        hxvid.extend_from_slice(&audio_offset.to_le_bytes());
        hxvid.extend_from_slice(&audio_len.to_le_bytes());
        hxvid.extend_from_slice(&frame_offset.to_le_bytes());
        hxvid.extend_from_slice(&frame_len.to_le_bytes());
        hxvid.extend_from_slice(&compressed_audio);
        hxvid.extend_from_slice(&jpeg_buf);

        let archive = HxvidArchive::from_bytes(&hxvid).expect("valid archive");
        let (rate, channels, samples) = decode_audio_f32(&archive).expect("decode audio");
        assert_eq!(rate, 48_000);
        assert_eq!(channels, 2);
        assert_eq!(samples.len(), 4);
        assert!((samples[0] - 0.0).abs() < 1e-6);
        assert!((samples[1] - 0.5).abs() < 1e-4);
        assert!((samples[2] + 0.5).abs() < 1e-4);
    }
}
