use std::collections::VecDeque;

use nnnoiseless::DenoiseState;
use serde::{Deserialize, Serialize};
use sonora::config::{AdaptiveDigital, EchoCanceller, GainController2, HighPassFilter, MaxProcessingRate, NoiseSuppression, NoiseSuppressionLevel, Pipeline};
use sonora::{AudioProcessing, Config, StreamConfig};

use super::audio::RATE;

pub const BLOCK: usize = RATE as usize / 100;
pub type Block = [[f32; 2]; BLOCK];

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Channels {
    #[default]
    Stereo,
    Mono,
    Left,
    Right,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Noise {
    #[default]
    Off,
    Light,
    Medium,
    Strong,
    Voice,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Compressor {
    #[default]
    Off,
    Light,
    Medium,
    Strong,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Filters {
    pub channels: Channels,
    pub low_cut: bool,
    pub echo: bool,
    pub echo_device: String,
    pub noise: Noise,
    pub gate: bool,
    pub gate_level: f32,
    pub gain: f32,
    pub auto_gain: bool,
    pub compressor: Compressor,
    pub offset: i32,
}

impl Default for Filters {
    fn default() -> Self {
        Self {
            channels: Channels::Stereo,
            low_cut: false,
            echo: false,
            echo_device: String::new(),
            noise: Noise::Off,
            gate: false,
            gate_level: -45.0,
            gain: 0.0,
            auto_gain: false,
            compressor: Compressor::Off,
            offset: 0,
        }
    }
}

impl Filters {
    pub fn tidy(&mut self) {
        self.gate_level = self.gate_level.clamp(-80.0, -10.0);
        self.gain = self.gain.clamp(-20.0, 30.0);
        self.offset = self.offset.clamp(-100, 1000);
    }

    pub fn change_sound(&self) -> bool {
        *self != Self { offset: self.offset, gate_level: self.gate_level, echo_device: self.echo_device.clone(), ..Self::default() }
    }
}

pub struct Chain {
    channels: Channels,
    voice: Option<AudioProcessing>,
    denoise: Option<[Box<DenoiseState<'static>>; 2]>,
    gate: Option<Gate>,
    leveler: Option<AudioProcessing>,
    gain: f32,
    compressor: Option<Dynamics>,
    limiter: Limiter,
    latency: usize,
}

impl Chain {
    const SPLIT_DELAY: usize = 184;
    const NOISE_DELAY: usize = 288;
    const ECHO_DELAY: usize = 384;

    pub fn new(filters: &Filters) -> Self {
        let level = match filters.noise {
            Noise::Light => Some(NoiseSuppressionLevel::Low),
            Noise::Medium => Some(NoiseSuppressionLevel::Moderate),
            Noise::Strong | Noise::Voice => Some(NoiseSuppressionLevel::VeryHigh),
            Noise::Off => None,
        };
        let voice = (filters.low_cut || filters.echo || level.is_some()).then(|| {
            processor(Config {
                high_pass_filter: filters.low_cut.then(HighPassFilter::default),
                echo_canceller: filters.echo.then(EchoCanceller::default),
                noise_suppression: level.map(|level| NoiseSuppression { level, ..Default::default() }),
                ..Default::default()
            })
        });
        let leveler = filters.auto_gain.then(|| {
            let adaptive = AdaptiveDigital { initial_gain_db: 6.0, max_gain_db: 30.0, ..Default::default() };
            processor(Config { gain_controller2: Some(GainController2 { adaptive_digital: Some(adaptive), ..Default::default() }), ..Default::default() })
        });
        let denoise = (filters.noise == Noise::Voice).then(|| [DenoiseState::new(), DenoiseState::new()]);
        let gate = filters.gate.then(|| Gate::new(filters.gate_level));
        let latency = [
            (voice.is_some(), Self::SPLIT_DELAY),
            (level.is_some(), Self::NOISE_DELAY),
            (filters.echo, Self::ECHO_DELAY),
            (denoise.is_some(), BLOCK),
            (gate.is_some(), BLOCK),
        ]
        .iter()
        .filter_map(|(on, delay)| on.then_some(delay))
        .sum();
        Self {
            channels: filters.channels,
            voice,
            denoise,
            gate,
            leveler,
            gain: from_db(filters.gain),
            compressor: Dynamics::compressor(filters.compressor),
            limiter: Limiter::default(),
            latency,
        }
    }

    pub fn latency(&self) -> usize {
        self.latency
    }

    pub fn take_gate_level(&mut self) -> f32 {
        self.gate.as_mut().map_or(0.0, |g| std::mem::take(&mut g.peak))
    }

    pub fn process(&mut self, block: &mut Block, speakers: Option<&Block>) {
        for s in block.iter_mut() {
            *s = match self.channels {
                Channels::Stereo => *s,
                Channels::Mono => [(s[0] + s[1]) * 0.5; 2],
                Channels::Left => [s[0]; 2],
                Channels::Right => [s[1]; 2],
            };
        }
        if let Some(voice) = &mut self.voice {
            run(voice, block, speakers);
        }
        if let Some(models) = &mut self.denoise {
            for (channel, model) in models.iter_mut().enumerate() {
                let input: [f32; BLOCK] = std::array::from_fn(|i| block[i][channel] * 32768.0);
                let mut output = [0.0; BLOCK];
                model.process_frame(&mut output, &input);
                for (s, out) in block.iter_mut().zip(output) {
                    s[channel] = out / 32768.0;
                }
            }
        }
        if let Some(gate) = &mut self.gate {
            gate.process(block);
        }
        if let Some(leveler) = &mut self.leveler {
            run(leveler, block, None);
        }
        block.iter_mut().flatten().for_each(|s| *s *= self.gain);
        if let Some(compressor) = &mut self.compressor {
            compressor.process(block);
        }
        self.limiter.process(block);
    }
}

fn processor(config: Config) -> AudioProcessing {
    let stream = StreamConfig::new(RATE as u32, 2);
    let pipeline = Pipeline { maximum_internal_processing_rate: MaxProcessingRate::Rate48kHz, ..Default::default() };
    AudioProcessing::builder().config(Config { pipeline, ..config }).capture_config(stream).render_config(stream).build()
}

fn run(processor: &mut AudioProcessing, block: &mut Block, speakers: Option<&Block>) {
    let split = |block: &Block| -> [[f32; BLOCK]; 2] { [0, 1].map(|channel| std::array::from_fn(|i| block[i][channel])) };
    let (mut left, mut right) = ([0.0; BLOCK], [0.0; BLOCK]);
    if let Some(speakers) = speakers {
        let [l, r] = split(speakers);
        let _ = processor.process_render_f32(&[&l, &r], &mut [&mut left, &mut right]);
        let _ = processor.set_stream_delay_ms(0);
    }
    let [l, r] = split(block);
    if processor.process_capture_f32(&[&l, &r], &mut [&mut left, &mut right]).is_ok() {
        for (i, s) in block.iter_mut().enumerate() {
            *s = [left[i], right[i]];
        }
    }
}

fn from_db(db: f32) -> f32 {
    10.0f32.powf(db / 20.0)
}

fn to_db(level: f32) -> f32 {
    20.0 * level.max(1e-6).log10()
}

fn loudest(s: &[f32; 2]) -> f32 {
    s[0].abs().max(s[1].abs())
}

fn glide(ms: f32) -> f32 {
    1.0 - (-1.0 / (ms * RATE as f32 / 1000.0)).exp()
}

struct Gate {
    open_at: f32,
    close_at: f32,
    held: usize,
    gain: f32,
    peak: f32,
    ahead: VecDeque<[f32; 2]>,
}

impl Gate {
    const HOLD: usize = RATE as usize / 5;

    fn new(level: f32) -> Self {
        Self { open_at: from_db(level), close_at: from_db(level - 6.0), held: 0, gain: 0.0, peak: 0.0, ahead: vec![[0.0; 2]; BLOCK].into() }
    }

    fn process(&mut self, block: &mut Block) {
        let (attack, release) = (glide(2.0), glide(60.0));
        for s in block {
            let level = loudest(s);
            self.peak = self.peak.max(level);
            if level >= self.open_at || (self.held > 0 && level >= self.close_at) {
                self.held = Self::HOLD;
            } else {
                self.held = self.held.saturating_sub(1);
            }
            let (target, speed) = if self.held > 0 { (1.0, attack) } else { (0.0, release) };
            self.gain += (target - self.gain) * speed;
            self.ahead.push_back(*s);
            *s = self.ahead.pop_front().unwrap().map(|v| v * self.gain);
        }
    }
}

struct Dynamics {
    threshold: f32,
    slope: f32,
    makeup: f32,
    level: f32,
}

impl Dynamics {
    fn compressor(amount: Compressor) -> Option<Self> {
        let (threshold, ratio, makeup) = match amount {
            Compressor::Off => return None,
            Compressor::Light => (-18.0, 2.0, 3.0),
            Compressor::Medium => (-24.0, 3.0, 6.0),
            Compressor::Strong => (-30.0, 5.0, 10.0),
        };
        Some(Self { threshold, slope: 1.0 - 1.0 / ratio, makeup, level: 0.0 })
    }

    fn process(&mut self, block: &mut Block) {
        const KNEE: f32 = 6.0;
        let (attack, release) = (glide(4.0), glide(120.0));
        for s in block {
            let peak = loudest(s);
            self.level += (peak - self.level) * if peak > self.level { attack } else { release };
            let over = to_db(self.level) - self.threshold;
            let reduced = if over <= -KNEE / 2.0 {
                0.0
            } else if over < KNEE / 2.0 {
                self.slope * (over + KNEE / 2.0).powi(2) / (2.0 * KNEE)
            } else {
                self.slope * over
            };
            let gain = from_db(self.makeup - reduced);
            *s = s.map(|v| v * gain);
        }
    }
}

struct Limiter {
    gain: f32,
}

impl Default for Limiter {
    fn default() -> Self {
        Self { gain: 1.0 }
    }
}

impl Limiter {
    fn process(&mut self, block: &mut Block) {
        const CEILING: f32 = 0.89;
        let release = glide(80.0);
        for s in block {
            self.gain += (1.0 - self.gain) * release;
            self.gain = self.gain.min(CEILING / loudest(s).max(CEILING));
            *s = s.map(|v| v * self.gain);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn filter(filters: Filters, input: &[[f32; 2]], speakers: Option<&[[f32; 2]]>) -> (Vec<[f32; 2]>, usize) {
        let mut chain = Chain::new(&filters);
        let mut out = Vec::new();
        for (i, part) in input.chunks_exact(BLOCK).enumerate() {
            let mut block: Block = part.try_into().unwrap();
            let heard: Option<Block> = speakers.map(|s| s[i * BLOCK..(i + 1) * BLOCK].try_into().unwrap());
            chain.process(&mut block, heard.as_ref());
            out.extend(block);
        }
        (out, chain.latency())
    }

    fn noise(seed: u32, amount: f32, count: usize) -> Vec<[f32; 2]> {
        let mut state = seed;
        (0..count)
            .map(|_| {
                state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                [((state >> 8) as f32 / 8_388_608.0 - 1.0) * amount; 2]
            })
            .collect()
    }

    fn voice(count: usize, amount: f32) -> Vec<[f32; 2]> {
        (0..count)
            .map(|i| {
                let t = i as f32 / RATE as f32;
                let pitch = 140.0 + 25.0 * (t * 9.0).sin();
                let syllable = (t * 3.5 * std::f32::consts::TAU).sin().max(0.0).powf(0.5);
                let buzz: f32 = (1..18).map(|h| (t * pitch * h as f32 * std::f32::consts::TAU).sin() / h as f32).sum();
                [buzz * syllable * amount; 2]
            })
            .collect()
    }

    fn level(samples: &[[f32; 2]]) -> f32 {
        to_db((samples.iter().map(|s| s[0] * s[0]).sum::<f32>() / samples.len() as f32).sqrt())
    }

    fn delay_between(a: &[[f32; 2]], b: &[[f32; 2]]) -> usize {
        let from = a.len() / 2;
        let score = |lag: usize| (0..12_000).map(|i| a[from + i][0] * b[from + i + lag][0]).sum::<f32>();
        (0..2400).max_by(|&x, &y| score(x).total_cmp(&score(y))).unwrap()
    }

    #[test]
    fn reports_its_own_delay() {
        let input = voice(RATE as usize * 3, 0.2);
        let quiet = vec![[0.0; 2]; input.len()];
        let off = Filters::default;
        for filters in [
            Filters { low_cut: true, ..off() },
            Filters { noise: Noise::Light, ..off() },
            Filters { noise: Noise::Voice, ..off() },
            Filters { echo: true, ..off() },
            Filters { gate: true, ..off() },
            Filters { auto_gain: true, compressor: Compressor::Medium, ..off() },
            Filters { low_cut: true, echo: true, noise: Noise::Medium, gate: true, auto_gain: true, ..off() },
            Filters { echo: true, noise: Noise::Voice, ..off() },
        ] {
            let (out, latency) = filter(filters.clone(), &input, Some(&quiet));
            let measured = delay_between(&input, &out);
            assert!(measured.abs_diff(latency) < 48, "{filters:?}: measured {measured}, reported {latency}");
        }
    }

    #[test]
    fn removes_noise_and_keeps_the_voice() {
        let count = RATE as usize * 6;
        let speech = voice(count, 0.25);
        let hiss = noise(7, 0.03, count);
        let both: Vec<_> = speech.iter().zip(&hiss).map(|(a, b)| [a[0] + b[0]; 2]).collect();
        let settled = RATE as usize * 3..;
        for (kind, least) in [(Noise::Light, 4.0), (Noise::Medium, 8.0), (Noise::Strong, 14.0), (Noise::Voice, 15.0)] {
            let filters = Filters { noise: kind, ..Default::default() };
            let (quiet, _) = filter(filters.clone(), &hiss, None);
            let removed = level(&hiss[settled.clone()]) - level(&quiet[settled.clone()]);
            let (cleaned, _) = filter(filters, &both, None);
            let lost = level(&speech[settled.clone()]) - level(&cleaned[settled.clone()]);
            assert!(removed > least && lost.abs() < 6.0, "{kind:?}: noise down {removed:.1} db, voice down {lost:.1} db");
        }
    }

    #[test]
    fn voice_only_removes_key_clicks() {
        let hiss = noise(11, 0.25, RATE as usize * 6);
        let typing: Vec<_> = (0..hiss.len())
            .map(|i| {
                let since = i % 6000;
                let burst = |at: usize, ms: f32| if since >= at { (-((since - at) as f32) / (ms * 48.0)).exp() } else { 0.0 };
                hiss[i].map(|v| v * (burst(0, 3.0) + 0.5 * burst(3400, 2.0)))
            })
            .collect();
        let settled = RATE as usize * 2..;
        let removed = |kind| level(&typing[settled.clone()]) - level(&filter(Filters { noise: kind, ..Default::default() }, &typing, None).0[settled.clone()]);
        let (strong, voice) = (removed(Noise::Strong), removed(Noise::Voice));
        println!("typing: strong {strong:.1} db, voice only {voice:.1} db");
        assert!(voice > strong + 6.0);
    }

    #[test]
    fn removes_speakers_from_the_microphone() {
        let count = RATE as usize * 12;
        let music: Vec<_> = noise(3, 0.12, count).iter().enumerate().map(|(i, s)| [s[0] * (0.6 + 0.4 * (i as f32 / 9000.0).sin()), s[1] * (0.6 + 0.4 * (i as f32 / 7000.0).cos())]).collect();
        let own = voice(count, 0.15);
        for ms in [10, 60, 150, 250] {
            let delay = ms * 48;
            let echo: Vec<_> = (0..count)
                .map(|i| {
                    let at = |back: usize| i.checked_sub(delay + back).map_or(0.0, |j| (music[j][0] + music[j][1]) * 0.5);
                    [0.3 * at(0) + 0.2 * at(1) + 0.12 * at(310) + 0.06 * at(1200); 2]
                })
                .collect();
            let filters = Filters { echo: true, ..Default::default() };
            let settled = RATE as usize * 6..;
            let (alone, _) = filter(filters.clone(), &echo, Some(&music));
            let removed = level(&echo[settled.clone()]) - level(&alone[settled.clone()]);
            let talking: Vec<_> = echo.iter().zip(&own).map(|(a, b)| [a[0] + b[0]; 2]).collect();
            let (kept, _) = filter(filters, &talking, Some(&music));
            let lost = level(&own[settled.clone()]) - level(&kept[settled.clone()]);
            assert!(removed > 20.0 && lost.abs() < 10.0, "echo at {ms} ms: down {removed:.1} db, voice down {lost:.1} db");
        }
    }

    #[test]
    fn levels_and_limits() {
        let count = RATE as usize * 4;
        let ends = RATE as usize * 2..;
        let run = |filters: Filters, amount: f32| filter(filters, &noise(5, amount, count), None).0;
        let raw = |amount: f32| level(&noise(5, amount, count));

        let quiet = run(Filters { gate: true, gate_level: -40.0, ..Default::default() }, 0.002);
        assert!(level(&quiet[ends.clone()]) < -90.0);
        let open = run(Filters { gate: true, gate_level: -40.0, ..Default::default() }, 0.1);
        assert!((level(&open[ends.clone()]) - raw(0.1)).abs() < 0.5);

        let louder = run(Filters { gain: 6.0, ..Default::default() }, 0.05);
        assert!((level(&louder[ends.clone()]) - raw(0.05) - 6.0).abs() < 0.1);
        let clipped = run(Filters { gain: 30.0, ..Default::default() }, 0.5);
        assert!(clipped.iter().all(|s| s[0].abs() <= 0.8901));

        let range = |c: Compressor| {
            let of = |amount: f32| level(&run(Filters { compressor: c, ..Default::default() }, amount)[ends.clone()]);
            of(0.4) - of(0.04)
        };
        assert!(range(Compressor::Strong) < range(Compressor::Medium) && range(Compressor::Medium) < range(Compressor::Light) && range(Compressor::Light) < 18.0);
    }

    #[test]
    #[ignore]
    fn handles_real_speech() {
        let raw = std::fs::read(std::env::var("SAWTHAT_SPEECH").unwrap()).unwrap();
        let speech: Vec<[f32; 2]> = raw.chunks_exact(8).map(|b| [f32::from_le_bytes(b[..4].try_into().unwrap()), f32::from_le_bytes(b[4..].try_into().unwrap())]).collect();
        let count = speech.len() / BLOCK * BLOCK;
        let speech = &speech[..count];
        let half = count / 2;
        let spoken: Vec<bool> = speech.chunks(BLOCK).map(|b| level(b) > -35.0).collect();
        let part = |samples: &[[f32; 2]], latency: usize, talking: bool| {
            let picked: Vec<_> = (half / BLOCK..count / BLOCK - 4).filter(|&i| spoken[i] == talking && spoken[i - 3] == talking).flat_map(|i| samples[i * BLOCK + latency..(i + 1) * BLOCK + latency].to_vec()).collect();
            level(&picked)
        };
        let mix = |other: &[[f32; 2]]| -> Vec<[f32; 2]> { speech.iter().zip(other).map(|(a, b)| [a[0] + b[0], a[1] + b[1]]).collect() };

        let noisy = mix(&noise(9, 0.03, count));
        for kind in [Noise::Light, Noise::Medium, Noise::Strong, Noise::Voice] {
            let (out, delay) = filter(Filters { noise: kind, ..Default::default() }, &noisy, None);
            println!("{kind:?}: pauses {:.1} -> {:.1} db, speech {:.1} -> {:.1} db", part(&noisy, 0, false), part(&out, delay, false), part(speech, 0, true), part(&out, delay, true));
        }

        let game = noise(3, 0.12, count);
        let echo: Vec<_> = (0..count).map(|i| [i.checked_sub(60 * 48).map_or(0.0, |j| game[j][0] * 0.5); 2]).collect();
        let heard = mix(&echo);
        let (out, delay) = filter(Filters { echo: true, ..Default::default() }, &heard, Some(&game));
        println!("echo: pauses {:.1} -> {:.1} db, speech {:.1} -> {:.1} db", part(&heard, 0, false), part(&out, delay, false), part(speech, 0, true), part(&out, delay, true));

        let quiet: Vec<_> = speech.iter().map(|s| s.map(|v| v * 0.06)).collect();
        for amount in [&quiet[..], speech] {
            let (out, delay) = filter(Filters { auto_gain: true, ..Default::default() }, amount, None);
            println!("auto gain: speech {:.1} -> {:.1} db", part(amount, 0, true), part(&out, delay, true));
        }

        let started = std::time::Instant::now();
        let all = Filters { low_cut: true, echo: true, noise: Noise::Voice, gate: true, auto_gain: true, compressor: Compressor::Light, ..Default::default() };
        filter(all, speech, Some(&game));
        println!("everything on: {:.1}% of one core", started.elapsed().as_secs_f64() / (count as f64 / RATE as f64) * 100.0);
    }

    #[test]
    fn one_sided_microphones_fill_both_channels() {
        let input: Vec<_> = noise(2, 0.1, BLOCK).iter().map(|s| [s[0], 0.0]).collect();
        let (out, _) = filter(Filters { channels: Channels::Left, ..Default::default() }, &input, None);
        assert!(out.iter().zip(&input).all(|(o, i)| o[0] == i[0] && o[1] == i[0]));
        assert!(!Filters { offset: 50, ..Default::default() }.change_sound() && Filters { channels: Channels::Left, ..Default::default() }.change_sound());
    }
}
