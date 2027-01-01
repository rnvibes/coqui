//! What you say into the microphone, as text in a chat's box: the record button. It is heard by the speech model of
//! `transcribe.rs`, a phrase at each pause, so the words come while you talk. The sound is only ever in memory.
//!
//! The page asks for each phrase (`dictation_next`) and is never told one. That keeps them in order, and a page that has
//! gone stops asking, which turns the microphone off.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::ErrorKind;
use serde::Serialize;
use teke::TranscribeOptions;

use crate::transcribe;

/// How long `dictation_next` waits for a phrase before it says there is none yet.
const ANSWER_WITHIN: Duration = Duration::from_millis(500);
/// A page that has not asked for this long is gone.
const GONE_AFTER: Duration = Duration::from_secs(10);

// ---- where a phrase ends ----

const FRAMES_A_SECOND: usize = 50;
/// The quiet that ends a phrase, and the speech there must be before it: in frames.
const PAUSE: usize = 45;
const SPOKEN: usize = 10;
/// Kept of the quiet before the first word, whose start may be soft.
const LEAD: usize = 15;
/// A phrase without a pause is cut here, at the quietest place of its last `LOOK_BACK`.
const LONGEST: usize = 30 * FRAMES_A_SECOND;
const LOOK_BACK: usize = 10 * FRAMES_A_SECOND;
/// The room's own noise is judged by this much of what was last heard.
const ROOM: usize = 10 * FRAMES_A_SECOND;

/// The sound not transcribed yet, cut into phrases at the pauses. Speech is what is well above the room's own noise.
struct Phrases {
    frame: usize,
    pending: Vec<f32>,
    /// The loudness (dBFS) of each whole frame of `pending`.
    levels: Vec<f32>,
    recent: VecDeque<f32>,
    /// A phrase was given already, so the room's noise is known.
    given: bool,
}

impl Phrases {
    fn new(rate: u32) -> Phrases {
        Phrases { frame: (rate as usize / FRAMES_A_SECOND).max(1), pending: vec![], levels: vec![], recent: VecDeque::new(), given: false }
    }

    fn push(&mut self, samples: &[f32]) {
        self.pending.extend_from_slice(samples);
        while (self.levels.len() + 1) * self.frame <= self.pending.len() {
            let from = self.levels.len() * self.frame;
            let frame = &self.pending[from..from + self.frame];
            let power = frame.iter().map(|s| s * s).sum::<f32>() / self.frame as f32;
            let level = 10.0 * power.max(1e-10).log10();
            self.levels.push(level);
            self.recent.push_back(level);
            if self.recent.len() > ROOM {
                self.recent.pop_front();
            }
        }
    }

    /// The room's own noise: what a fifth of the last seconds is quieter than, people pausing that often.
    fn floor(&self) -> f32 {
        let mut levels: Vec<f32> = self.recent.iter().copied().collect();
        levels.sort_by(f32::total_cmp);
        levels.get(levels.len() / 5).copied().unwrap_or(-70.0).clamp(-70.0, -35.0)
    }

    /// The next phrase that has ended, if one has.
    fn next(&mut self) -> Option<Vec<f32>> {
        let floor = self.floor();
        let (mut first, mut spoken, mut quiet) = (None, 0, 0);
        for i in 0..self.levels.len() {
            let level = self.levels[i];
            if level > floor + 10.0 {
                first.get_or_insert(i);
                spoken += 1;
            }
            quiet = if level > floor + 6.0 { 0 } else { quiet + 1 };
            if spoken >= SPOKEN && quiet >= PAUSE {
                return Some(self.take(first, i + 1 - PAUSE / 2));
            }
            if i + 1 == LONGEST {
                if spoken == 0 {
                    self.take(None, LONGEST - LEAD); // nothing was said
                    return None;
                }
                let calm = |at: usize| self.levels[at..at + 10].iter().sum::<f32>();
                let at = (LONGEST - LOOK_BACK..LONGEST - 10).min_by(|a, b| calm(*a).total_cmp(&calm(*b))).unwrap_or(LONGEST - 10);
                return Some(self.take(first, at + 5));
            }
        }
        None
    }

