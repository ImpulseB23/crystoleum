//! Makes a microphone ready to use as it's recorded, the way a channel strip does for a
//! voice. What the speakers play is taken out of it, so that a recording made without
//! headphones doesn't have everything twice. The room behind the voice is taken out: fans,
//! keys, hiss. Then the voice is evened
//! out: rumble below it is cut, quiet speech is brought up to a steady level and loud speech
//! down to it, the peaks left over are compressed, and nothing is let through that would clip.
//!
//! It works on the 48 kHz 16-bit stereo the capture devices deliver, with the voice already in
//! the middle, so one channel is processed and written to both.

use std::collections::VecDeque;

use nnnoiseless::DenoiseState;
use sonora::config::EchoCanceller;
use sonora::{AudioProcessing, Config, StreamConfig};

use crate::audio::BLOCK;

const RATE: f32 = 48_000.0;

/// Where the cut of what lies below a voice begins, in Hz.
const RUMBLE: f32 = 80.0;
/// The loudness speech is brought to, as a fraction of full scale (-20 dB).
const TARGET: f32 = 0.1;
/// The most speech is turned up (18 dB) and down (6 dB) to get there.
const GAIN: (f32, f32) = (0.5, 8.0);
/// Sound this far below the speech heard last is taken for the room, not the voice, and
/// leaves the level alone: 25 dB.
const ROOM: f32 = 0.056;
/// Nothing quieter than this is taken for speech at all (-50 dB).
const FLOOR: f32 = 0.00316;
/// How fast the level follows a voice that has become quieter: 3 dB a second, as the factor
/// from one sample to the next.
const FALL: f32 = 0.999_992_8;
/// Peaks above this are compressed (-14 dB), three to one.
const THRESHOLD: f32 = 0.2;
const RATIO: f32 = 3.0;
/// Nothing leaves louder than this (-1 dB).
const CEILING: f32 = 0.89;

// Smoothing steps, each 1 - exp(-1 / (seconds * RATE)).
/// The loudness window, 50 ms.
const WINDOW: f32 = 0.000_416_58;
/// The leveller's gain, 200 ms.
const SETTLE: f32 = 0.000_104_16;
/// The compressor coming in, 3 ms, and letting go, 120 ms.
const ATTACK: f32 = 0.006_920_4;
const RELEASE: f32 = 0.000_173_6;
/// The limiter letting go, 50 ms.
const RECOVER: f32 = 0.000_416_58;

/// A second-order high-pass filter.
struct HighPass {
    b: [f32; 3],
    a: [f32; 2],
    x: [f32; 2],
    y: [f32; 2],
}

impl HighPass {
    /// Butterworth, from the Audio EQ Cookbook.
    fn new(cutoff: f32) -> Self {
        let w = std::f32::consts::TAU * cutoff / RATE;
        let alpha = w.sin() / std::f32::consts::SQRT_2;
        let a0 = 1.0 + alpha;
        Self {
            b: [
                (1.0 + w.cos()) / 2.0 / a0,
                -(1.0 + w.cos()) / a0,
                (1.0 + w.cos()) / 2.0 / a0,
            ],
            a: [-2.0 * w.cos() / a0, (1.0 - alpha) / a0],
            x: [0.0; 2],
            y: [0.0; 2],
        }
    }

    fn run(&mut self, x: f32) -> f32 {
        let y = self.b[0] * x + self.b[1] * self.x[0] + self.b[2] * self.x[1]
            - self.a[0] * self.y[0]
            - self.a[1] * self.y[1];
        self.x = [x, self.x[0]];
        self.y = [y, self.y[0]];
        y
    }
}

/// What's done to a microphone.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Processing {
    /// Take out what the speakers play.
    pub echo: bool,
    /// Take out the room behind the voice.
    pub suppress: bool,
    /// Even the voice out.
    pub compress: bool,
}

impl Processing {
    pub fn any(self) -> bool {
        self.echo || self.suppress || self.compress
    }
}

/// The steps a microphone goes through, in order.
pub(crate) struct Chain {
    echo: Option<Echo>,
    denoise: Option<Denoise>,
    voice: Option<Voice>,
}

impl Chain {
    /// Nothing if there's nothing to do.
    pub(crate) fn new(processing: Processing) -> Option<Self> {
        processing.any().then(|| Self {
            echo: processing.echo.then(Echo::new),
            denoise: processing.suppress.then(Denoise::new),
            voice: processing.compress.then(Voice::new),
        })
    }

