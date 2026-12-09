//! Fixed-capacity history buffer indexed by absolute frame number.

/// Stores the last `cap` values of a per-frame signal. Index with the absolute
/// frame number; out-of-range reads return 0.
#[derive(Clone)]
pub struct FrameRing {
    data: Vec<f32>,
    /// Absolute index of the next frame to be pushed.
    next: i64,
}

impl FrameRing {
    pub fn new(cap: usize) -> Self {
        Self {
            data: vec![0.0; cap.max(1)],
            next: 0,
        }
    }
    #[inline]
    pub fn cap(&self) -> usize {
        self.data.len()
    }
    #[inline]
    pub fn push(&mut self, v: f32) {
        let i = (self.next as usize) % self.data.len();
        self.data[i] = v;
        self.next += 1;
    }
    /// Absolute index of the most recent frame (−1 if empty).
    #[inline]
    pub fn last_index(&self) -> i64 {
        self.next - 1
    }
    #[inline]
    pub fn oldest_index(&self) -> i64 {
        (self.next - self.data.len() as i64).max(0)
    }
    #[inline]
    pub fn get(&self, idx: i64) -> f32 {
        if idx < self.oldest_index() || idx >= self.next {
            0.0
        } else {
            self.data[(idx as usize) % self.data.len()]
        }
    }
    /// Linear interpolation at a fractional frame position.
    #[inline]
    pub fn interp(&self, pos: f64) -> f32 {
        let i = pos.floor();
        let fr = (pos - i) as f32;
        let i = i as i64;
        self.get(i) * (1.0 - fr) + self.get(i + 1) * fr
    }
    /// Copy frames `[start, start+out.len())` into `out`.
    pub fn copy_range(&self, start: i64, out: &mut [f32]) {
        for (k, o) in out.iter_mut().enumerate() {
            *o = self.get(start + k as i64);
        }
    }
    /// Mean over `[a, b]` inclusive.
    pub fn mean(&self, a: i64, b: i64) -> f32 {
        if b < a {
            return 0.0;
        }
        let mut s = 0.0;
        for i in a..=b {
            s += self.get(i);
        }
        s / (b - a + 1) as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ring_wraps() {
        let mut r = FrameRing::new(4);
        for i in 0..10 {
            r.push(i as f32);
        }
        assert_eq!(r.last_index(), 9);
        assert_eq!(r.get(9), 9.0);
        assert_eq!(r.get(6), 6.0);
        assert_eq!(r.get(5), 0.0); // evicted
        assert_eq!(r.interp(7.5), 7.5);
    }
}