    /// What is left when the button is pressed again: none when it is only the quiet after the last phrase.
    fn rest(&mut self) -> Option<Vec<f32>> {
        let floor = self.floor();
        let loud = |level: &f32| *level > floor + 10.0;
        if self.pending.is_empty() || (self.given && self.levels.iter().filter(|l| loud(l)).count() < SPOKEN / 2) {
            return None;
        }
        // before any phrase the floor is a guess: it may be the speech itself, so nothing is cut from the start
        let first = if self.given { self.levels.iter().position(|l| loud(l)) } else { Some(0) };
        self.levels.clear();
        let from = first.unwrap_or(0).saturating_sub(LEAD) * self.frame;
        Some(std::mem::take(&mut self.pending).split_off(from))
    }

    /// The frames up to `end`, without the quiet before `first`.
    fn take(&mut self, first: Option<usize>, end: usize) -> Vec<f32> {
        self.given |= first.is_some();
        self.levels.drain(..end);
        let mut cut: Vec<f32> = self.pending.drain(..end * self.frame).collect();
        cut.split_off(first.unwrap_or(0).saturating_sub(LEAD) * self.frame)
    }
}

/// `samples` at the rate the model hears: a windowed sinc, which leaves out what the new rate cannot hold.
fn resampled(samples: &[f32], from: u32, to: u32) -> Vec<f32> {
    if from == to || samples.is_empty() {
        return samples.to_vec();
    }
    let gcd = {
        let (mut a, mut b) = (from, to);
        while b != 0 {
            (a, b) = (b, a % b);
        }
        a
    };
    let (step, phases) = ((from / gcd) as usize, (to / gcd) as usize);
    let cutoff = (to as f64 / from as f64).min(1.0);
    let half = (16.0 / cutoff).ceil() as isize;
    let filters: Vec<Vec<f32>> = (0..phases)
        .map(|p| {
            let taps: Vec<f64> = (-half..=half)
                .map(|k| {
                    let x = k as f64 - p as f64 / phases as f64;
                    let sinc = if x.abs() < 1e-9 { 1.0 } else { (std::f64::consts::PI * x * cutoff).sin() / (std::f64::consts::PI * x * cutoff) };
                    let window = (std::f64::consts::FRAC_PI_2 * (x / (half + 1) as f64)).cos();
                    sinc * window * window
                })
                .collect();
            let sum: f64 = taps.iter().sum();
            taps.iter().map(|t| (t / sum) as f32).collect()
        })
        .collect();
    (0..samples.len() * phases / step)
        .map(|n| {
            let (at, phase) = ((n * step / phases) as isize, n * step % phases);
            let taps = filters[phase].iter().enumerate();
            taps.map(|(i, t)| samples.get((at + i as isize - half) as usize).map_or(0.0, |s| s * t)).sum()
        })
        .collect()
}

// ---- a dictation ----

/// What the page is given when it asks.
#[derive(Serialize, Default, Debug)]
pub struct Heard {
    /// Rana, all on one line; blank when nothing was said since the last.
    text: String,
    /// There is no more to come.
    done: bool,
    /// Some of it was not understood, and is left out.
    missed: bool,
}

struct Progress {
    text: Vec<String>,
    missed: bool,
    ended: Option<Result<(), String>>,
    asked: Instant,
}

struct Dictation {
    id: String,
    /// The button was pressed again: the microphone is turned off, and the rest transcribed.
    stop: AtomicBool,
    /// Nobody wants it any more.
    cancel: Arc<AtomicBool>,
    progress: Mutex<Progress>,
    changed: Condvar,
}

