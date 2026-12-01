//! Microphone processing (calls plan, step A2): libwebrtc's audio processing
//! module for echo cancellation, noise suppression and automatic gain
//! control, then a voice-activity gate with Discord's input sensitivity.
//! Strong noise suppression adds RNNoise (`nnnoiseless`) between echo
//! cancellation and libwebrtc's suppressor, gain control coming after both.
//!
//! One [`Voice`] serves a call's LiveKit session. The mixer hands it every
//! frame it plays (the echo canceller's far-end reference) and capture runs
//! every 10 ms microphone frame through it before sending. Below the gate
//! capture sends silence (Opus DTX makes that nearly free) and leaves the
//! publication unmuted, so peers' Speaking and mute icons stay truthful. The
//! gate's decision is also the local Speaking state, without waiting for the
//! SFU's audio levels to come back.
use super::audio::{Frame, RATE, SAMPLES};
use crate::call_settings::{Noise, PeerVoice, Sensitivity, Voice as Settings};
use livekit::webrtc::native::apm::AudioProcessingModule;
use nnnoiseless::DenoiseState;
use std::sync::{Arc, Mutex, PoisonError};
use tokio::sync::watch;

/// The quietest level reported, in dBFS; digital silence reads as this.
pub(super) const QUIET: f32 = -100.0;
/// How long the gate stays open after the last frame above it, so word ends
/// and short pauses aren't cut.
const HANGOVER: u32 = 20;
/// The automatic gate opens this far above the noise floor.
const AUTO_MARGIN: f32 = 12.0;
/// And never below this, in dBFS. Strong noise suppression leaves a room's
/// steady noise near digital silence (−95 dBFS within seconds), so the
/// floor follows it down, and an inaudible flicker of what's left would
/// open the gate and light your ring.
const AUTO_MIN: f32 = -60.0;
/// Where the automatic noise floor starts, and how fast it follows the
/// level down and up (dB per frame). It falls within a few frames, in any
/// pause between syllables, and rises 5 dB a second, so speech never lifts
/// it while any steady sound, however loud, is learned within seconds. That
/// matters even with noise suppression on: with all three modules running,
/// libwebrtc's gain control lifts steady noise back up for the first ten
/// seconds or so.
const FLOOR_START: f32 = -60.0;
const FLOOR_FALL: f32 = 0.25;
const FLOOR_RISE: f32 = 0.05;
/// Delay between a frame reaching the speaker and its echo reaching the
/// microphone, as a starting hint: the 40 ms playback and capture buffers.
/// AEC3 measures the real delay itself.
const STREAM_DELAY_MS: i32 = 80;

// RNNoise's frame is ours: 10 ms at 48 kHz.
const _: () = assert!(nnnoiseless::FRAME_SIZE == SAMPLES && RATE == 48_000);

/// The microphone's level after processing, for the sensitivity meter.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct InputLevel {
    /// dBFS, from [`QUIET`] to 0, with a meter's fall-back.
    pub db: f32,
    /// The gate hears voice: above the threshold or in its hangover.
    pub voice: bool,
}
impl Default for InputLevel {
    fn default() -> Self {
        Self {
            db: QUIET,
            voice: false,
        }
    }
}

/// The processing settings one chain was built with.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Config {
    echo: bool,
    gain: bool,
    noise: Noise,
}
impl Config {
    fn of(settings: &Settings) -> Option<Self> {
        settings.processing().then_some(Self {
            echo: settings.echo_cancellation,
            gain: settings.gain_control,
            noise: settings.noise(),
        })
    }
}

/// The processing chain. Off or Standard noise suppression runs one
/// libwebrtc module, which keeps its own order: high-pass filter, echo
/// cancellation, noise suppression, gain control. Strong splits it around
/// RNNoise:
///
/// - Echo cancellation first. AEC3 models the path from the speaker to the
///   microphone, and RNNoise's gains, changing every 10 ms with what the
///   microphone hears, would make that path change all the time. RNNoise
///   then takes most of what echo is left; on its own it would keep the
///   echo, a voice to it.
/// - Then RNNoise, which is trained on noisy speech as microphones hear it,
///   so it comes before any other suppressor. It removes noise that isn't
///   steady (typing, clatter) and most that is.
/// - Then libwebrtc's suppressor on what RNNoise leaves, as Mumble's
///   "both": a steady residue that it estimates well over a pause. On the
///   A2b fixture's pink noise RNNoise alone left the pauses only 3-5 dB
///   below Standard; with both they're 13-18 dB below.
/// - Then gain control (in the same module, after its suppressor), so it
///   levels the voice that is sent instead of noise about to be removed
///   (with Standard, AGC2 lifts steady noise back up for its first seconds),
///   and brings back up any voice the suppressors turned down.
/// - Then the gate, which as before measures what would be sent: with the
///   noise gone between syllables, its automatic floor drops and it closes
///   in the pauses.
#[derive(Default)]
struct Apm {
    config: Option<Config>,
    /// libwebrtc's module: the whole chain, or with Strong noise suppression
    /// the echo canceller and high-pass filter before RNNoise. It takes the
    /// far-end reference.
    module: Option<AudioProcessingModule>,
    /// Strong noise suppression.
    rnnoise: Option<Box<Rnnoise>>,
    /// With Strong noise suppression, a second libwebrtc module after
    /// RNNoise: its suppressor, and gain control when that's on.
    after: Option<AudioProcessingModule>,
}
impl Apm {
    /// libwebrtc fixes a module's settings when it is built, so a change
    /// builds a new chain; the echo canceller converges again in a second
    /// or two.
    fn configure(&mut self, config: Option<Config>) {
        if config == self.config {
            return;
        }
        self.config = config;
        let apm = AudioProcessingModule::new;
        (self.module, self.rnnoise, self.after) = match config {
            None => (None, None, None),
            Some(c) if c.noise == Noise::Strong => (
                // RNNoise high-passes its input itself.
                c.echo.then(|| apm(true, false, true, false)),
                Some(Box::new(Rnnoise::new())),
                Some(apm(false, c.gain, false, true)),
            ),
            Some(c) => (
                Some(apm(c.echo, c.gain, true, c.noise == Noise::Standard)),
                None,
                None,
            ),
        };
    }