    /// Processes captured sound in place. `played` is what the speakers played over the same
    /// frames, for taking it out; without it nothing is taken out.
    pub(crate) fn process(&mut self, pcm: &mut [u8], played: Option<&[u8]>) {
        let frames = pcm.as_chunks_mut::<BLOCK>().0;
        let played = played.map_or([].as_slice(), |played| played.as_chunks::<BLOCK>().0);
        for (index, frame) in frames.iter_mut().enumerate() {
            let x = i16::from_le_bytes([frame[0], frame[1]]);
            // The middle of what came out of the left and the right speaker.
            let heard = played.get(index).map_or(0, |played| {
                let left = i16::from_le_bytes([played[0], played[1]]) as i32;
                let right = i16::from_le_bytes([played[2], played[3]]) as i32;
                ((left + right) / 2) as i16
            });
            let sample = self.sample(x, heard).to_le_bytes();
            frame[..2].copy_from_slice(&sample);
            frame[2..].copy_from_slice(&sample);
        }
    }

    /// Takes the next sample of the microphone, and of what the speakers played at that
    /// moment, and gives one back processed.
    pub(crate) fn sample(&mut self, x: i16, played: i16) -> i16 {
        let x = match &mut self.echo {
            Some(echo) => echo.sample(x, played),
            None => x,
        };
        let x = match &mut self.denoise {
            Some(denoise) => denoise.sample(x),
            None => x,
        };
        match &mut self.voice {
            Some(voice) => voice.sample(x),
            None => x,
        }
    }
}

/// Echo cancellation by WebRTC's canceller, the one calls in a browser go through. It learns
/// how the speakers' sound arrives at the microphone, room and delay included, and takes
/// that out.
struct Echo {
    canceller: AudioProcessing,
    /// Samples waiting for a whole frame of them to have come in: the microphone's, and what
    /// the speakers played.
    near: Vec<i16>,
    played: Vec<i16>,
    /// Samples that are done. It works a frame at a time, so what comes out is a frame, 10 ms,
    /// behind what goes in.
    done: VecDeque<i16>,
}

impl Echo {
    /// What it's given at a time: 10 ms.
    const FRAME: usize = 480;

    fn new() -> Self {
        let format = StreamConfig::new(RATE as u32, 1);
        let canceller = AudioProcessing::builder()
            .config(Config {
                echo_canceller: Some(EchoCanceller::default()),
                ..Default::default()
            })
            .capture_config(format)
            .render_config(format)
            .build();
        Self {
            canceller,
            near: Vec::with_capacity(Self::FRAME),
            played: Vec::with_capacity(Self::FRAME),
            done: VecDeque::from(vec![0; Self::FRAME]),
        }
    }

    fn sample(&mut self, x: i16, played: i16) -> i16 {
        self.near.push(x);
        self.played.push(played);
        if self.near.len() == Self::FRAME {
            let mut out = [0i16; Self::FRAME];
            // What was played goes in first, the way it reaches the room first. Both are
            // stamped on one clock on their way here, so no delay has to be told: what's left
            // of one is the way through the air, which it finds by itself. A frame it refuses
            // is passed on as it came.
            let _ = self.canceller.process_render_i16(&self.played, &mut out);
            if self
                .canceller
                .process_capture_i16(&self.near, &mut out)
                .is_err()
            {
                out.copy_from_slice(&self.near);
            }
            self.done.extend(out);
            self.near.clear();
            self.played.clear();
        }
        self.done.pop_front().expect("a frame is always ahead")
    }
}

/// Noise suppression by RNNoise, a small network trained to tell speech from what isn't.
struct Denoise {
    state: Box<DenoiseState<'static>>,
    /// Samples waiting for a whole frame of them to have come in.
    waiting: Vec<f32>,
    /// Samples that are done. It works a frame at a time, so what comes out is a frame, 10 ms,
    /// behind what goes in.
    done: VecDeque<f32>,
}

impl Denoise {
    fn new() -> Self {
        Self {
            state: DenoiseState::new(),
            waiting: Vec::with_capacity(DenoiseState::FRAME_SIZE),
            done: VecDeque::from(vec![0.0; DenoiseState::FRAME_SIZE]),
        }
    }

    fn sample(&mut self, x: i16) -> i16 {
        // It takes and gives 16-bit values as floating point.
        self.waiting.push(x as f32);
        if self.waiting.len() == DenoiseState::FRAME_SIZE {
            let mut out = [0.0; DenoiseState::FRAME_SIZE];
            self.state.process_frame(&mut out, &self.waiting);
            self.done.extend(out);
            self.waiting.clear();
        }
        let done = self.done.pop_front().expect("a frame is always ahead");
        done.round().clamp(i16::MIN as f32, i16::MAX as f32) as i16
    }
}