/// One at a time: there is one microphone, and one you.
static CURRENT: Mutex<Option<Arc<Dictation>>> = Mutex::new(None);

fn locked<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|poison| poison.into_inner())
}

impl Dictation {
    fn new() -> Arc<Dictation> {
        Arc::new(Dictation {
            id: uuid::Uuid::new_v4().to_string(),
            stop: AtomicBool::new(false),
            cancel: Arc::new(AtomicBool::new(false)),
            progress: Mutex::new(Progress { text: vec![], missed: false, ended: None, asked: Instant::now() }),
            changed: Condvar::new(),
        })
    }

    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    fn end(&self, how: Result<(), String>) {
        locked(&self.progress).ended.get_or_insert(how);
        self.changed.notify_all();
    }

    /// What was heard since the last time, waiting a little for something.
    fn next(&self) -> Result<Heard, String> {
        let mut p = locked(&self.progress);
        p.asked = Instant::now();
        (p, _) = self
            .changed
            .wait_timeout_while(p, ANSWER_WITHIN, |p| p.text.is_empty() && !p.missed && p.ended.is_none())
            .unwrap_or_else(|poison| poison.into_inner());
        p.asked = Instant::now();
        let text = std::mem::take(&mut p.text).join(" ");
        let missed = std::mem::take(&mut p.missed);
        match &p.ended {
            // the words before what went wrong are given first
            Some(Err(e)) if text.is_empty() && !missed => Err(e.clone()),
            ended => Ok(Heard { text, missed, done: matches!(ended, Some(Ok(()))) }),
        }
    }

    /// Listen until stopped. `sound` is mono, at `rate`; `hush` turns the microphone off; `hear` is the model.
    fn listen(&self, sound: Receiver<Result<Vec<f32>, String>>, rate: u32, hush: impl FnOnce(), mut hear: impl FnMut(&[f32]) -> Result<(String, bool), String>) -> Result<(), String> {
        let mut phrases = Phrases::new(rate);
        let mut understand = |phrase: Vec<f32>| -> Result<(), String> {
            let (text, missed) = hear(&phrase)?;
            let mut p = locked(&self.progress);
            p.missed |= missed;
            if !text.is_empty() {
                p.text.push(text);
            }
            drop(p);
            self.changed.notify_all();
            Ok(())
        };
        let mut broken = None;
        while !self.stop.load(Ordering::Relaxed) {
            if self.cancelled() || locked(&self.progress).asked.elapsed() > GONE_AFTER {
                return Ok(());
            }
            let first = match sound.recv_timeout(Duration::from_millis(50)) {
                Ok(first) => first,
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => break,
            };
            for part in std::iter::once(first).chain(sound.try_iter()) {
                match part {
                    Ok(samples) => phrases.push(&samples),
                    Err(e) => broken = Some(e),
                }
            }
            if broken.is_some() {
                break;
            }
            while let Some(phrase) = phrases.next().filter(|_| !self.cancelled()) {
                understand(phrase)?;
            }
        }
        hush();
        for samples in sound.try_iter().flatten() {
            phrases.push(&samples);
        }
        while let Some(phrase) = phrases.next().filter(|_| !self.cancelled()) {
            understand(phrase)?;
        }
        if let Some(phrase) = phrases.rest().filter(|_| !self.cancelled()) {
            understand(phrase)?;
        }
        broken.map_or(Ok(()), Err)
    }
}