    fn process(&mut self, frame: &mut Frame) {
        if let Some(module) = &mut self.module {
            if self.config.is_some_and(|c| c.echo) {
                let _ = module.set_stream_delay_ms(STREAM_DELAY_MS);
            }
            let _ = module.process_stream(frame, RATE as i32, 1);
        }
        if let Some(rnnoise) = &mut self.rnnoise {
            rnnoise.process(frame);
        }
        if let Some(after) = &mut self.after {
            let _ = after.process_stream(frame, RATE as i32, 1);
        }
    }
}

/// One incoming microphone's filter history. Run on its receive task before
/// the jitter ring, outside the shared mixer lock. The decoder can deliver
/// samples in different-sized batches; the filters require exactly 10 ms.
#[derive(Default)]
pub(super) struct IncomingVoice {
    apm: Apm,
    pending: Vec<i16>,
}

impl IncomingVoice {
    pub(super) fn push(
        &mut self,
        settings: PeerVoice,
        samples: &[i16],
        mut play: impl FnMut(&[i16]),
    ) {
        if settings == PeerVoice::default() {
            self.apm.configure(None);
            if !self.pending.is_empty() {
                play(&self.pending);
                self.pending.clear();
            }
            play(samples);
            return;
        }
        self.apm.configure(Some(Config {
            echo: false,
            gain: settings.automatic_gain,
            noise: settings.noise,
        }));
        self.pending.extend_from_slice(samples);
        let (frames, _) = self.pending.as_chunks_mut::<SAMPLES>();
        let ready = frames.len() * SAMPLES;
        for frame in frames {
            self.apm.process(frame);
        }
        if ready > 0 {
            play(&self.pending[..ready]);
            self.pending.drain(..ready);
        }
    }
}

/// RNNoise on 10 ms frames, 16-bit samples as floats in and out.
struct Rnnoise {
    state: Box<DenoiseState<'static>>,
    input: [f32; SAMPLES],
    output: [f32; SAMPLES],
    /// The first frame out is RNNoise warming up; it is silenced.
    started: bool,
}
impl Rnnoise {
    fn new() -> Self {
        Self {
            state: DenoiseState::new(),
            input: [0.0; SAMPLES],
            output: [0.0; SAMPLES],
            started: false,
        }
    }
    /// Denoise a frame in place. What comes out is 10 ms behind what goes
    /// in: RNNoise's windows overlap by a frame.
    fn process(&mut self, frame: &mut Frame) {
        for (input, &sample) in self.input.iter_mut().zip(frame.iter()) {
            *input = f32::from(sample);
        }
        self.state.process_frame(&mut self.output, &self.input);
        if !std::mem::replace(&mut self.started, true) {
            *frame = [0; SAMPLES];
            return;
        }
        for (sample, &output) in frame.iter_mut().zip(self.output.iter()) {
            // A float-to-integer cast saturates: overshoot clips at full
            // scale.
            *sample = output.round() as i16;
        }
    }
}

