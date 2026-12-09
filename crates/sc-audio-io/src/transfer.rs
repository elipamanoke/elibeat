//! Lock-free transfer of samples and timestamps from the driver callback.

use crate::clock_map::SampleClock;
use sc_types::MonoNs;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

/// Timestamp record: sample index of the first frame of a callback block and
/// the monotonic time at which that frame was captured.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stamp {
    pub first_sample: u64,
    pub at_ns: MonoNs,
}

#[derive(Debug, Default)]
pub struct Counters {
    /// Samples lost because the analysis thread didn't keep up.
    pub dropped: AtomicU64,
    /// Total samples received from the driver.
    pub received: AtomicU64,
    /// Number of driver callbacks.
    pub callbacks: AtomicU64,
    /// Driver errors reported (xruns, disconnects).
    pub errors: AtomicU64,
}

/// Producer half, owned by the audio callback.
pub struct AudioProducer {
    tx: rtrb::Producer<f32>,
    stamps: rtrb::Producer<Stamp>,
    next_sample: u64,
    pub counters: Arc<Counters>,
}

/// Consumer half, owned by the analysis thread.
pub struct AudioConsumer {
    rx: rtrb::Consumer<f32>,
    stamps: rtrb::Consumer<Stamp>,
    pub sample_rate: u32,
    pub clock: SampleClock,
    read_index: u64,
    pub counters: Arc<Counters>,
}

/// Create a channel holding `capacity_s` seconds of mono audio.
pub fn audio_channel(sample_rate: u32, capacity_s: f64) -> (AudioProducer, AudioConsumer) {
    let cap = ((sample_rate as f64 * capacity_s) as usize).max(4096);
    let (tx, rx) = rtrb::RingBuffer::new(cap);
    let (stx, srx) = rtrb::RingBuffer::new(1024);
    let counters = Arc::new(Counters::default());
    (
        AudioProducer {
            tx,
            stamps: stx,
            next_sample: 0,
            counters: counters.clone(),
        },
        AudioConsumer {
            rx,
            stamps: srx,
            sample_rate,
            clock: SampleClock::new(sample_rate as f64),
            read_index: 0,
            counters,
        },
    )
}

impl AudioProducer {
    /// Push an interleaved block, mixing the selected channels to mono.
    /// Real-time safe: no allocation, no locking. `at_ns` is the capture time
    /// of the first frame.
    #[inline]
    pub fn push_interleaved<F: Fn(usize) -> f32>(
        &mut self,
        frames: usize,
        channels: usize,
        select: &[u16],
        sample: F,
        at_ns: MonoNs,
    ) {
        let _ = self.stamps.push(Stamp {
            first_sample: self.next_sample,
            at_ns,
        });
        let mut dropped = 0u64;
        let gain = 1.0
            / if select.is_empty() {
                channels.max(1)
            } else {
                select.len()
            } as f32;
        for f in 0..frames {
            let base = f * channels;
            let mut acc = 0.0f32;
            if select.is_empty() {
                for c in 0..channels {
                    acc += sample(base + c);
                }
            } else {
                for &c in select {
                    if (c as usize) < channels {
                        acc += sample(base + c as usize);
                    }
                }
            }
            if self.tx.push(acc * gain).is_err() {
                dropped += 1;
            }
        }
        self.next_sample += frames as u64;
        let c = &self.counters;
        c.received.fetch_add(frames as u64, Ordering::Relaxed);
        c.callbacks.fetch_add(1, Ordering::Relaxed);
        if dropped > 0 {
            c.dropped.fetch_add(dropped, Ordering::Relaxed);
        }
    }

    /// Push mono samples (file / generator sources).
    pub fn push_mono(&mut self, samples: &[f32], at_ns: MonoNs) {
        self.push_interleaved(samples.len(), 1, &[], |i| samples[i], at_ns);
    }
}

impl AudioConsumer {
    /// Read up to `buf.len()` samples; returns the number read. Also absorbs
    /// pending timestamp records into the sample clock.
    pub fn read(&mut self, buf: &mut [f32]) -> usize {
        while let Ok(s) = self.stamps.pop() {
            self.clock.observe(s.first_sample, s.at_ns);
        }
        let n = self.rx.slots().min(buf.len());
        if n == 0 {
            return 0;
        }
        if let Ok(chunk) = self.rx.read_chunk(n) {
            let (a, b) = chunk.as_slices();
            buf[..a.len()].copy_from_slice(a);
            buf[a.len()..a.len() + b.len()].copy_from_slice(b);
            chunk.commit_all();
        }
        self.read_index += n as u64;
        n
    }

    /// Absolute index of the next sample that `read` will return.
    pub fn read_index(&self) -> u64 {
        self.read_index
    }

    /// Samples waiting in the ring (analysis backlog).
    pub fn backlog(&self) -> usize {
        self.rx.slots()
    }

    /// Monotonic time of a (fractional) input sample position.
    pub fn sample_to_ns(&self, pos: f64) -> MonoNs {
        self.clock.to_ns(pos)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mixes_selected_channels_and_counts_drops() {
        let (mut p, mut c) = audio_channel(48_000, 0.0); // min capacity 4096
        let data = [1.0f32, 0.0, 0.5, 0.0, 1.0, 0.0, 0.5, 0.0]; // 2 frames × 4 ch
        p.push_interleaved(2, 4, &[0, 2], |i| data[i], 0);
        let mut buf = [0.0; 8];
        assert_eq!(c.read(&mut buf), 2);
        assert_eq!(&buf[..2], &[0.75, 0.75]);
        let big = vec![0.0f32; 5000];
        p.push_mono(&big, 1);
        assert!(p.counters.dropped.load(Ordering::Relaxed) > 0);
    }
}