struct Voice {
    rumble: HighPass,
    /// Mean square of the last few dozen milliseconds: short enough to fall away between
    /// words before the level has followed it down.
    power: f32,
    /// How loud the speech heard last was. Nothing until the first is heard.
    speech: f32,
    /// What the leveller multiplies by, moving slowly.
    gain: f32,
    /// The peaks the compressor and the limiter follow.
    peak: f32,
    limit: f32,
}

impl Voice {
    fn new() -> Self {
        Self {
            rumble: HighPass::new(RUMBLE),
            power: 0.0,
            speech: 0.0,
            gain: 1.0,
            peak: 0.0,
            limit: 0.0,
        }
    }

    /// Takes the next sample of the voice and gives it back processed.
    fn sample(&mut self, x: i16) -> i16 {
        let x = self.rumble.run(x as f32 / 32768.0);

        // The leveller: follow the voice up at once and down slowly, and not at all into the
        // room between sentences, which turning up would only make louder.
        self.power += (x * x - self.power) * WINDOW;
        let loudness = self.power.sqrt();
        if loudness > self.speech.max(FLOOR) {
            self.speech = loudness;
        } else if loudness > self.speech * ROOM {
            self.speech = (self.speech * FALL).max(loudness);
        }
        let wanted = if self.speech > 0.0 {
            (TARGET / self.speech).clamp(GAIN.0, GAIN.1)
        } else {
            1.0
        };
        self.gain += (wanted - self.gain) * SETTLE;
        let x = x * self.gain;

        // The compressor: what rises above the threshold rises a third as far.
        let size = x.abs();
        self.peak += (size - self.peak) * if size > self.peak { ATTACK } else { RELEASE };
        let squeezed = if self.peak > THRESHOLD {
            (self.peak / THRESHOLD).powf(1.0 / RATIO - 1.0)
        } else {
            1.0
        };
        let x = x * squeezed;

        // The limiter: down at once for anything over the ceiling, and back up gently.
        let size = x.abs();
        self.limit = size.max(self.limit - self.limit * RECOVER);
        let x = if self.limit > CEILING {
            x * CEILING / self.limit
        } else {
            x
        };
        (x * 32768.0).round() as i16
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn compressor() -> Chain {
        Chain::new(Processing {
            compress: true,
            ..Default::default()
        })
        .unwrap()
    }

    /// Seconds of a tone at `level` of full scale, as the capture devices deliver it.
    fn tone(hz: f32, level: f32, seconds: f32) -> Vec<u8> {
        (0..(seconds * RATE) as usize)
            .flat_map(|i| {
                let x = (std::f32::consts::TAU * hz * i as f32 / RATE).sin() * level;
                let sample = ((x * 32768.0) as i16).to_le_bytes();
                [sample[0], sample[1], sample[0], sample[1]]
            })
            .collect()
    }

    /// Loudness and highest peak of the last second, as fractions of full scale.
    fn measure(pcm: &[u8]) -> (f32, f32) {
        let last = &pcm[pcm.len() - RATE as usize * BLOCK..];
        let samples: Vec<f32> = last
            .as_chunks::<BLOCK>()
            .0
            .iter()
            .map(|f| i16::from_le_bytes([f[0], f[1]]) as f32 / 32768.0)
            .collect();
        let power = samples.iter().map(|x| x * x).sum::<f32>() / samples.len() as f32;
        let peak = samples.iter().fold(0f32, |peak, x| peak.max(x.abs()));
        (power.sqrt(), peak)
    }

    fn decibels(ratio: f32) -> f32 {
        20.0 * ratio.log10()
    }

    #[test]
    fn the_steps_are_what_their_times_say() {
        let step = |seconds: f32| 1.0 - (-1.0 / (seconds * RATE)).exp();
        let close = |a: f32, b: f32| (a / b - 1.0).abs() < 1e-3;
        assert!(close(WINDOW, step(0.05)) && close(SETTLE, step(0.2)));
        assert!(close(ATTACK, step(0.003)) && close(RELEASE, step(0.12)));
        assert!(close(RECOVER, step(0.05)));
        // 3 dB down over a second of samples.
        assert!((20.0 * FALL.powf(RATE).log10() + 3.0).abs() < 0.05);
    }

    #[test]
    fn quiet_speech_is_brought_up() {
        // -40 dB in: 18 dB is the most it's turned up.
        let mut pcm = tone(300.0, 0.01, 6.0);
        compressor().process(&mut pcm, None);
        let (loudness, _) = measure(&pcm);
        assert!((decibels(loudness / 0.00707) - 18.0).abs() < 1.0);
    }

    #[test]
    fn loud_speech_is_brought_down_and_never_clips() {
        let mut pcm = tone(300.0, 0.9, 6.0);
        compressor().process(&mut pcm, None);
        let (loudness, peak) = measure(&pcm);
        assert!(peak <= CEILING + 0.01);
        assert!(decibels(loudness / 0.636) < -6.0);
    }

    #[test]
    fn two_distances_from_the_microphone_end_up_close_together() {
        let (mut near, mut far) = (tone(300.0, 0.4, 6.0), tone(300.0, 0.04, 6.0));
        compressor().process(&mut near, None);
        compressor().process(&mut far, None);
        // 20 dB apart going in.
        assert!(decibels(measure(&near).0 / measure(&far).0) < 6.0);
    }

    #[test]
    fn hiss_is_taken_out_and_nothing_else_changes_length() {
        // White noise at about -30 dB.
        let mut seed = 0x2545_f491u32;
        let mut pcm: Vec<u8> = (0..RATE as usize * 4)
            .flat_map(|_| {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                let sample = ((seed % 2000) as i16 - 1000).to_le_bytes();
                [sample[0], sample[1], sample[0], sample[1]]
            })
            .collect();
        let (before, length) = (measure(&pcm).0, pcm.len());
        let mut chain = Chain::new(Processing {
            suppress: true,
            ..Default::default()
        })
        .unwrap();
        chain.process(&mut pcm, None);
        assert_eq!(pcm.len(), length);
        assert!(decibels(measure(&pcm).0 / before) < -15.0);
    }

    #[test]
    fn what_the_speakers_play_is_taken_out_of_the_microphone() {
        // Ten seconds of noise from the speakers, in bursts the way sound in a game comes.
        let mut seed = 0x9e37_79b9u32;
        let played: Vec<i16> = (0..RATE as usize * 10)
            .map(|i| {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                let burst = (i / 9600) % 3 != 2;
                if burst {
                    (seed % 16000) as i16 - 8000
                } else {
                    0
                }
            })
            .collect();
        // The microphone hears it 20 ms later at a third of the level, and nothing else.
        let delay = 960;
        let heard = |i: usize| if i < delay { 0 } else { played[i - delay] / 3 };
        let stereo = |x: i16| {
            let sample = x.to_le_bytes();
            [sample[0], sample[1], sample[0], sample[1]]
        };
        let mut pcm: Vec<u8> = (0..played.len()).flat_map(|i| stereo(heard(i))).collect();
        let speakers: Vec<u8> = played.iter().flat_map(|x| stereo(*x)).collect();
        let before = measure(&pcm[..pcm.len() - 2 * 9600 * BLOCK]).0;
        let mut chain = Chain::new(Processing {
            echo: true,
            ..Default::default()
        })
        .unwrap();
        chain.process(&mut pcm, Some(&speakers));
        // Measured over a second in which the speakers were playing, once it has learned.
        let after = measure(&pcm[..pcm.len() - 2 * 9600 * BLOCK]).0;
        assert!(decibels(after / before) < -20.0);
    }

    #[test]
    fn nothing_to_do_makes_no_chain() {
        assert!(Chain::new(Processing::default()).is_none());
    }

    #[test]
    fn rumble_is_cut() {
        let mut high = HighPass::new(RUMBLE);
        let pcm = tone(30.0, 0.1, 1.0);
        let out: Vec<f32> = pcm
            .as_chunks::<BLOCK>()
            .0
            .iter()
            .map(|f| high.run(i16::from_le_bytes([f[0], f[1]]) as f32 / 32768.0))
            .collect();
        let peak = out[out.len() / 2..]
            .iter()
            .fold(0f32, |p, x| p.max(x.abs()));
        assert!(decibels(peak / 0.1) < -15.0);
    }

    #[test]
    fn the_room_between_sentences_is_not_turned_up() {
        // Speech, then five seconds of a room 40 dB below it.
        let mut pcm = tone(300.0, 0.1, 3.0);
        pcm.extend(tone(300.0, 0.001, 5.0));
        compressor().process(&mut pcm, None);
        let (room, _) = measure(&pcm);
        // Still about as far below the speech as it came in.
        assert!(decibels(room / 0.000707) < 6.0);
    }
}