/// One call session's microphone processing, shared by its capture and its
/// mixer.
#[derive(Clone)]
pub(super) struct Voice {
    apm: Arc<Mutex<Apm>>,
    level: watch::Sender<InputLevel>,
    /// Whether you're speaking by the gate, for the voice roster; changes
    /// only when that does.
    talking: watch::Sender<bool>,
}
impl Voice {
    /// `level` is the call's meter, kept across sessions of the call.
    pub(super) fn new(level: watch::Sender<InputLevel>) -> Self {
        Self {
            apm: Arc::default(),
            level,
            talking: watch::Sender::new(false),
        }
    }
    fn apm(&self) -> std::sync::MutexGuard<'_, Apm> {
        self.apm.lock().unwrap_or_else(PoisonError::into_inner)
    }
    /// The mixer's far-end tap: every frame that reached the speaker.
    pub(super) fn reference(&self) -> impl FnMut(&Frame) + Send + 'static {
        let voice = self.clone();
        move |frame| voice.played(frame)
    }
    /// A frame that reached the speaker: the echo canceller's reference.
    fn played(&self, frame: &Frame) {
        let mut apm = self.apm();
        if apm.config.is_some_and(|c| c.echo)
            && let Some(module) = &mut apm.module
        {
            let mut frame = *frame;
            let _ = module.process_reverse_stream(&mut frame, RATE as i32, 1);
        }
    }
    /// Run one microphone frame through processing in place.
    fn process(&self, frame: &mut Frame, settings: &Settings) {
        let mut apm = self.apm();
        apm.configure(Config::of(settings));
        apm.process(frame);
    }
    /// Start a capture: the gate starts closed, its noise floor afresh.
    pub(super) fn capture(&self) -> Capture {
        Capture {
            voice: self.clone(),
            gate: Gate::default(),
            meter: QUIET,
        }
    }
    /// The microphone is closed (muted, deafened, waiting for the talk key or
    /// failed): no level and no speaking.
    pub(super) fn closed(&self) {
        self.level.send_if_modified(|level| {
            let changed = *level != InputLevel::default();
            *level = InputLevel::default();
            changed
        });
        self.talking
            .send_if_modified(|t| std::mem::replace(t, false));
    }
    pub(super) fn talking(&self) -> watch::Receiver<bool> {
        self.talking.subscribe()
    }
}

/// One open microphone's processing state.
pub(super) struct Capture {
    voice: Voice,
    gate: Gate,
    meter: f32,
}
impl Capture {
    /// Process one captured frame in place and gate it. With push-to-talk
    /// the key is the gate: a held key always sends.
    pub(super) fn frame(&mut self, frame: &mut Frame, settings: &Settings, push_to_talk: bool) {
        scale(frame, settings.input_volume);
        self.voice.process(frame, settings);
        let db = level(frame);
        let voice = self.gate.decide(db, settings.sensitivity());
        self.gate.shape(frame, voice || push_to_talk);
        // The meter jumps up and falls back at 30 dB a second, so a 20 Hz
        // redraw still shows each syllable's peak.
        self.meter = db.max(self.meter - 0.3);
        self.voice.level.send_replace(InputLevel {
            db: self.meter,
            voice,
        });
        self.voice
            .talking
            .send_if_modified(|t| std::mem::replace(t, voice) != voice);
    }
}

/// Scale a frame by `percent` (the input volume), clipping at full scale.
fn scale(frame: &mut Frame, percent: u8) {
    if percent == 100 {
        return;
    }
    for sample in frame.iter_mut() {
        let scaled = i32::from(*sample) * i32::from(percent) / 100;
        *sample = scaled.clamp(i16::MIN.into(), i16::MAX.into()) as i16;
    }
}

/// A frame's RMS level in dBFS, at least [`QUIET`].
pub(super) fn level(frame: &Frame) -> f32 {
    let power = frame.iter().map(|&s| f64::from(s).powi(2)).sum::<f64>() / SAMPLES as f64;
    let db = 10.0 * (power / f64::from(i16::MAX).powi(2)).log10();
    (db as f32).max(QUIET)
}

