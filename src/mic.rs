//! The microphone, as the 16 kHz mono the speech model wants. It is prepared once and listens only while you dictate:
//! preparing it takes up to 400 ms, which would cost the first word, and starting a prepared one about 10.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{ErrorKind, FromSample, Sample, SampleFormat, SizedSample};
use std::sync::{Arc, Mutex};

pub const RATE: u32 = 16_000;
/// Loudness is read in steps of 50 ms.
const STEP: usize = RATE as usize / 20;
/// A step this loud (0 = -60 dBFS, 1 = 0 dBFS) is speech, not room noise.
const VOICED: f32 = 0.12;

#[derive(Default)]
struct Shared {
    samples: Vec<i16>,
    error: Option<String>,
}

pub struct Mic {
    /// As `devices` lists it; empty = the one Windows uses.
    name: String,
    stream: Option<cpal::Stream>,
    shared: Arc<Mutex<Shared>>,
}

pub fn devices() -> Result<Vec<String>, String> {
    let found = cpal::default_host().input_devices().map_err(|e| e.to_string())?;
    Ok(found.map(|d| d.to_string()).collect())
}

impl Mic {
    pub fn new(name: &str) -> Mic {
        Mic { name: name.into(), stream: None, shared: Arc::default() }
    }

    /// Gets the microphone ready without listening.
    pub fn prepare(&mut self) -> Result<(), String> {
        let host = cpal::default_host();
        let device = if self.name.is_empty() {
            host.default_input_device().ok_or("no microphone found")?
        } else {
            let mut all = host.input_devices().map_err(|e| e.to_string())?;
            all.find(|d| d.to_string() == self.name).ok_or_else(|| format!("microphone not found: {}", self.name))?
        };
        let config = device.default_input_config().map_err(|e| e.to_string())?;
        self.shared = Arc::default();
        self.stream = Some(match config.sample_format() {
            SampleFormat::F32 => build::<f32>(&device, &config, &self.shared),
            SampleFormat::I16 => build::<i16>(&device, &config, &self.shared),
            SampleFormat::I32 => build::<i32>(&device, &config, &self.shared),
            other => return Err(format!("the microphone uses a format Snail cannot read: {other}")),
        }?);
        Ok(())
    }

    /// Listens. A microphone unplugged or lost since the last time is prepared again.
    pub fn start(&mut self) -> Result<(), String> {
        let lost = {
            let mut shared = self.shared.lock().unwrap();
            shared.samples.clear();
            shared.error.is_some()
        };
        if !lost && self.stream.as_ref().is_some_and(|s| s.play().is_ok()) {
            return Ok(());
        }
        self.prepare()?;
        self.stream.as_ref().map_or(Ok(()), |s| s.play()).map_err(|e| e.to_string())
    }

    /// Nothing at all has arrived, not even silence.
    pub fn is_empty(&self) -> bool {
        self.shared.lock().unwrap().samples.is_empty()
    }

    /// How loud each of the last `count` steps was, oldest first: a voice as it is heard, for whoever draws it.
    pub fn levels(&self, count: usize) -> Vec<f32> {
        let shared = self.shared.lock().unwrap();
        let whole = shared.samples.len() / STEP * STEP;
        let mut levels: Vec<f32> = shared.samples[whole.saturating_sub(count * STEP)..whole].chunks(STEP).map(loudness).collect();
        levels.resize(count, 0.0);
        levels
    }

    /// Stops listening and hands over what it heard. A device lost halfway still gives what came before.
    pub fn stop(&mut self) -> Result<Vec<i16>, String> {
        if self.stream.as_ref().is_some_and(|s| s.pause().is_err()) {
            self.stream = None;
        }
        let mut shared = self.shared.lock().unwrap();
        let samples = std::mem::take(&mut shared.samples);
        match &shared.error {
            Some(error) if samples.is_empty() => Err(error.clone()),
            _ => Ok(samples),
        }
    }
}

fn build<T>(device: &cpal::Device, config: &cpal::SupportedStreamConfig, shared: &Arc<Mutex<Shared>>) -> Result<cpal::Stream, String>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let channels = config.channels() as usize;
    let mut to_16k = Resampler::new(config.sample_rate());
    let (heard, failed) = (shared.clone(), shared.clone());
    device
        .build_input_stream(
            (*config).into(),
            move |data: &[T], _: &_| {
                let mut shared = heard.lock().unwrap();
                for frame in data.chunks_exact(channels) {
                    let mono = frame.iter().map(|&s| f32::from_sample(s)).sum::<f32>() / channels as f32;
                    to_16k.push(mono, &mut shared.samples);
                }
            },
            move |error| match error.kind() {
                // The stream goes on after these.
                ErrorKind::Xrun | ErrorKind::DeviceChanged | ErrorKind::RealtimeDenied => {}
                _ => failed.lock().unwrap().error = Some(error.to_string()),
            },
            None,
        )
        .map_err(|e| e.to_string())
}

/// ponytail: averages the samples that fall in each 16 kHz slot. Enough for speech; a windowed-sinc filter (rubato)
/// if a noisy microphone ever shows errors that a 16 kHz recording of it does not.
struct Resampler {
    from: u32,
    phase: u32,
    sum: f32,
    count: u32,
}

