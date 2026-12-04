use base64::Engine;
use rusty_chromaprint::{Configuration, FingerprintCompressor, Fingerprinter};
use std::fmt;
use std::fs::File;
use std::path::Path;
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{DecoderOptions, CODEC_TYPE_NULL};
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FingerprintError {
    Cancelled,
    UnsupportedDsd,
    Io(String),
    Decode(String),
}

impl fmt::Display for FingerprintError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Cancelled => write!(f, "Acoustic fingerprinting cancelled"),
            Self::UnsupportedDsd => {
                write!(f, "Native DSD format does not support acoustic fingerprinting...")
            }
            Self::Io(msg) | Self::Decode(msg) => write!(f, "{msg}"),
        }
    }
}

impl std::error::Error for FingerprintError {}

/// Decodes up to `max_duration_secs` (typically 120s) of raw audio samples using Symphonia,
/// checking `should_abort()` at every phase and packet boundary so playback never contends with
/// background decoding, and computes the standard Chromaprint acoustic fingerprint hash.
pub fn generate_fingerprint_cancellable<P: AsRef<Path>, F: Fn() -> bool>(
    path: P,
    max_duration_secs: u32,
    should_abort: F,
) -> Result<(String, i32), FingerprintError> {
    let path_ref = path.as_ref();
    if crate::scanner::dsd::is_dsd_path(path_ref) {
        return Err(FingerprintError::UnsupportedDsd);
    }
    if should_abort() {
        return Err(FingerprintError::Cancelled);
    }

    let file = File::open(path_ref)
        .map_err(|e| FingerprintError::Io(format!("Failed to open file: {e}")))?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());

    let mut hint = Hint::new();
    if let Some(ext) = path_ref.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }

    let format_opts = FormatOptions::default();
    let metadata_opts = MetadataOptions::default();
    let decoder_opts = DecoderOptions::default();

    if should_abort() {
        drop(mss);
        return Err(FingerprintError::Cancelled);
    }

    let probed = symphonia::default::get_probe()
        .format(&hint, mss, &format_opts, &metadata_opts)
        .map_err(|e| {
            FingerprintError::Decode(format!("Failed to probe audio format for {:?}: {e}", path_ref))
        })?;

    let mut format = probed.format;
    let (track_id, codec_params, sample_rate, channels, n_frames) = {
        let track = format
            .tracks()
            .iter()
            .find(|t| t.codec_params.codec != CODEC_TYPE_NULL)
            .ok_or_else(|| {
                FingerprintError::Decode(format!(
                    "No supported audio track found in {:?}",
                    path_ref
                ))
            })?;
        (
            track.id,
            track.codec_params.clone(),
            track.codec_params.sample_rate.unwrap_or(44100),
            track
                .codec_params
                .channels
                .map(|c| c.count() as u32)
                .unwrap_or(2),
            track.codec_params.n_frames,
        )
    };

    if should_abort() {
        drop(format);
        return Err(FingerprintError::Cancelled);
    }

    let mut decoder = symphonia::default::get_codecs()
        .make(&codec_params, &decoder_opts)
        .map_err(|e| {
            FingerprintError::Decode(format!(
                "Failed to instantiate decoder for {:?}: {e}",
                path_ref
            ))
        })?;

    let config = Configuration::preset_test2();
    let mut fingerprinter = Fingerprinter::new(&config);
    fingerprinter.start(sample_rate, channels).map_err(|e| {
        FingerprintError::Decode(format!("Failed to initialize fingerprinter: {:?}", e))
    })?;

    let mut sample_buf: Option<SampleBuffer<i16>> = None;
    let mut total_samples_consumed = 0u64;
    let max_samples = (max_duration_secs as u64) * (sample_rate as u64) * (channels as u64);

    let track_duration_secs = n_frames
        .map(|frames| (frames as f64 / sample_rate as f64).round() as i32)
        .unwrap_or(0);

    loop {
        if should_abort() {
            drop(decoder);
            drop(format);
            return Err(FingerprintError::Cancelled);
        }

        let packet = match format.next_packet() {
            Ok(pkt) => pkt,
            Err(_) => break,
        };
        if packet.track_id() != track_id {
            continue;
        }

        match decoder.decode(&packet) {
            Ok(audio_buf) => {
                let required_cap = audio_buf.frames() * audio_buf.spec().channels.count();
                if sample_buf
                    .as_ref()
                    .is_none_or(|buf| buf.capacity() < required_cap)
                {
                    let spec = *audio_buf.spec();
                    let duration = audio_buf.capacity() as u64;
                    sample_buf = Some(SampleBuffer::<i16>::new(duration, spec));
                }

                if let Some(buf) = sample_buf.as_mut() {
                    buf.copy_interleaved_ref(audio_buf);
                    let samples = buf.samples();
                    fingerprinter.consume(samples);
                    total_samples_consumed += samples.len() as u64;

                    if total_samples_consumed >= max_samples {
                        break;
                    }
                }
            }
            Err(SymphoniaError::IoError(_)) => break,
            Err(SymphoniaError::DecodeError(_)) => continue,
            Err(err) => {
                drop(decoder);
                drop(format);
                return Err(FingerprintError::Decode(format!(
                    "Decoding error on {:?}: {err}",
                    path_ref
                )));
            }
        }
    }

    drop(decoder);
    drop(format);

    if should_abort() {
        return Err(FingerprintError::Cancelled);
    }

    fingerprinter.finish();
    let raw_fingerprint = fingerprinter.fingerprint();
    if raw_fingerprint.is_empty() {
        return Err(FingerprintError::Decode(format!(
            "Zero audio samples processed for fingerprinting on {:?}",
            path_ref
        )));
    }

    let compressor = FingerprintCompressor::from(&config);
    let compressed = compressor.compress(raw_fingerprint);
    let encoded = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(&compressed);

    let duration = if track_duration_secs > 0 {
        track_duration_secs
    } else {
        (total_samples_consumed as f64 / (sample_rate as f64 * channels as f64)).round() as i32
    };

    Ok((encoded, duration))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn write_synthetic_wav(path: &Path, sample_rate: u32, channels: u16, duration_secs: u32) {
        let total_frames = sample_rate * duration_secs;
        let bits_per_sample: u16 = 16;
        let byte_rate = sample_rate * (channels as u32) * (bits_per_sample as u32 / 8);
        let block_align = channels * (bits_per_sample / 8);
        let data_bytes = total_frames * (block_align as u32);
        let riff_size = 36 + data_bytes;

        let mut f = File::create(path).unwrap();
        f.write_all(b"RIFF").unwrap();
        f.write_all(&riff_size.to_le_bytes()).unwrap();
        f.write_all(b"WAVE").unwrap();
        f.write_all(b"fmt ").unwrap();
        f.write_all(&16u32.to_le_bytes()).unwrap();
        f.write_all(&1u16.to_le_bytes()).unwrap();
        f.write_all(&channels.to_le_bytes()).unwrap();
        f.write_all(&sample_rate.to_le_bytes()).unwrap();
        f.write_all(&byte_rate.to_le_bytes()).unwrap();
        f.write_all(&block_align.to_le_bytes()).unwrap();
        f.write_all(&bits_per_sample.to_le_bytes()).unwrap();
        f.write_all(b"data").unwrap();
        f.write_all(&data_bytes.to_le_bytes()).unwrap();

        let mut pcm = Vec::with_capacity(data_bytes as usize);
        for n in 0..total_frames {
            let t = (n as f32) / (sample_rate as f32);
            let sample = ((2.0 * std::f32::consts::PI * 440.0 * t).sin() * 12000.0) as i16;
            for _ in 0..channels {
                pcm.extend_from_slice(&sample.to_le_bytes());
            }
        }
        f.write_all(&pcm).unwrap();
    }

    #[test]
    fn skips_dsd_before_opening_or_polling_abort() {
        let abort_calls = AtomicUsize::new(0);
        for ext in ["dsf", "DSF", "dff", "dsdiff"] {
            let err = generate_fingerprint_cancellable(
                format!("nonexistent_dsd_track.{ext}"),
                120,
                || {
                    abort_calls.fetch_add(1, Ordering::SeqCst);
                    true
                },
            )
            .expect_err("DSD files must be rejected before File::open or should_abort");
            assert_eq!(err, FingerprintError::UnsupportedDsd);
            assert!(err.to_string().contains("Native DSD format"));
        }
        assert_eq!(abort_calls.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn cancels_mid_packet_on_synthetic_wav() {
        let dir = std::env::temp_dir().join(format!("cadence_fp_test_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let wav_path = dir.join("tone_5s.wav");
        write_synthetic_wav(&wav_path, 44100, 2, 5);

        // Baseline succeeds when should_abort stays false
        let (fp, dur) = generate_fingerprint_cancellable(&wav_path, 120, || false)
            .expect("synthetic 5s WAV should fingerprint cleanly");
        assert!(!fp.is_empty());
        assert!(
            !fp.contains('='),
            "Chromaprint fingerprint must use unpadded URL-safe base64"
        );
        assert_eq!(dur, 5);

        // Flipping should_abort after 2 calls cancels before codec initialization / finishing
        let calls_2 = AtomicUsize::new(0);
        let err_2 = generate_fingerprint_cancellable(&wav_path, 120, || {
            let prev = calls_2.fetch_add(1, Ordering::SeqCst);
            prev >= 2
        })
        .expect_err("flipping should_abort after 2 calls must cancel fingerprinting");
        assert_eq!(err_2, FingerprintError::Cancelled);
        assert_eq!(calls_2.load(Ordering::SeqCst), 3);

        // Pre-packet checks take 3 calls (before open, probe, codec); flipping at call 5 cancels mid-packet
        let calls = AtomicUsize::new(0);
        let err = generate_fingerprint_cancellable(&wav_path, 120, || {
            let prev = calls.fetch_add(1, Ordering::SeqCst);
            prev >= 5
        })
        .expect_err("flipping should_abort mid-packet must cancel fingerprinting");
        assert_eq!(err, FingerprintError::Cancelled);
        assert_eq!(calls.load(Ordering::SeqCst), 6);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