/// The voice-activity gate.
struct Gate {
    /// The automatic threshold's noise floor, dBFS.
    floor: f32,
    /// Frames left before a gate with nothing above it closes.
    hold: u32,
    /// Whether the last frame was sent.
    sent: bool,
}
impl Default for Gate {
    fn default() -> Self {
        Self {
            floor: FLOOR_START,
            hold: 0,
            sent: false,
        }
    }
}
impl Gate {
    fn threshold(&self, sensitivity: Sensitivity) -> f32 {
        match sensitivity {
            Sensitivity::Auto => (self.floor + AUTO_MARGIN).max(AUTO_MIN),
            Sensitivity::Threshold(db) => db,
        }
    }
    /// Whether a frame at `db` is voice, counting the hangover.
    fn decide(&mut self, db: f32, sensitivity: Sensitivity) -> bool {
        let above = match sensitivity {
            // −100 dB sends everything, digital silence included.
            Sensitivity::Threshold(t) if t <= QUIET => true,
            _ => db >= self.threshold(sensitivity),
        };
        if db < self.floor {
            self.floor = (self.floor - FLOOR_FALL * (self.floor - db)).max(db);
        } else {
            self.floor = (self.floor + FLOOR_RISE).min(db);
        }
        if above {
            self.hold = HANGOVER;
            true
        } else if self.hold > 0 {
            self.hold -= 1;
            true
        } else {
            false
        }
    }
    /// Silence a frame below the gate, ramping across the frame where it
    /// opens or closes so the edge doesn't click.
    fn shape(&mut self, frame: &mut Frame, send: bool) {
        let was = std::mem::replace(&mut self.sent, send);
        match (was, send) {
            (true, true) => {}
            (false, false) => *frame = [0; SAMPLES],
            (false, true) => ramp(frame, |n| n),
            (true, false) => ramp(frame, |n| SAMPLES - n),
        }
    }
}
fn ramp(frame: &mut Frame, gain: impl Fn(usize) -> usize) {
    for (n, sample) in frame.iter_mut().enumerate() {
        *sample = (i32::from(*sample) * gain(n) as i32 / SAMPLES as i32) as i16;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::TAU;

    fn tone(hz: f64, amplitude: f64, start: usize) -> Frame {
        std::array::from_fn(|n| {
            (amplitude * (TAU * hz * (start + n) as f64 / f64::from(RATE)).sin()).round() as i16
        })
    }
    /// The amplitude of `hz` in `samples`, by correlation.
    fn amplitude(samples: &[i16], hz: f64) -> f64 {
        let (mut re, mut im) = (0.0, 0.0);
        for (n, &s) in samples.iter().enumerate() {
            let phase = TAU * hz * n as f64 / f64::from(RATE);
            re += f64::from(s) * phase.cos();
            im += f64::from(s) * phase.sin();
        }
        2.0 * re.hypot(im) / samples.len() as f64
    }
    fn db(ratio: f64) -> f64 {
        20.0 * ratio.log10()
    }
    /// A repeatable noise generator (xorshift), white or pink.
    struct Noise(u64, [f64; 3]);
    impl Noise {
        fn white(&mut self) -> f64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 >> 11) as f64 / (1u64 << 53) as f64 * 2.0 - 1.0
        }
        /// Paul Kellet's economy pink filter.
        fn pink(&mut self) -> f64 {
            let w = self.white();
            let b = &mut self.1;
            b[0] = 0.99765 * b[0] + w * 0.0990460;
            b[1] = 0.96300 * b[1] + w * 0.2965164;
            b[2] = 0.57000 * b[2] + w * 1.0526913;
            (b[0] + b[1] + b[2] + w * 0.1848) / 4.0
        }
    }
    fn settings(echo: bool, noise: bool, gain: bool) -> Settings {
        Settings {
            echo_cancellation: echo,
            noise_suppression: noise,
            gain_control: gain,
            ..Settings::default()
        }
    }
    /// Strong noise suppression, with or without the other two.
    fn strong(echo: bool, gain: bool) -> Settings {
        Settings {
            noise_suppressor: crate::call_settings::Suppressor::Strong,
            ..settings(echo, true, gain)
        }
    }
    fn open(threshold: f32) -> Settings {
        Settings {
            auto_sensitivity: false,
            threshold,
            ..settings(false, false, false)
        }
    }

    #[test]
    fn levels_are_rms_dbfs() {
        assert_eq!(level(&[0; SAMPLES]), QUIET);
        assert!((level(&[i16::MAX; SAMPLES])).abs() < 0.01);
        // A full-scale sine is 3 dB below a full-scale square.
        assert!((level(&tone(1000.0, 32767.0, 0)) + 3.01).abs() < 0.05);
    }

    #[test]
    fn the_input_volume_scales_the_microphone_and_clips() {
        let mut frame = [0; SAMPLES];
        frame[..3].copy_from_slice(&[1_000, -30_000, 20_000]);
        scale(&mut frame, 150);
        assert_eq!(frame[..3], [1_500, i16::MIN, 30_000]);
        scale(&mut frame, 100);
        assert_eq!(frame[0], 1_500, "100 % leaves it as it is");
        scale(&mut frame, 0);
        assert_eq!(level(&frame), QUIET);
    }

    #[test]
    fn manual_gate_opens_at_once_holds_200_ms_and_closes_quietly() {
        let mut gate = Gate::default();
        let at = Sensitivity::Threshold(-40.0);
        assert!(!gate.decide(-45.0, at));
        assert!(gate.decide(-39.0, at), "opens on the first loud frame");
        for _ in 0..HANGOVER {
            assert!(gate.decide(-60.0, at), "word ends aren't cut");
        }
        assert!(!gate.decide(-60.0, at));
        assert!(gate.decide(-80.0, Sensitivity::Threshold(-100.0)));
        assert!(gate.decide(QUIET, Sensitivity::Threshold(-100.0)));
    }

    #[test]
    fn gate_edges_ramp_and_closed_frames_are_silent() {
        let mut gate = Gate::default();
        let mut frame = [1000; SAMPLES];
        gate.shape(&mut frame, false);
        assert_eq!(frame, [0; SAMPLES]);
        let mut frame = [1000; SAMPLES];
        gate.shape(&mut frame, true);
        assert_eq!((frame[0], frame[SAMPLES / 2]), (0, 500));
        let mut frame = [1000; SAMPLES];
        gate.shape(&mut frame, true);
        assert_eq!(frame, [1000; SAMPLES]);
        gate.shape(&mut frame, false);
        assert_eq!(
            (frame[0], frame[SAMPLES / 2], frame[SAMPLES - 1]),
            (1000, 500, 2)
        );
    }

    #[test]
    fn auto_gate_learns_steady_sound_and_still_hears_speech_over_it() {
        let mut gate = Gate::default();
        let mut noise = Noise(7, [0.0; 3]);
        let mut wobble = |base: f32| base + noise.white() as f32 * 3.0;
        // A quiet room: the floor drops to it within a few frames.
        for _ in 0..20 {
            gate.decide(wobble(-75.0), Sensitivity::Auto);
        }
        assert!(gate.floor < -72.0, "floor {}", gate.floor);
        // Nothing below −60 dBFS opens it, however low the floor.
        assert_eq!(gate.threshold(Sensitivity::Auto), AUTO_MIN);
        gate.floor = -95.0;
        assert!(!gate.decide(-65.0, Sensitivity::Auto), "a flicker");
        gate.floor = -75.0;
        // A fan starts 25 dB louder: sent at first, learned within seconds.
        let sent = (0..1000)
            .filter(|_| gate.decide(wobble(-50.0), Sensitivity::Auto))
            .count();
        assert!(!gate.decide(wobble(-50.0), Sensitivity::Auto));
        assert!(sent < 500, "sent {sent} frames of fan");
        // Speech: syllables 25 dB over the fan, with short dips between.
        let sent = (0..300)
            .filter(|n| {
                let db = if n % 25 < 15 { -25.0 } else { -50.0 };
                gate.decide(wobble(db), Sensitivity::Auto)
            })
            .count();
        assert_eq!(sent, 300, "every syllable and gap sent");
        assert!(
            gate.floor < -45.0,
            "speech left the floor at {}",
            gate.floor
        );
        // A steady sound is noise however loud: a held tone stops within
        // seconds.
        let sent = (0..1000)
            .filter(|_| gate.decide(wobble(-15.0), Sensitivity::Auto))
            .count();
        assert!(sent < 1000 && !gate.decide(wobble(-15.0), Sensitivity::Auto));
    }

    #[test]
    fn defaults_silence_steady_noise_and_send_speech_over_it() {
        // Real pink noise at −35 dBFS through all three modules and the
        // automatic gate, as a fan next to a microphone; then the same with
        // Strong noise suppression.
        for (name, chosen) in [
            ("defaults", Settings::default()),
            ("Strong", strong(true, true)),
        ] {
            let (level, _meter) = watch::channel(InputLevel::default());
            let voice = Voice::new(level);
            let mut capture = voice.capture();
            let mut noise = Noise(5, [0.0; 3]);
            let mut sent = Vec::new();
            for i in 0..1600 {
                let talker = if i >= 1200 {
                    voiced(410.0, 6000.0, i * SAMPLES)
                } else {
                    [0; SAMPLES]
                };
                let mut frame: Frame = std::array::from_fn(|n| {
                    talker[n].saturating_add((noise.pink() * 2600.0) as i16)
                });
                capture.frame(&mut frame, &chosen, false);
                sent.push(frame != [0; SAMPLES]);
            }
            let seconds: Vec<usize> = sent
                .chunks(100)
                .map(|s| s.iter().filter(|&&s| s).count())
                .collect();
            assert!(
                seconds[5..12].iter().all(|&n| n == 0),
                "{name}: steady noise still sent after 5 s: {seconds:?}"
            );
            // Syllables over it go out whole, but for the first 10 ms of the
            // first one, while the gate opens.
            let sounding: Vec<usize> = sent[1200..]
                .as_chunks::<25>()
                .0
                .iter()
                .map(|s| s[..15].iter().filter(|&&s| s).count())
                .collect();
            assert!(
                sounding[0] >= 14 && sounding[1..].iter().all(|&n| n == 15),
                "{name}: sounding frames sent per syllable: {sounding:?}"
            );
        }
    }

    #[test]
    fn capture_meters_gates_and_reports_speaking_once_per_change() {
        let (level, mut meter) = watch::channel(InputLevel::default());
        let voice = Voice::new(level);
        let mut talking = voice.talking();
        let mut capture = voice.capture();
        let quiet = open(-30.0);
        let mut frame = tone(410.0, 1000.0, 0);
        capture.frame(&mut frame, &quiet, false);
        assert_eq!(frame, [0; SAMPLES], "below the threshold");
        assert!(!meter.borrow_and_update().voice);
        assert!((meter.borrow().db + 33.3).abs() < 0.2);
        assert!(!talking.has_changed().unwrap());
        let mut frame = tone(410.0, 10_000.0, SAMPLES);
        capture.frame(&mut frame, &quiet, false);
        assert!(meter.borrow().voice && *talking.borrow_and_update());
        // Push-to-talk sends a quiet frame without calling it speech.
        let mut capture = voice.capture();
        let mut frame = tone(410.0, 1000.0, 0);
        capture.frame(&mut frame, &quiet, true);
        assert_ne!(frame, [0; SAMPLES]);
        assert!(!meter.borrow().voice && !*talking.borrow_and_update());
        voice.closed();
        assert_eq!(*meter.borrow(), InputLevel::default());
        assert!(!*talking.borrow());
    }

    /// Run `frames` 10 ms frames through a fresh module; `far` makes the
    /// frame played on the speaker, `near` the microphone's given it.
    fn run(
        settings: &Settings,
        frames: usize,
        mut far: impl FnMut(usize) -> Frame,
        mut near: impl FnMut(usize, &Frame) -> Frame,
    ) -> Vec<i16> {
        let (level, _meter) = watch::channel(InputLevel::default());
        let voice = Voice::new(level);
        let mut out = Vec::with_capacity(frames * SAMPLES);
        for i in 0..frames {
            let played = far(i);
            voice.played(&played);
            let mut mic = near(i, &played);
            voice.process(&mut mic, settings);
            out.extend_from_slice(&mic);
        }
        out
    }
    /// The last `seconds` of `out`.
    fn tail(out: &[i16], seconds: usize) -> &[i16] {
        &out[out.len() - seconds * RATE as usize..]
    }

    /// Bruno's syllables: 150 ms of `hz`, 100 ms of silence.
    fn syllables(hz: f64, amplitude: f64, start: usize) -> Frame {
        let mut frame = tone(hz, amplitude, start);
        for (n, sample) in frame.iter_mut().enumerate() {
            if (start + n) % (RATE as usize / 4) >= RATE as usize * 3 / 20 {
                *sample = 0;
            }
        }
        frame
    }
    /// Voiced syllables: `hz` and its next three harmonics, falling off
    /// like a voice's.
    fn voiced(hz: f64, amplitude: f64, start: usize) -> Frame {
        let mut frame = [0i16; SAMPLES];
        for h in 1..=4 {
            let part = syllables(hz * f64::from(h), amplitude / f64::from(h), start);
            for (out, part) in frame.iter_mut().zip(part) {
                *out = out.saturating_add(part);
            }
        }
        frame
    }
    /// The mean amplitude of `hz` over the sounding part of each syllable
    /// in `samples` (which starts on a syllable).
    fn syllable_amplitude(samples: &[i16], hz: f64) -> f64 {
        const SYLLABLE: usize = RATE as usize / 4;
        let chunks: Vec<_> = samples
            .as_chunks::<SYLLABLE>()
            .0
            .iter()
            .map(|c| amplitude(&c[RATE as usize / 50..RATE as usize * 13 / 100], hz))
            .collect();
        chunks.iter().sum::<f64>() / chunks.len() as f64
    }

    #[test]
    fn echo_canceller_removes_the_speakers_echo_and_keeps_the_talker() {
        // Bruno's syllables at 670 Hz play here and return 60 ms later at
        // −6 dB, under Alice's own steady 410 Hz, as in the A2 fixture.
        let echo = |s: &Settings| {
            let mut history = Vec::<Frame>::new();
            run(
                s,
                600,
                |i| voiced(670.0, 7000.0, i * SAMPLES),
                move |i, played| {
                    history.push(*played);
                    let back = history.len().checked_sub(7).map(|n| history[n]);
                    let talker = tone(410.0, 7000.0, i * SAMPLES);
                    std::array::from_fn(|n| talker[n] + back.map_or(0, |b| b[n] / 2))
                },
            )
        };
        let raw = echo(&settings(false, false, false));
        let cancelled = echo(&settings(true, false, false));
        let (raw, cancelled) = (tail(&raw, 2), tail(&cancelled, 2));
        let drop = db(amplitude(raw, 670.0) / amplitude(cancelled, 670.0));
        let kept = db(amplitude(cancelled, 410.0) / amplitude(raw, 410.0));
        assert!(drop >= 25.0, "echo dropped only {drop:.1} dB");
        assert!(kept.abs() <= 6.0, "talker changed {kept:+.1} dB");
        // Strong noise suppression after the canceller: RNNoise takes most
        // of what echo is left. Its second suppressor holds the steady
        // talker down, as Standard's does a tone that never pauses. Without
        // the canceller the echo stays: it sounds like a voice.
        let strong_out = echo(&strong(true, false));
        let strong_out = tail(&strong_out, 2);
        let drop = db(amplitude(raw, 670.0) / amplitude(strong_out, 670.0));
        let kept = db(amplitude(strong_out, 410.0) / amplitude(raw, 410.0));
        assert!(drop >= 40.0, "Strong: echo dropped only {drop:.1} dB");
        assert!(
            (-16.0..=0.0).contains(&kept),
            "Strong: talker changed {kept:+.1} dB"
        );
        let alone = echo(&strong(false, false));
        let drop = db(amplitude(raw, 670.0) / amplitude(tail(&alone, 2), 670.0));
        assert!(
            drop < 10.0,
            "Strong without the canceller took the echo {drop:.1} dB down"
        );
    }

    #[test]
    fn noise_suppression_lowers_pink_noise_and_keeps_speech() {
        let noisy = |s: &Settings, talker: fn(f64, f64, usize) -> Frame| {
            let mut noise = Noise(11, [0.0; 3]);
            run(
                s,
                800,
                |_| [0; SAMPLES],
                move |i, _| {
                    let talker = talker(410.0, 3000.0, i * SAMPLES);
                    std::array::from_fn(|n| talker[n] + (noise.pink() * 2500.0) as i16)
                },
            )
        };
        let raw = noisy(&settings(false, false, false), syllables);
        let clean = noisy(&settings(false, true, false), syllables);
        let (raw, clean) = (tail(&raw, 3), tail(&clean, 3));
        // The noise floor away from the voice: bins from 1 to 4 kHz.
        let floor = |s: &[i16]| {
            (0..12)
                .map(|k| amplitude(s, 1000.0 + 250.0 * k as f64).powi(2))
                .sum::<f64>()
                .sqrt()
        };
        let lowered = db(floor(raw) / floor(clean));
        let kept = db(syllable_amplitude(clean, 410.0) / syllable_amplitude(raw, 410.0));
        assert!(lowered >= 10.0, "noise lowered only {lowered:.1} dB");
        assert!(kept.abs() <= 3.0, "speech changed {kept:+.1} dB");
        // A tone that never pauses looks like noise: it is turned down by
        // the suppressor's limit, 12 dB or so, and no further. This is why
        // the fixtures measure processing with syllables.
        let raw = noisy(&settings(false, false, false), tone);
        let clean = noisy(&settings(false, true, false), tone);
        let steady = db(amplitude(tail(&clean, 3), 410.0) / amplitude(tail(&raw, 3), 410.0));
        assert!(
            (-16.0..=-8.0).contains(&steady),
            "steady tone {steady:+.1} dB"
        );
    }

    /// The RMS of the pauses between syllables in `samples` (which starts
    /// on a syllable), leaving out RNNoise's 10 ms delay and the
    /// suppressors' release.
    fn pauses(samples: &[i16]) -> f64 {
        const SYLLABLE: usize = RATE as usize / 4;
        let pause = RATE as usize * 18 / 100..RATE as usize * 24 / 100;
        let power: Vec<f64> = samples
            .as_chunks::<SYLLABLE>()
            .0
            .iter()
            .flat_map(|c| c[pause.clone()].iter().map(|&s| f64::from(s).powi(2)))
            .collect();
        (power.iter().sum::<f64>() / power.len() as f64).sqrt()
    }

    #[test]
    fn strong_noise_suppression_clears_the_pauses_further_and_keeps_speech() {
        // Pink noise at −29 dBFS under voiced syllables, as in the A2b
        // fixture, with and without gain control after the suppressor.
        for gain in [false, true] {
            let noisy = |s: &Settings| {
                let mut noise = Noise(11, [0.0; 3]);
                run(
                    s,
                    800,
                    |_| [0; SAMPLES],
                    move |i, _| {
                        let talker = voiced(410.0, 5000.0, i * SAMPLES);
                        std::array::from_fn(|n| talker[n] + (noise.pink() * 2500.0) as i16)
                    },
                )
            };
            let off = noisy(&settings(false, false, gain));
            let standard = noisy(&settings(false, true, gain));
            let rnnoise = noisy(&strong(false, gain));
            let (off, standard, rnnoise) = (tail(&off, 3), tail(&standard, 3), tail(&rnnoise, 3));
            let lowered = |s: &[i16]| db(pauses(off) / pauses(s));
            let kept =
                |s: &[i16]| db(syllable_amplitude(s, 410.0) / syllable_amplitude(off, 410.0));
            let (standard, rnnoise) = (
                (lowered(standard), kept(standard)),
                (lowered(rnnoise), kept(rnnoise)),
            );
            // Measured: Standard 14.1 dB down (11.4 with gain control),
            // Strong 23.9 (21.2; RNNoise alone 20.8 and 18.1); the syllables
            // within 1.2 dB.
            assert!(
                rnnoise.0 >= 18.0 && rnnoise.0 >= standard.0 + 6.0,
                "gain control {gain}: pauses {:.1} dB down with Standard, {:.1} with Strong",
                standard.0,
                rnnoise.0,
            );
            assert!(
                rnnoise.1.abs() <= 2.0,
                "gain control {gain}: syllables {:+.1} dB with Strong",
                rnnoise.1
            );
        }
    }

    #[test]
    fn rnnoise_takes_our_frames_one_frame_late_and_starts_silent() {
        let mut rnnoise = Rnnoise::new();
        let mut input = Vec::new();
        let mut output = Vec::new();
        for i in 0..100 {
            let mut frame = if i < 20 {
                [0; SAMPLES]
            } else {
                voiced(410.0, 8000.0, i * SAMPLES)
            };
            input.extend_from_slice(&frame);
            rnnoise.process(&mut frame);
            output.extend_from_slice(&frame);
        }
        // Digital silence stays silent, the first frame out included.
        assert!(output[..20 * SAMPLES].iter().all(|&s| s == 0));
        // The voice comes out whole, one frame (480 samples) behind.
        let correlation = |lag: usize| -> f64 {
            (40 * SAMPLES..90 * SAMPLES)
                .map(|n| f64::from(input[n]) * f64::from(output[n + lag]))
                .sum()
        };
        let lag = (0..2 * SAMPLES)
            .max_by(|&a, &b| correlation(a).total_cmp(&correlation(b)))
            .unwrap();
        // Within a sample or two: RNNoise's high-pass filter shifts the
        // phase a little.
        assert!(lag.abs_diff(SAMPLES) <= 2, "lag {lag}");
        let kept = db(syllable_amplitude(&output[50 * SAMPLES..], 410.0)
            / syllable_amplitude(&input[50 * SAMPLES..], 410.0));
        assert!(kept.abs() <= 2.0, "voice {kept:+.1} dB");
        // A fresh state's first frame out is silenced, voice or not.
        let mut fresh = Rnnoise::new();
        let mut frame = voiced(410.0, 8000.0, 0);
        fresh.process(&mut frame);
        assert_eq!(frame, [0; SAMPLES]);
    }

    #[test]
    fn strong_splits_the_chain_around_rnnoise() {
        let chain = |s: &Settings| {
            let mut apm = Apm::default();
            apm.configure(Config::of(s));
            (
                apm.module.is_some(),
                apm.rnnoise.is_some(),
                apm.after.is_some(),
            )
        };
        // Off and Standard: one libwebrtc module, or none at all.
        assert_eq!(chain(&settings(true, true, true)), (true, false, false));
        assert_eq!(chain(&settings(false, false, true)), (true, false, false));
        assert_eq!(chain(&settings(false, false, false)), (false, false, false));
        // Strong: echo cancellation only when it's on, RNNoise, then
        // libwebrtc's suppressor with gain control if that's on.
        assert_eq!(chain(&strong(true, true)), (true, true, true));
        assert_eq!(chain(&strong(false, true)), (false, true, true));
        assert_eq!(chain(&strong(true, false)), (true, true, true));
        assert_eq!(chain(&strong(false, false)), (false, true, true));
        // A change of choice builds a new chain; the same one keeps it.
        let mut apm = Apm::default();
        apm.configure(Config::of(&settings(true, true, true)));
        apm.configure(Config::of(&strong(true, true)));
        assert!(apm.rnnoise.is_some() && apm.after.is_some());
        apm.rnnoise.as_mut().unwrap().started = true;
        apm.configure(Config::of(&strong(true, true)));
        assert!(apm.rnnoise.as_ref().unwrap().started, "kept");
        apm.configure(Config::of(&settings(true, true, true)));
        assert!(apm.rnnoise.is_none() && apm.after.is_none());
    }

    #[test]
    fn incoming_gain_processes_split_frames_and_off_passes_every_sample() {
        let gain = PeerVoice {
            automatic_gain: true,
            ..Default::default()
        };
        let input: Vec<_> = (0..100)
            .flat_map(|i| voiced(410., 1200., i * SAMPLES))
            .collect();
        let mut voice = IncomingVoice::default();
        let mut output = Vec::new();
        for batch in input.chunks(257) {
            voice.push(gain, batch, |processed| output.extend_from_slice(processed));
        }
        assert_eq!(output.len(), input.len());
        assert!(amplitude(&output, 410.) > amplitude(&input, 410.) * 1.2);
        output.clear();
        voice.push(gain, &[1, 2], |_| panic!("incomplete frame"));
        voice.push(PeerVoice::default(), &[3, 4], |s| {
            output.extend_from_slice(s)
        });
        assert_eq!(output, [1, 2, 3, 4]);
    }

    /// What each chain, and RNNoise alone, costs per 10 ms frame, as a share
    /// of one core.
    #[test]
    #[ignore = "a measurement: cargo test processing_cost -- --ignored --nocapture"]
    fn processing_cost() {
        const FRAMES: usize = 6000;
        let mut noise = Noise(5, [0.0; 3]);
        let frames: Vec<Frame> = (0..FRAMES)
            .map(|i| {
                let talker = voiced(410.0, 5000.0, i * SAMPLES);
                std::array::from_fn(|n| talker[n] + (noise.pink() * 2500.0) as i16)
            })
            .collect();
        let report = |name: &str, started: std::time::Instant| {
            let each = started.elapsed().as_secs_f64() / FRAMES as f64;
            eprintln!(
                "{name}: {:.0} µs a frame, {:.2} % of a core",
                each * 1e6,
                each / 0.01 * 100.0
            );
        };
        for (name, chosen) in [
            ("Off, echo, gain", settings(true, false, true)),
            ("Standard, echo, gain", settings(true, true, true)),
            ("Strong, echo, gain", strong(true, true)),
        ] {
            let started = std::time::Instant::now();
            run(&chosen, FRAMES, |_| [0; SAMPLES], |i, _| frames[i]);
            report(name, started);
        }
        let mut rnnoise = Rnnoise::new();
        let started = std::time::Instant::now();
        for frame in &frames {
            rnnoise.process(&mut frame.clone());
        }
        report("RNNoise alone", started);
        let mut incoming = std::array::from_fn::<_, 4, _>(|_| IncomingVoice::default());
        let strong = PeerVoice {
            noise: crate::call_settings::Noise::Strong,
            automatic_gain: true,
        };
        let started = std::time::Instant::now();
        for frame in &frames {
            for voice in &mut incoming {
                voice.push(strong, frame, |samples| {
                    std::hint::black_box(samples);
                });
            }
        }
        report(
            "Four incoming microphones, Strong + automatic gain, combined",
            started,
        );
    }

    #[test]
    fn gain_control_settles_on_a_steady_tone_within_3_db() {
        let steady = |s: &Settings| {
            run(
                s,
                2000,
                |_| [0; SAMPLES],
                |i, _| tone(410.0, 7000.0, i * SAMPLES),
            )
        };
        let raw = steady(&settings(false, false, false));
        let out = steady(&settings(false, false, true));
        let reference = amplitude(tail(&raw, 1), 410.0);
        let second = |n: usize| {
            let window = &out[n * RATE as usize..(n + 1) * RATE as usize];
            db(amplitude(window, 410.0) / reference)
        };
        // It starts with some gain and backs off within two seconds.
        assert!(second(0) > 3.0, "first second {:+.1} dB", second(0));
        for n in 2..20 {
            assert!(second(n).abs() <= 3.0, "second {n}: {:+.1} dB", second(n));
        }
    }
}