/// The microphone, on. Its sound comes as mono until the stream is dropped.
fn microphone() -> Result<(cpal::Stream, Receiver<Result<Vec<f32>, String>>, u32), String> {
    let wrong = |e: cpal::Error| format!("the microphone can't be used: {e}");
    let device = cpal::default_host().default_input_device().ok_or("there is no microphone")?;
    let config: cpal::StreamConfig = device.default_input_config().map_err(wrong)?.into();
    let (channels, rate) = (config.channels.max(1) as usize, config.sample_rate);
    let (tell, sound) = mpsc::channel();
    let failed = tell.clone();
    let stream = device
        .build_input_stream(
            config,
            move |data: &[f32], _: &_| {
                let mono = data.chunks_exact(channels).map(|c| c.iter().sum::<f32>() / channels as f32).collect();
                let _ = tell.send(Ok(mono));
            },
            move |e: cpal::Error| {
                // these are said of a stream that goes on
                if !matches!(e.kind(), ErrorKind::DeviceChanged | ErrorKind::Xrun | ErrorKind::RealtimeDenied) {
                    let _ = failed.send(Err(format!("the microphone stopped: {e}")));
                }
            },
            None,
        )
        .map_err(wrong)?;
    stream.play().map_err(wrong)?;
    Ok((stream, sound, rate))
}

/// Whether macOS lets Coqui listen, asking you the first time. Without it a microphone gives only silence.
#[cfg(target_os = "macos")]
fn allowed() -> bool {
    use objc2::runtime::Bool;
    use objc2::{class, msg_send};
    use objc2_foundation::NSString;
    #[link(name = "AVFoundation", kind = "framework")]
    extern "C" {
        static AVMediaTypeAudio: &'static NSString;
    }
    const NOT_ASKED: isize = 0;
    const ALLOWED: isize = 3;
    // SAFETY: both are class methods of AVCaptureDevice that may be called from any thread, with the types Apple gives them
    unsafe {
        let status: isize = msg_send![class!(AVCaptureDevice), authorizationStatusForMediaType: AVMediaTypeAudio];
        if status != NOT_ASKED {
            return status == ALLOWED;
        }
        let (tell, answer) = mpsc::channel();
        let block = block2::RcBlock::new(move |yes: Bool| {
            let _ = tell.send(yes.as_bool());
        });
        let _: () = msg_send![class!(AVCaptureDevice), requestAccessForMediaType: AVMediaTypeAudio, completionHandler: &*block];
        answer.recv().unwrap_or(false)
    }
}

#[cfg(not(target_os = "macos"))]
fn allowed() -> bool {
    true
}

fn start() -> Result<String, String> {
    transcribe::installed()?;
    if !allowed() {
        return Err("Coqui may not use the microphone. Allow it in System Settings, under Privacy & Security, Microphone.".into());
    }
    let dictation = Dictation::new();
    if let Some(before) = locked(&CURRENT).replace(dictation.clone()) {
        before.cancel.store(true, Ordering::Relaxed);
    }
    let id = dictation.id.clone();
    let (tell, on) = mpsc::channel();
    // a thread of its own: the microphone's stream stays on the one that opened it
    std::thread::spawn(move || {
        let (stream, sound, rate) = match microphone() {
            Ok(it) => it,
            Err(e) => return drop(tell.send(Err(e))),
        };
        let _ = tell.send(Ok(()));
        // loaded while you talk: what is said meanwhile waits
        let how = transcribe::ear().and_then(|ear| {
            let options = TranscribeOptions { cancel: Some(dictation.cancel.clone()), ..Default::default() };
            let hear = |phrase: &[f32]| {
                let heard = ear.transcribe(&resampled(phrase, rate, ear.sample_rate()), &options, |_| {}).map_err(|e| e.to_string())?;
                transcribe::as_line(&heard.segments)
            };
            dictation.listen(sound, rate, move || drop(stream), hear)
        });
        dictation.end(how);
    });
    on.recv().map_err(|_| "the microphone did not start")??;
    Ok(id)
}

fn current(id: &str) -> Option<Arc<Dictation>> {
    locked(&CURRENT).clone().filter(|d| d.id == id)
}

/// The vault closed: nobody is there to read what is said.
pub fn forget() {
    if let Some(d) = locked(&CURRENT).take() {
        d.cancel.store(true, Ordering::Relaxed);
        d.end(Ok(()));
    }
}

