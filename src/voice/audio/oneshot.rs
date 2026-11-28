//! Soundboard sounds in the call's mix: each is already 48 kHz stereo PCM, read 20 ms at a time
//! into the same frame the voices are mixed into (so the output device, the output volume and
//! deafening apply to it like to any voice), then dropped at its end.

use std::sync::Arc;

/// Sounds that play at once; one more is ignored (a flood of sounds is not a mix).
pub const MAX_AT_ONCE: usize = 8;

struct Shot {
    pcm: Arc<[f32]>,
    pos: usize,
    gain: f32,
}

#[derive(Default)]
pub struct Shots(Vec<Shot>);

impl Shots {
    /// Starts `pcm` (interleaved stereo) at `gain`; false when `MAX_AT_ONCE` already play.
    pub fn add(&mut self, pcm: Arc<[f32]>, gain: f32) -> bool {
        if self.0.len() >= MAX_AT_ONCE || pcm.is_empty() {
            return false;
        }
        self.0.push(Shot { pcm, pos: 0, gain });
        true
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }

    /// Adds the next `mix.len()` samples of every sound into `mix`; true when one played.
    pub fn mix_into(&mut self, mix: &mut [f32]) -> bool {
        let playing = !self.0.is_empty();
        self.0.retain_mut(|s| {
            let end = (s.pos + mix.len()).min(s.pcm.len());
            for (m, x) in mix.iter_mut().zip(&s.pcm[s.pos..end]) {
                *m += x * s.gain;
            }
            s.pos = end;
            end < s.pcm.len()
        });
        playing
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sound_plays_frame_by_frame_at_its_gain_and_ends() {
        let mut shots = Shots::default();
        assert!(shots.add(vec![0.5; 5].into(), 0.5));
        let mut mix = [0.1; 4];
        assert!(shots.mix_into(&mut mix));
        assert_eq!(mix, [0.35; 4]);
        let mut mix = [0.0; 4];
        assert!(shots.mix_into(&mut mix), "the last, short frame still plays");
        assert_eq!(mix, [0.25, 0.0, 0.0, 0.0]);
        assert!(!shots.mix_into(&mut mix), "then nothing is left");
    }

    #[test]
    fn at_most_eight_play_at_once_and_clear_stops_them() {
        let mut shots = Shots::default();
        assert!((0..MAX_AT_ONCE).all(|_| shots.add(vec![1.0; 100].into(), 1.0)));
        assert!(!shots.add(vec![1.0; 100].into(), 1.0));
        assert!(!shots.add(Vec::new().into(), 1.0), "an empty sound is not queued");
        shots.clear();
        assert!(!shots.mix_into(&mut [0.0; 4]));
    }
}
