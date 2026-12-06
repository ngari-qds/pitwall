//! A small deterministic random number generator, so every wave can be regenerated exactly from
//! the campaign seed (SplitMix64, with normal, gamma and beta draws).

use sha2::{Digest, Sha256};

#[derive(Debug, Clone)]
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Self(seed)
    }

    /// A generator for one purpose within one wave of one campaign.
    pub fn for_wave(campaign_seed: i64, wave: i64, purpose: &str) -> Self {
        let digest = Sha256::digest(format!("{campaign_seed}:{wave}:{purpose}").as_bytes());
        let mut b = [0u8; 8];
        b.copy_from_slice(&digest[..8]);
        Self(u64::from_le_bytes(b))
    }

    /// A generator seeded from text: the same text, the same sequence.
    pub fn from_text(text: &str) -> Self {
        let digest = Sha256::digest(text.as_bytes());
        let mut b = [0u8; 8];
        b.copy_from_slice(&digest[..8]);
        Self(u64::from_le_bytes(b))
    }

    /// Puts `items` in a random order (Fisher–Yates).
    pub fn shuffle<T>(&mut self, items: &mut [T]) {
        for i in (1..items.len()).rev() {
            let j = self.below(i + 1);
            items.swap(i, j);
        }
    }

    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform in (0, 1).
    pub fn uniform(&mut self) -> f64 {
        ((self.next_u64() >> 11) as f64 + 0.5) / (1u64 << 53) as f64
    }

    pub fn below(&mut self, n: usize) -> usize {
        if n == 0 {
            0
        } else {
            (self.uniform() * n as f64) as usize % n
        }
    }

    pub fn normal(&mut self) -> f64 {
        let (u, v) = (self.uniform(), self.uniform());
        (-2.0 * u.ln()).sqrt() * (2.0 * std::f64::consts::PI * v).cos()
    }

    /// Gamma(shape, 1) by Marsaglia and Tsang.
    pub fn gamma(&mut self, shape: f64) -> f64 {
        if shape < 1.0 {
            let u = self.uniform();
            return self.gamma(shape + 1.0) * u.powf(1.0 / shape);
        }
        let d = shape - 1.0 / 3.0;
        let c = 1.0 / (9.0 * d).sqrt();
        loop {
            let x = self.normal();
            let v = (1.0 + c * x).powi(3);
            if v <= 0.0 {
                continue;
            }
            let u = self.uniform();
            if u.ln() < 0.5 * x * x + d - d * v + d * v.ln() {
                return d * v;
            }
        }
    }

    /// Beta(a, b).
    pub fn beta(&mut self, a: f64, b: f64) -> f64 {
        let x = self.gamma(a.max(1e-3));
        let y = self.gamma(b.max(1e-3));
        if x + y > 0.0 { x / (x + y) } else { 0.5 }
    }

    /// An index drawn with probability proportional to `weights` (uniform if they are all zero).
    pub fn weighted(&mut self, weights: &[f64]) -> usize {
        let total: f64 = weights.iter().map(|w| w.max(0.0)).sum();
        if total <= 0.0 {
            return self.below(weights.len());
        }
        let mut x = self.uniform() * total;
        for (i, w) in weights.iter().enumerate() {
            x -= w.max(0.0);
            if x <= 0.0 {
                return i;
            }
        }
        weights.len().saturating_sub(1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reproducible_and_well_behaved() {
        let mut a = Rng::for_wave(7, 3, "arms");
        let mut b = Rng::for_wave(7, 3, "arms");
        assert_eq!(a.next_u64(), b.next_u64());
        assert_ne!(
            Rng::for_wave(7, 4, "arms").next_u64(),
            Rng::for_wave(7, 3, "arms").next_u64()
        );
        let mut r = Rng::new(1);
        let n = 20_000;
        let mean = (0..n).map(|_| r.beta(2.0, 6.0)).sum::<f64>() / n as f64;
        assert!((mean - 0.25).abs() < 0.01, "{mean}");
        let picks = (0..n).filter(|_| r.weighted(&[1.0, 3.0]) == 1).count() as f64 / n as f64;
        assert!((picks - 0.75).abs() < 0.02, "{picks}");
    }

    #[test]
    fn a_shuffle_is_a_permutation_and_repeats_from_its_seed() {
        let items: Vec<u32> = (0..50).collect();
        let mut a = items.clone();
        let mut b = items.clone();
        Rng::from_text("rung 0").shuffle(&mut a);
        Rng::from_text("rung 0").shuffle(&mut b);
        assert_eq!(a, b);
        assert_ne!(a, items, "moved");
        let mut sorted = a.clone();
        sorted.sort_unstable();
        assert_eq!(sorted, items, "nothing lost or doubled");
        let mut c = items.clone();
        Rng::from_text("rung 1").shuffle(&mut c);
        assert_ne!(a, c, "another seed, another order");
        let mut one = vec![1];
        Rng::new(3).shuffle(&mut one);
        assert_eq!(one, [1]);
    }
}
