//! Streaming short-time Fourier transform with a Hann window.

use realfft::num_complex::Complex;
use realfft::{RealFftPlanner, RealToComplex};
use std::sync::Arc;

pub struct Stft {
    n: usize,
    hop: usize,
    window: Vec<f32>,
    /// Circular buffer of the last `n` input samples.
    ring: Vec<f32>,
    write: usize,
    since_frame: usize,
    filled: usize,
    fft: Arc<dyn RealToComplex<f32>>,
    input: Vec<f32>,
    spectrum: Vec<Complex<f32>>,
    scratch: Vec<Complex<f32>>,
    mag: Vec<f32>,
    norm: f32,
}

impl Stft {
    pub fn new(n: usize, hop: usize) -> Self {
        let mut planner = RealFftPlanner::<f32>::new();
        let fft = planner.plan_fft_forward(n);
        let window: Vec<f32> = (0..n)
            .map(|i| 0.5 - 0.5 * (2.0 * std::f32::consts::PI * i as f32 / n as f32).cos())
            .collect();
        let wsum: f32 = window.iter().sum();
        Self {
            n,
            hop,
            ring: vec![0.0; n],
            write: 0,
            since_frame: 0,
            filled: 0,
            input: fft.make_input_vec(),
            spectrum: fft.make_output_vec(),
            scratch: fft.make_scratch_vec(),
            mag: vec![0.0; n / 2 + 1],
            fft,
            window,
            // Full-scale sine → magnitude ≈ 1.0
            norm: 2.0 / wsum,
        }
    }

    pub fn size(&self) -> usize {
        self.n
    }
    pub fn hop(&self) -> usize {
        self.hop
    }
    pub fn bins(&self) -> usize {
        self.n / 2 + 1
    }

    /// Push one sample; returns true when a new frame is ready (call [`compute`]).
    #[inline]
    pub fn push(&mut self, x: f32) -> bool {
        self.ring[self.write] = x;
        self.write = (self.write + 1) % self.n;
        self.since_frame += 1;
        if self.filled < self.n {
            self.filled += 1;
        }
        if self.since_frame >= self.hop {
            self.since_frame = 0;
            true
        } else {
            false
        }
    }

    /// Compute the magnitude spectrum of the last `n` samples.
    pub fn compute(&mut self) -> &[f32] {
        // Oldest sample sits at `write`.
        for i in 0..self.n {
            self.input[i] = self.ring[(self.write + i) % self.n] * self.window[i];
        }
        // realfft only errors on wrong buffer lengths, which are fixed here.
        self.fft
            .process_with_scratch(&mut self.input, &mut self.spectrum, &mut self.scratch)
            .expect("fft buffer sizes are fixed");
        for (m, c) in self.mag.iter_mut().zip(self.spectrum.iter()) {
            *m = c.norm() * self.norm;
        }
        &self.mag
    }

    pub fn mag(&self) -> &[f32] {
        &self.mag
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sine_peak_at_right_bin() {
        let sr = 44_100.0f32;
        let mut s = Stft::new(1024, 256);
        let f = 1000.0;
        let mut ready = false;
        for i in 0..2048 {
            ready = s.push((2.0 * std::f32::consts::PI * f * i as f32 / sr).sin());
        }
        assert!(ready);
        let m = s.compute();
        let (k, v) = m
            .iter()
            .enumerate()
            .fold((0, 0.0f32), |a, (i, &v)| if v > a.1 { (i, v) } else { a });
        let expected = (f / sr * 1024.0).round() as usize;
        assert!(
            (k as i64 - expected as i64).abs() <= 1,
            "peak bin {k} expected {expected}"
        );
        assert!(v > 0.8 && v < 1.1, "normalised magnitude {v}");
    }
}
