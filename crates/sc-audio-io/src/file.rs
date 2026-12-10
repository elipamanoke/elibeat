//! WAV file and synthetic test-signal sources.

use crate::AudioError;
use crate::transfer::{AudioConsumer, AudioProducer, audio_channel};
use sc_testgen::{TrackSpec, render};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;

/// Load a WAV file as mono f32 (all channels averaged). Returns (samples, rate).
pub fn load_wav_mono(path: &Path) -> Result<(Vec<f32>, u32), AudioError> {
    let mut r = hound::WavReader::open(path).map_err(|e| AudioError::File(e.to_string()))?;
    let spec = r.spec();
    let ch = spec.channels.max(1) as usize;
    let interleaved: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => r.samples::<f32>().collect::<Result<_, _>>(),
        hound::SampleFormat::Int => {
            let scale = 1.0 / (1u64 << (spec.bits_per_sample - 1)) as f32;
            r.samples::<i32>()
                .map(|s| s.map(|v| v as f32 * scale))
                .collect::<Result<_, _>>()
        }
    }
    .map_err(|e| AudioError::File(e.to_string()))?;
    let mono = interleaved
        .chunks(ch)
        .map(|f| f.iter().sum::<f32>() / ch as f32)
        .collect();
    Ok((mono, spec.sample_rate))
}

/// Plays a sample buffer into an audio channel on a background thread,
/// paced against the monotonic clock exactly like a sound card would.
pub struct PacedSource {
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl PacedSource {
    /// `looped`: restart at the end. `block`: frames per simulated callback.
    pub fn start(
        samples: Arc<Vec<f32>>,
        sample_rate: u32,
        looped: bool,
        block: usize,
    ) -> (Self, AudioConsumer) {
        let (mut tx, rx) = audio_channel(sample_rate, 2.0);
        let stop = Arc::new(AtomicBool::new(false));
        let st = stop.clone();
        let handle = std::thread::Builder::new()
            .name("sc-audio-file".into())
            .spawn(move || {
                sc_time::set_timing_thread();
                let period_ns = block as f64 / sample_rate as f64 * 1e9;
                let t0 = sc_time::now_ns();
                let mut pos = 0usize;
                let mut n = 0u64;
                while !st.load(Ordering::Relaxed) {
                    let deadline = t0 + ((n + 1) as f64 * period_ns) as i64;
                    sc_time::sleep_until_precise(deadline, Duration::from_micros(500));
                    let end = (pos + block).min(samples.len());
                    // capture time of the first frame of this block
                    let at = t0 + (n as f64 * period_ns) as i64;
                    push_block(&mut tx, &samples[pos..end], at);
                    pos = end;
                    n += 1;
                    if pos >= samples.len() {
                        if looped {
                            pos = 0;
                        } else {
                            break;
                        }
                    }
                }
            })
            .expect("spawn file thread");
        (
            Self {
                stop,
                handle: Some(handle),
            },
            rx,
        )
    }

    pub fn wav(path: &Path, looped: bool) -> Result<(Self, AudioConsumer), AudioError> {
        let (s, sr) = load_wav_mono(path)?;
        Ok(Self::start(Arc::new(s), sr, looped, 256))
    }

    pub fn is_finished(&self) -> bool {
        self.handle.as_ref().is_none_or(|h| h.is_finished())
    }
}

fn push_block(tx: &mut AudioProducer, s: &[f32], at: i64) {
    tx.push_mono(s, at);
}

impl Drop for PacedSource {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

/// Synthetic looping music, for demos and soak tests without audio hardware.
pub struct TestSignalSource;

impl TestSignalSource {
    pub fn start(spec: &TrackSpec) -> (PacedSource, AudioConsumer) {
        let r = render(spec);
        PacedSource::start(Arc::new(r.samples), r.sample_rate, true, 256)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn paced_source_delivers_in_real_time() {
        let sr = 48_000;
        let samples = Arc::new(vec![0.1f32; sr as usize]);
        let (src, mut rx) = PacedSource::start(samples, sr, false, 256);
        let t0 = std::time::Instant::now();
        let mut got = 0;
        let mut buf = vec![0.0; 4096];
        while got < 24_000 {
            got += rx.read(&mut buf);
            std::thread::sleep(Duration::from_millis(1));
        }
        let el = t0.elapsed().as_secs_f64();
        assert!((0.45..0.65).contains(&el), "0.5 s of audio took {el:.3} s");
        // mapping: sample 24 000 ≈ 0.5 s after the first stamp
        let d = rx.sample_to_ns(24_000.0) - rx.sample_to_ns(0.0);
        assert!((d - 500_000_000).abs() < 1_000_000, "{d}");
        drop(src);
    }

    #[test]
    fn wav_roundtrip() {
        let dir = std::env::temp_dir().join(format!("sc-wav-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("t.wav");
        let r = render(&sc_testgen::scenarios::constant(
            sc_testgen::Style::House,
            124.0,
            1,
        ));
        r.write_wav(&p).unwrap();
        let (s, sr) = load_wav_mono(&p).unwrap();
        assert_eq!(sr, 44_100);
        assert_eq!(s.len(), r.samples.len());
        std::fs::remove_dir_all(&dir).ok();
    }
}
