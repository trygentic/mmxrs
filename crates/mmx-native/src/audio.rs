//! cpal output: a shared stereo ring the callback drains. The game renders at
//! the device rate (`Game::set_audio_rate`), so there is no resampler here.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

pub type Ring = Arc<Mutex<VecDeque<(f32, f32)>>>;

/// What the device callback last did: when, and how many frames it took
/// (they play over the next `frames / rate` seconds). Lets [`Audio::depth_now`]
/// estimate the unplayed audio between callbacks instead of seeing the ring
/// drop by a whole buffer at once (12 ms at 512 frames / 44.1 kHz), which
/// made the step clock jitter by that much (docs/native.md "Frame pacing").
#[derive(Clone, Copy)]
pub struct Callback {
    pub at: Instant,
    pub frames: usize,
}

pub struct Audio {
    pub ring: Ring,
    pub rate: u32,
    /// Samples pushed / dropped at the cap (`MMX_AUDIO_STATS=1` prints them).
    pub pushed: std::cell::Cell<u64>,
    pub dropped: std::cell::Cell<u64>,
    /// Frames the callback had to fill with silence (`MMX_AUDIO_STATS=1`).
    pub underruns: Arc<AtomicU64>,
    callback: Arc<Mutex<Callback>>,
    _stream: cpal::Stream,
}

impl Audio {
    /// Default output device, default config. `None` if there isn't one.
    pub fn open() -> Option<Audio> {
        let dev = cpal::default_host().default_output_device()?;
        let cfg = dev.default_output_config().ok()?;
        let ring: Ring = Arc::default();
        let underruns = Arc::new(AtomicU64::new(0));
        let callback = Arc::new(Mutex::new(Callback { at: Instant::now(), frames: 0 }));
        let fmt = cfg.sample_format();
        let cfg: cpal::StreamConfig = cfg.into();
        let shared = (ring.clone(), underruns.clone(), callback.clone());
        let stream = match fmt {
            SampleFormat::F32 => build::<f32>(&dev, &cfg, shared),
            SampleFormat::I16 => build::<i16>(&dev, &cfg, shared),
            SampleFormat::U16 => build::<u16>(&dev, &cfg, shared),
            other => {
                eprintln!("audio: unsupported sample format {other:?}");
                return None;
            }
        }
        .map_err(|e| eprintln!("audio: {e}"))
        .ok()?;
        stream.play().map_err(|e| eprintln!("audio: {e}")).ok()?;
        Some(Audio {
            ring,
            rate: cfg.sample_rate.0,
            pushed: Default::default(),
            dropped: Default::default(),
            underruns,
            callback,
            _stream: stream,
        })
    }

    /// Frames queued in the ring (drops by a device buffer per callback).
    pub fn depth(&self) -> usize {
        self.ring.lock().unwrap().len()
    }

    /// Unplayed frames right now, estimated: the ring, plus the device's
    /// last buffer, minus what has played since that callback. Continuous,
    /// so a step clock on it keeps time to the wake-up granularity.
    pub fn depth_now(&self) -> usize {
        let cb = *self.callback.lock().unwrap();
        let played = (cb.at.elapsed().as_secs_f64() * f64::from(self.rate)) as usize;
        (self.depth() + cb.frames).saturating_sub(played)
    }

    pub fn push(&self, s: &[(f32, f32)]) {
        let mut r = self.ring.lock().unwrap();
        r.extend(s);
        self.pushed.set(self.pushed.get() + s.len() as u64);
        // ponytail: hard cap at 200 ms instead of a drift controller.
        let cap = self.rate as usize / 5;
        if r.len() > cap {
            let n = r.len() - cap;
            r.drain(..n);
            self.dropped.set(self.dropped.get() + n as u64);
        }
    }
}

fn build<T: SizedSample + FromSample<f32>>(
    dev: &cpal::Device,
    cfg: &cpal::StreamConfig,
    (ring, underruns, callback): (Ring, Arc<AtomicU64>, Arc<Mutex<Callback>>),
) -> Result<cpal::Stream, cpal::BuildStreamError> {
    let ch = usize::from(cfg.channels).max(1);
    dev.build_output_stream(
        cfg,
        move |out: &mut [T], _| {
            let mut r = ring.lock().unwrap();
            *callback.lock().unwrap() = Callback { at: Instant::now(), frames: out.len() / ch };
            let mut silent = 0u64;
            for frame in out.chunks_mut(ch) {
                // underrun: silence (ponytail: no last-sample hold)
                let (l, rr) = r.pop_front().unwrap_or_else(|| { silent += 1; (0.0, 0.0) });
                if ch == 1 {
                    frame[0] = T::from_sample((l + rr) * 0.5);
                } else {
                    frame[0] = T::from_sample(l);
                    frame[1] = T::from_sample(rr);
                    for x in &mut frame[2..] {
                        *x = T::from_sample(0.0);
                    }
                }
            }
            if silent > 0 {
                underruns.fetch_add(silent, Ordering::Relaxed);
            }
        },
        |e| eprintln!("audio stream: {e}"),
        None,
    )
}