impl Resampler {
    fn new(from: u32) -> Self {
        Resampler { from, phase: 0, sum: 0.0, count: 0 }
    }

    fn push(&mut self, sample: f32, out: &mut Vec<i16>) {
        self.sum += sample;
        self.count += 1;
        self.phase += RATE;
        if self.phase < self.from {
            return;
        }
        let value = (self.sum / self.count as f32 * 32767.0).clamp(-32768.0, 32767.0) as i16;
        // A microphone slower than 16 kHz (a Bluetooth headset) fills more than one slot per sample.
        while self.phase >= self.from {
            self.phase -= self.from;
            out.push(value);
        }
        (self.sum, self.count) = (0.0, 0);
    }
}

#[derive(Debug, PartialEq)]
pub enum Heard {
    Speech,
    /// Room noise only: whisper would invent words out of it.
    Nothing,
    /// Not even noise. Windows is handing out zeros: muted at the source, or its audio service is stuck after sleep.
    DeadMicrophone,
}

pub fn heard(samples: &[i16]) -> Heard {
    if samples.iter().all(|s| (-1..=1).contains(s)) {
        return Heard::DeadMicrophone;
    }
    // At least 200 ms of voice.
    let voiced = samples.chunks_exact(STEP).filter(|step| loudness(step) >= VOICED).count();
    if voiced >= 4 { Heard::Speech } else { Heard::Nothing }
}

/// 0 (-60 dBFS or less) to 1 (0 dBFS).
pub fn loudness(samples: &[i16]) -> f32 {
    let mean = samples.iter().map(|&s| (s as f32).powi(2)).sum::<f32>() / samples.len().max(1) as f32;
    ((20.0 * (mean.sqrt() / 32768.0).log10() + 60.0) / 60.0).clamp(0.0, 1.0)
}

pub fn millis(samples: &[i16]) -> u64 {
    samples.len() as u64 * 1000 / RATE as u64
}

pub fn wav(samples: &[i16]) -> Vec<u8> {
    let size = samples.len() as u32 * 2;
    let mut out = Vec::with_capacity(44 + size as usize);
    out.extend(b"RIFF");
    out.extend((36 + size).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16u32.to_le_bytes());
    out.extend(1u16.to_le_bytes()); // PCM
    out.extend(1u16.to_le_bytes()); // mono
    out.extend(RATE.to_le_bytes());
    out.extend((RATE * 2).to_le_bytes());
    out.extend(2u16.to_le_bytes());
    out.extend(16u16.to_le_bytes());
    out.extend(b"data");
    out.extend(size.to_le_bytes());
    out.extend(samples.iter().flat_map(|s| s.to_le_bytes()));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(rate: u32, seconds: f32, volume: f32) -> Vec<f32> {
        (0..(rate as f32 * seconds) as u32).map(|i| (i as f32 * 440.0 * std::f32::consts::TAU / rate as f32).sin() * volume).collect()
    }

    fn at_16k(rate: u32, sound: &[f32]) -> Vec<i16> {
        let (mut resampler, mut out) = (Resampler::new(rate), Vec::new());
        sound.iter().for_each(|&s| resampler.push(s, &mut out));
        out
    }

    #[test]
    fn any_microphone_becomes_16_khz_at_the_same_volume() {
        for rate in [8_000, 16_000, 44_100, 48_000, 96_000] {
            let out = at_16k(rate, &tone(rate, 1.0, 0.5));
            assert!((out.len() as i32 - 16_000).abs() <= 2, "{rate}: {}", out.len());
            // A 440 Hz tone crosses zero 880 times a second: same pitch, so same speed.
            let crossings = out.windows(2).filter(|w| (w[0] < 0) != (w[1] < 0)).count();
            assert!((878..=882).contains(&crossings), "{rate}: {crossings}");
            assert!((loudness(&out) - 0.85).abs() < 0.01, "{rate}: {}", loudness(&out));
        }
    }

    #[test]
    fn tells_speech_from_noise_from_a_dead_microphone() {
        assert_eq!(heard(&at_16k(16_000, &tone(16_000, 1.0, 0.1))), Heard::Speech);
        assert_eq!(heard(&at_16k(16_000, &tone(16_000, 0.15, 0.1))), Heard::Nothing);
        assert_eq!(heard(&at_16k(16_000, &tone(16_000, 1.0, 0.001))), Heard::Nothing);
        assert_eq!(heard(&vec![0; 16_000]), Heard::DeadMicrophone);
        assert_eq!(heard(&[]), Heard::DeadMicrophone);
    }

    /// Needs a microphone. `cargo test -- --ignored`
    #[test]
    #[ignore]
    fn hears_nothing_between_dictations() {
        let wait = |ms| std::thread::sleep(std::time::Duration::from_millis(ms));
        let mut mic = Mic::new("");
        mic.prepare().unwrap();
        wait(500);
        assert!(mic.is_empty(), "prepared, not listening");
        for _ in 0..2 {
            mic.start().unwrap();
            wait(500);
            let heard = mic.stop().unwrap().len();
            assert!((6_400..=9_600).contains(&heard), "half a second: {heard}");
            wait(500);
            assert!(mic.is_empty(), "stopped");
        }
    }
}