async fn apart<T: Send + 'static>(work: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(work).await.map_err(|e| format!("the dictation failed: {e}"))?
}

/// Turn the microphone on. Gives the dictation's id when it listens.
#[tauri::command]
pub async fn dictation_start() -> Result<String, String> {
    apart(start).await
}

/// What was said since this was last asked. To be asked again until it is done.
#[tauri::command]
pub async fn dictation_next(id: String) -> Result<Heard, String> {
    apart(move || current(&id).map_or(Ok(Heard { done: true, ..Default::default() }), |d| d.next())).await
}

/// Turn the microphone off. What was said before is still to come.
#[tauri::command]
pub fn dictation_stop(id: String) {
    if let Some(d) = current(&id) {
        d.stop.store(true, Ordering::Relaxed);
    }
}

/// Turn the microphone off, and forget what was said.
#[tauri::command]
pub fn dictation_cancel(id: String) {
    if current(&id).is_some() {
        forget();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 16_000;

    fn sound(seconds: f32, loud: f32) -> Vec<f32> {
        (0..(seconds * RATE as f32) as usize).map(|i| loud * (i as f32 * 0.17).sin()).collect()
    }
    fn seconds(samples: &[f32]) -> f32 {
        samples.len() as f32 / RATE as f32
    }
    fn phrases(parts: &[(f32, f32)]) -> Phrases {
        let mut p = Phrases::new(RATE);
        for (long, loud) in parts {
            for chunk in sound(*long, *loud).chunks(512) {
                p.push(chunk);
            }
        }
        p
    }

    #[test]
    fn a_pause_ends_a_phrase_and_a_breath_does_not() {
        let mut p = phrases(&[(2.0, 0.001), (1.0, 0.2), (0.4, 0.001), (1.0, 0.2), (1.5, 0.001), (1.0, 0.2)]);
        let first = p.next().unwrap();
        assert!((2.9..3.5).contains(&seconds(&first)), "{}", seconds(&first));
        assert!(p.next().is_none(), "the second is not over");
        assert!((1.0..1.6).contains(&seconds(&p.rest().unwrap())));
        assert!(p.rest().is_none());
    }

    #[test]
    fn the_quiet_after_the_last_phrase_is_not_heard_again() {
        let mut p = phrases(&[(1.0, 0.001), (1.0, 0.2), (3.0, 0.001)]);
        assert!(p.next().is_some());
        assert!(p.next().is_none() && p.rest().is_none());
    }

    #[test]
    fn a_word_said_at_once_is_heard() {
        let mut p = phrases(&[(0.5, 0.02)]);
        assert!(p.next().is_none());
        assert_eq!(seconds(&p.rest().unwrap()), 0.5);
    }

    #[test]
    fn speech_without_a_pause_is_cut_and_none_of_it_lost() {
        let mut p = phrases(&[(2.0, 0.001), (24.0, 0.2), (0.3, 0.001), (20.0, 0.2)]);
        let (first, rest) = (p.next().unwrap(), p.rest().unwrap());
        assert!((24.3..24.7).contains(&seconds(&first)), "{}", seconds(&first));
        assert!((20.0..20.4).contains(&seconds(&rest)), "{}", seconds(&rest));
    }

    #[test]
    fn a_long_silence_is_let_go() {
        let mut p = phrases(&[(70.0, 0.001)]);
        assert!(p.next().is_none() && p.next().is_none());
        assert!(seconds(&p.pending) < 31.0);
    }

    #[test]
    fn resampling_keeps_a_voice_and_drops_what_would_fold() {
        let tone = |hz: f32, rate: u32| (0..rate).map(|i| (std::f32::consts::TAU * hz * i as f32 / rate as f32).sin()).collect::<Vec<_>>();
        for rate in [48_000, 44_100, 24_000, 8_000] {
            let out = resampled(&tone(440.0, rate), rate, RATE);
            assert_eq!(out.len(), RATE as usize);
            let want = tone(440.0, RATE);
            let off = (200..out.len() - 200).map(|i| (out[i] - want[i]).abs()).fold(0.0, f32::max);
            assert!(off < 0.02, "{rate}: {off}");
        }
        let out = resampled(&tone(12_000.0, 48_000), 48_000, RATE);
        assert!(out[200..out.len() - 200].iter().all(|s| s.abs() < 0.02));
    }

    fn all(d: &Dictation) -> (Vec<String>, Result<(), String>) {
        let mut text = vec![];
        loop {
            match d.next() {
                Ok(h) => {
                    text.extend(Some(h.text).filter(|t| !t.is_empty()));
                    if h.done {
                        return (text, Ok(()));
                    }
                }
                Err(e) => return (text, Err(e)),
            }
        }
    }

    #[test]
    fn what_is_said_comes_in_order_and_what_was_said_before_a_failure_is_kept() {
        for broken in [false, true] {
            let d = Dictation::new();
            let (tell, rx) = mpsc::channel();
            for (long, loud) in [(1.0, 0.001), (1.0, 0.2), (1.5, 0.001), (1.0, 0.2)] {
                tell.send(Ok(sound(long, loud))).unwrap();
            }
            if broken {
                tell.send(Err("unplugged".to_string())).unwrap();
            }
            drop(tell);
            let worker = d.clone();
            std::thread::spawn(move || {
                let (mut n, mut hushed) = (0, false);
                let how = worker.listen(rx, RATE, || hushed = true, |_| {
                    n += 1;
                    Ok((format!("phrase {n}"), false))
                });
                assert!(hushed);
                worker.end(how);
            });
            let (text, how) = all(&d);
            assert_eq!(text.join(" "), "phrase 1 phrase 2");
            assert_eq!(how, if broken { Err("unplugged".into()) } else { Ok(()) });
        }
    }

    #[test]
    fn the_microphone_goes_off_when_cancelled_or_when_the_page_is_gone() {
        for gone in [false, true] {
            let d = Dictation::new();
            let (_tell, rx) = mpsc::channel();
            match gone {
                true => locked(&d.progress).asked = Instant::now().checked_sub(GONE_AFTER * 2).unwrap(),
                false => d.cancel.store(true, Ordering::Relaxed),
            }
            let heard = d.listen(rx, RATE, || (), |_| panic!("nothing is transcribed"));
            assert_eq!(heard, Ok(()));
        }
    }

    /// With the real model: `COQUI_TEST_RECORDING=speech.wav cargo test --  --ignored a_real_voice` (16 kHz mono, 16 bit).
    #[test]
    #[ignore]
    fn a_real_voice_is_dictated() {
        let bytes = std::fs::read(std::env::var("COQUI_TEST_RECORDING").unwrap()).unwrap();
        let data = bytes.windows(4).position(|w| w == b"data").unwrap() + 8;
        let voice: Vec<f32> = bytes[data..].chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0).collect();
        let said = resampled(&voice, RATE, 48_000);
        let d = Dictation::new();
        let (tell, rx) = mpsc::channel();
        for chunk in said.chunks(512) {
            tell.send(Ok(chunk.to_vec())).unwrap();
        }
        drop(tell);
        let worker = d.clone();
        std::thread::spawn(move || {
            let how = transcribe::ear().and_then(|ear| {
                worker.listen(rx, 48_000, || (), |p| {
                    let heard = ear.transcribe(&resampled(p, 48_000, ear.sample_rate()), &TranscribeOptions::default(), |_| {}).map_err(|e| e.to_string())?;
                    transcribe::as_line(&heard.segments)
                })
            });
            worker.end(how);
        });
        let (text, how) = all(&d);
        println!("{text:#?}");
        assert_eq!(how, Ok(()));
        assert!(!text.is_empty());
    }
}
