//! Soundboard sounds in the call's mix: each is already 48 kHz stereo PCM, read 20 ms at a time
//! into the same frame the voices are mixed into (so the output device, the output volume and
//! deafening apply to it like to any voice), then dropped at its end. `Sent` is the one sound
//! FakeNitro plays through my microphone: folded to mono into each frame I send.

use std::sync::Arc;

/// Sounds that play at once; one more is ignored (a flood of sounds is not a mix).
pub const MAX_AT_ONCE: usize = 8;

struct Shot {
    pcm: Arc<[f32]>,
    pos: usize,
    gain: f32,
    /// My own sound that `Sent` plays to the call (a new one of mine replaces it).
    mine: bool,
}

#[derive(Default)]
pub struct Shots(Vec<Shot>);

impl Shots {
    /// Starts `pcm` (interleaved stereo) at `gain`; false when `MAX_AT_ONCE` already play.
    pub fn add(&mut self, pcm: Arc<[f32]>, gain: f32) -> bool {
        if self.0.len() >= MAX_AT_ONCE || pcm.is_empty() {
            return false;
        }
        self.0.push(Shot { pcm, pos: 0, gain, mine: false });
        true
    }

    /// Like `add` for my own sound played through the microphone: it replaces the one of mine still playing.
    pub fn add_mine(&mut self, pcm: Arc<[f32]>, gain: f32) -> bool {
        self.stop_mine();
        let added = self.add(pcm, gain);
        if let (true, Some(s)) = (added, self.0.last_mut()) {
            s.mine = true;
        }
        added
    }

    pub fn stop_mine(&mut self) {
        self.0.retain(|s| !s.mine);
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

/// The sound FakeNitro sends as my voice (`Engine::on_frame` mixes it in after the noise
/// suppression and the AGC, before the encoder). One at a time: a new one replaces it.
#[derive(Default)]
pub struct Sent(Option<Shot>);

impl Sent {
    pub fn start(&mut self, pcm: Arc<[f32]>, gain: f32) {
        self.0 = (!pcm.is_empty()).then_some(Shot { pcm, pos: 0, gain, mine: true });
    }

    pub fn stop(&mut self) {
        self.0 = None;
    }

    /// Still has frames to send: the microphone stays open for them.
    pub fn playing(&self) -> bool {
        self.0.is_some()
    }

    /// Adds the next `mono.len()` stereo frames, folded to mono, into `mono`; every sample stays
    /// within +-1 (the voice and the sound together would clip the encoder). False when none played.
    pub fn mix_into(&mut self, mono: &mut [f32]) -> bool {
        let Some(s) = &mut self.0 else { return false };
        let end = (s.pos + mono.len() * 2).min(s.pcm.len());
        for (m, lr) in mono.iter_mut().zip(s.pcm[s.pos..end].chunks(2)) {
            *m = (*m + lr.iter().sum::<f32>() / lr.len() as f32 * s.gain).clamp(-1.0, 1.0);
        }
        s.pos = end;
        if end >= s.pcm.len() {
            self.0 = None;
        }
        true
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

    #[test]
    fn a_new_sound_of_mine_replaces_mine_but_not_the_others() {
        let mut shots = Shots::default();
        shots.add(vec![0.25; 8].into(), 1.0);
        shots.add_mine(vec![1.0; 8].into(), 1.0);
        shots.add_mine(vec![0.5; 8].into(), 1.0);
        let mut mix = [0.0; 4];
        shots.mix_into(&mut mix);
        assert_eq!(mix, [0.75; 4], "somebody's sound and my newest one");
        shots.stop_mine();
        let mut mix = [0.0; 4];
        shots.mix_into(&mut mix);
        assert_eq!(mix, [0.25; 4], "a mute stops mine only");
    }

    #[test]
    fn the_sent_sound_folds_to_mono_clamps_and_a_new_one_replaces_it() {
        let mut sent = Sent::default();
        // Stereo frames (0.5, -0.1) and (1.0, 1.0) at gain 0.5: 0.1 and 0.5 in mono.
        sent.start(vec![0.5, -0.1, 1.0, 1.0, 0.2, 0.2].into(), 0.5);
        let mut mono = [0.0, 0.9];
        assert!(sent.mix_into(&mut mono));
        assert!((mono[0] - 0.1).abs() < 1e-6);
        assert_eq!(mono[1], 1.0, "0.9 + 0.5 is clamped");
        let mut low = [-0.95, 0.0];
        sent.start(vec![-1.0; 6].into(), 1.0);
        assert!(sent.mix_into(&mut low) && sent.playing());
        assert_eq!(low, [-1.0, -1.0], "the new sound played from its start, clamped below too");
        let mut last = [0.0; 2];
        assert!(sent.mix_into(&mut last), "its short last frame still plays");
        assert_eq!(last, [-1.0, 0.0]);
        assert!(!sent.playing() && !sent.mix_into(&mut last), "then it is over and the frame untouched");
        sent.start(Vec::new().into(), 1.0);
        assert!(!sent.playing(), "an empty sound does not open the microphone");
    }
}
