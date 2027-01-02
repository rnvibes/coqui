//! What you say into the microphone, as text in a chat's box: the record button. It is heard by the speech model of
//! `transcribe.rs`. A phrase ends at a pause, and until then it is heard again and again from its start, so the words are
//! there as they are said: a draft, for the page to draw and not to keep. The sound is only ever in memory.
//!
//! That takes a fast machine. So the first time, the model is timed (the canary, `Pace`): one that is slower than this was
//! made for is said to be, and one that is much slower gives the words at each pause and not before.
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

use crate::transcribe::{self, Line};

/// How long `dictation_next` waits for a phrase before it says there is none yet.
const ANSWER_WITHIN: Duration = Duration::from_millis(500);
/// A page that has not asked for this long is gone.
const GONE_AFTER: Duration = Duration::from_secs(10);

// ---- where a phrase ends ----

const FRAMES_A_SECOND: usize = 50;
/// The quiet that ends a phrase, and the speech there must be before it: in frames.
const PAUSE: usize = 45;
const SPOKEN: usize = 10;
/// The speech there must be before a phrase is heard ahead of its end: less is mostly guessed wrong.
const AUDIBLE: usize = 40;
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

    /// The phrase being said, once there is enough of it to hear, and how many frames of speech are in it.
    fn so_far(&self) -> Option<(usize, &[f32])> {
        // before any phrase the floor is a guess, and may be the speech itself: what is plainly a voice is one
        let over = if self.given { self.floor() + 10.0 } else { (self.floor() + 10.0).min(-40.0) };
        let loud = |level: &f32| *level > over;
        let spoken = self.levels.iter().filter(|l| loud(l)).count();
        let first = self.levels.iter().position(|l| loud(l))?;
        (spoken >= AUDIBLE).then(|| (spoken, &self.pending[first.saturating_sub(LEAD) * self.frame..]))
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

/// The sound at the rate the model hears, as it comes: a windowed sinc, which leaves out what that rate cannot hold.
struct Resampler {
    step: usize,
    /// One for each place an output sample can have between two input samples. Empty when the rates are the same.
    filters: Vec<Vec<f32>>,
    half: usize,
    /// The input still needed, the first of it being sample number `from`. It begins with silence.
    held: Vec<f32>,
    from: usize,
    given: usize,
}

impl Resampler {
    fn new(from: u32, to: u32) -> Resampler {
        let (mut gcd, mut b) = (from, to);
        while b != 0 {
            (gcd, b) = (b, gcd % b);
        }
        let (step, phases) = ((from / gcd) as usize, (to / gcd) as usize);
        let cutoff = (to as f64 / from as f64).min(1.0);
        let half = (16.0 / cutoff).ceil() as usize;
        let filter = |p: usize| {
            let taps: Vec<f64> = (0..=2 * half)
                .map(|i| {
                    let x = i as f64 - half as f64 - p as f64 / phases as f64;
                    let angle = std::f64::consts::PI * x * cutoff;
                    let sinc = if angle.abs() < 1e-9 { 1.0 } else { angle.sin() / angle };
                    let window = (std::f64::consts::FRAC_PI_2 * (x / (half + 1) as f64)).cos();
                    sinc * window * window
                })
                .collect();
            let sum: f64 = taps.iter().sum();
            taps.iter().map(|t| (t / sum) as f32).collect()
        };
        let filters = if from == to { vec![] } else { (0..phases).map(filter).collect() };
        Resampler { step, filters, half, held: vec![0.0; half], from: 0, given: 0 }
    }

    /// `samples` and what was held, as far as what follows is not needed for it.
    fn push(&mut self, samples: &[f32]) -> Vec<f32> {
        if self.filters.is_empty() {
            return samples.to_vec();
        }
        self.held.extend_from_slice(samples);
        let mut out = Vec::with_capacity(samples.len() * self.filters.len() / self.step + 1);
        loop {
            let at = self.given * self.step / self.filters.len();
            let Some(around) = self.held.get(at - self.from..at - self.from + 2 * self.half + 1) else { break };
            let filter = &self.filters[self.given * self.step % self.filters.len()];
            out.push(around.iter().zip(filter).map(|(s, t)| s * t).sum());
            self.given += 1;
        }
        let used = (self.given * self.step / self.filters.len() - self.from).min(self.held.len());
        self.held.drain(..used);
        self.from += used;
        out
    }

    /// There is no more: the last of it.
    fn finish(&mut self) -> Vec<f32> {
        self.push(&vec![0.0; self.half])
    }
}

// ---- how fast it must be ----

/// 10 seconds of speech are to be heard in this time. So the words come about a second after they are said.
const PLANNED: Duration = Duration::from_millis(600);
/// Slower than this, and words drawn as they are said would be far behind, and hold up the phrase itself.
const TOO_SLOW: Duration = Duration::from_millis(2000);
/// A phrase is heard again after this much more of it, or this many times what hearing it took if that is longer, so that
/// the model rests in between.
const AGAIN_AFTER: Duration = Duration::from_millis(500);
const REST: f32 = 1.5;

/// What the canary says of this machine.
#[derive(Debug, Clone, PartialEq)]
struct Pace {
    /// The words are drawn as they are said, and not only at each pause.
    live: bool,
    alarm: Option<String>,
}

fn pace(took: Duration) -> Pace {
    let live = took <= TOO_SLOW;
    let alarm = (took > PLANNED).then(|| {
        let then = if live { "Your words may come late." } else { "So your words are written at each pause, and not as you say them." };
        format!(
            "This Mac may be too slow for the timing this was made for: 10 seconds of speech took it {:.1} s to hear, and {:.1} s was planned. {then}",
            took.as_secs_f32(),
            PLANNED.as_secs_f32()
        )
    });
    Pace { live, alarm }
}

/// Time the model, unless it was found to be fast enough. One that was not is timed again at the next dictation: it may have
/// been busy with something else. The alarm is given once.
fn canary(time: impl FnOnce() -> Result<Duration, String>) -> Result<Pace, String> {
    static FAST: AtomicBool = AtomicBool::new(false);
    static ALARMED: AtomicBool = AtomicBool::new(false);
    if FAST.load(Ordering::Relaxed) {
        return Ok(Pace { live: true, alarm: None });
    }
    let mut found = pace(time()?);
    if found.alarm.is_none() {
        FAST.store(true, Ordering::Relaxed);
    } else if ALARMED.swap(true, Ordering::Relaxed) {
        found.alarm = None;
    }
    Ok(found)
}

// ---- a dictation ----

/// The phrase being said, as it is heard so far. Not Rana, and not to be kept: it changes.
#[derive(Serialize, Default, Debug, Clone, PartialEq)]
pub struct Draft {
    /// The words that were the same the last two times.
    settled: String,
    /// Those after them, which may still become others.
    faint: String,
}

/// How the phrase being said was heard before.
#[derive(Default)]
struct Drafts {
    said: String,
    /// The frames of speech there were in it, and whether it was heard twice with no more: then it is as good as it gets.
    spoken: usize,
    twice: bool,
    /// When that began, and how long it took.
    last: Option<(Instant, Duration)>,
}

/// `now`, settled up to its last word that `before` had in the same place, but for capitals and punctuation. A name heard
/// another way each time does not unsettle what comes after it. The full stop is the model's guess: more is being said.
fn settle(before: &str, now: &str) -> Draft {
    let bare = |word: &str| word.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect::<String>();
    // the full stop it puts after whatever it has heard so far is left out, in a quote too
    let now = now.strip_suffix(".\"").map_or(now.trim_end_matches(['.', '。']).to_string(), |quote| format!("{quote}\""));
    let words: Vec<&str> = now.split_whitespace().collect();
    let same = words.iter().zip(before.split_whitespace()).enumerate().filter(|(_, (a, b))| bare(a) == bare(b)).last().map_or(0, |(i, _)| i + 1);
    Draft { settled: words[..same].join(" "), faint: words[same..].join(" ") }
}

/// What the page is given when it asks.
#[derive(Serialize, Default, Debug)]
pub struct Heard {
    /// The phrases that ended since the last time, as Rana on one line; blank when none did.
    text: String,
    /// The same as it is read.
    said: String,
    /// The phrase being said now.
    draft: Option<Draft>,
    /// There is no more to come.
    done: bool,
    /// Some of it was not understood, and is left out.
    missed: bool,
    /// The canary's alarm, once.
    alarm: Option<String>,
}

struct Progress {
    lines: Vec<Line>,
    missed: bool,
    draft: Option<Draft>,
    /// The draft is not the one that was given last.
    redrafted: bool,
    alarm: Option<String>,
    ended: Option<Result<(), String>>,
    asked: Instant,
}

impl Progress {
    fn news(&self) -> bool {
        !self.lines.is_empty() || self.missed || self.redrafted || self.alarm.is_some() || self.ended.is_some()
    }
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
            progress: Mutex::new(Progress { lines: vec![], missed: false, draft: None, redrafted: false, alarm: None, ended: None, asked: Instant::now() }),
            changed: Condvar::new(),
        })
    }

    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    fn tell(&self, change: impl FnOnce(&mut Progress)) {
        change(&mut locked(&self.progress));
        self.changed.notify_all();
    }

    fn end(&self, how: Result<(), String>) {
        self.tell(|p| {
            p.draft = None;
            p.ended.get_or_insert(how);
        });
    }

    /// What was heard since the last time, waiting a little for something.
    fn next(&self) -> Result<Heard, String> {
        let mut p = locked(&self.progress);
        p.asked = Instant::now();
        (p, _) = self.changed.wait_timeout_while(p, ANSWER_WITHIN, |p| !p.news()).unwrap_or_else(|poison| poison.into_inner());
        p.asked = Instant::now();
        p.redrafted = false;
        let lines = std::mem::take(&mut p.lines);
        let missed = std::mem::take(&mut p.missed);
        let alarm = p.alarm.take();
        let join = |of: fn(&Line) -> &str| lines.iter().map(of).collect::<Vec<_>>().join(" ");
        match &p.ended {
            // the words before what went wrong are given first
            Some(Err(e)) if lines.is_empty() && !missed => Err(e.clone()),
            ended => Ok(Heard { text: join(|l| &l.rana), said: join(|l| &l.said), draft: p.draft.clone(), missed, alarm, done: matches!(ended, Some(Ok(()))) }),
        }
    }

    /// Hear the phrases that have ended, and with `last` what is left. Whether there were any.
    fn understand(&self, phrases: &mut Phrases, last: bool, hear: &mut impl FnMut(&[f32]) -> Result<Line, String>) -> Result<bool, String> {
        let mut any = false;
        while !self.cancelled() {
            let Some(phrase) = phrases.next().or_else(|| last.then(|| phrases.rest()).flatten()) else { break };
            let line = hear(&phrase)?;
            any = true;
            self.tell(|p| {
                p.redrafted |= p.draft.take().is_some();
                p.missed |= line.missed;
                if !line.rana.is_empty() {
                    p.lines.push(line);
                }
            });
        }
        Ok(any)
    }

    /// Hear the phrase being said, if it is time to.
    fn draft(&self, phrases: &Phrases, drafts: &mut Drafts, hear: &mut impl FnMut(&[f32]) -> Result<Line, String>) -> Result<(), String> {
        let Some((spoken, so_far)) = phrases.so_far() else { return Ok(()) };
        let same = spoken == drafts.spoken;
        if (same && drafts.twice) || drafts.last.is_some_and(|(at, took)| at.elapsed() < AGAIN_AFTER.max(took.mul_f32(REST))) {
            return Ok(());
        }
        let started = Instant::now();
        let line = hear(so_far)?;
        (drafts.last, drafts.spoken, drafts.twice) = (Some((started, started.elapsed())), spoken, same);
        // the model lost itself, or heard nothing yet: what was drawn stays
        if line.missed || line.said.is_empty() {
            return Ok(());
        }
        let draft = Some(settle(&drafts.said, &line.said));
        drafts.said = line.said;
        self.tell(|p| {
            p.redrafted |= p.draft != draft;
            p.draft = draft;
        });
        Ok(())
    }

    /// Listen until stopped. `sound` is mono, at `rate`, and `hears` is the rate of `hear`, the model; `hush` turns the
    /// microphone off. With `live` a phrase is drafted while it is said.
    fn listen(
        &self,
        sound: Receiver<Result<Vec<f32>, String>>,
        (rate, hears): (u32, u32),
        live: bool,
        hush: impl FnOnce(),
        mut hear: impl FnMut(&[f32]) -> Result<Line, String>,
    ) -> Result<(), String> {
        let mut phrases = Phrases::new(hears);
        let mut resampler = Resampler::new(rate, hears);
        let mut drafts = Drafts::default();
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
                    Ok(samples) => phrases.push(&resampler.push(&samples)),
                    Err(e) => broken = Some(e),
                }
            }
            if broken.is_some() {
                break;
            }
            if self.understand(&mut phrases, false, &mut hear)? {
                drafts = Drafts::default();
            }
            if live {
                self.draft(&phrases, &mut drafts, &mut hear)?;
            }
        }
        hush();
        for samples in sound.try_iter().flatten() {
            phrases.push(&resampler.push(&samples));
        }
        phrases.push(&resampler.finish());
        self.understand(&mut phrases, true, &mut hear)?;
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
            let pace = canary(|| ear.benchmark(10.0).map_err(|e| e.to_string()))?;
            dictation.tell(|p| p.alarm = pace.alarm);
            let hear = |phrase: &[f32]| {
                let heard = ear.transcribe(phrase, &options, |_| {}).map_err(|e| e.to_string())?;
                transcribe::as_line(&heard.segments)
            };
            dictation.listen(sound, (rate, ear.sample_rate()), pace.live, move || drop(stream), hear)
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

    /// As it comes from a microphone: in pieces.
    fn resampled(samples: &[f32], from: u32, to: u32) -> Vec<f32> {
        let mut r = Resampler::new(from, to);
        let mut out: Vec<f32> = samples.chunks(441).flat_map(|c| r.push(c)).collect();
        out.extend(r.finish());
        out
    }

    #[test]
    fn resampling_keeps_a_voice_and_drops_what_would_fold() {
        let tone = |hz: f32, rate: u32| (0..rate).map(|i| (std::f32::consts::TAU * hz * i as f32 / rate as f32).sin()).collect::<Vec<_>>();
        for rate in [48_000, 44_100, 24_000, 8_000] {
            let out = resampled(&tone(440.0, rate), rate, RATE);
            assert!(out.len().abs_diff(RATE as usize) <= 1, "{}", out.len());
            let want = tone(440.0, RATE);
            let off = (200..out.len() - 200).map(|i| (out[i] - want[i]).abs()).fold(0.0, f32::max);
            assert!(off < 0.02, "{rate}: {off}");
        }
        let out = resampled(&tone(12_000.0, 48_000), 48_000, RATE);
        assert!(out[200..out.len() - 200].iter().all(|s| s.abs() < 0.02));
    }

    fn line(said: &str) -> Line {
        Line { said: said.into(), rana: said.into(), missed: false }
    }

    #[test]
    fn words_settle_when_they_are_heard_the_same_twice() {
        let draft = |settled: &str, faint: &str| Draft { settled: settled.into(), faint: faint.into() };
        assert_eq!(settle("", "Wreck a"), draft("", "Wreck a"));
        assert_eq!(settle("I can wreck.", "I can recognize speech"), draft("I can", "recognize speech"));
        assert_eq!(settle("we left.", "We left, then"), draft("We left,", "then"));
        assert_eq!(settle("one two three", "one two."), draft("one two", ""));
        assert_eq!(settle("is \"bad.\"", "is \"bad man.\""), draft("is \"bad", "man\""));
        assert_eq!(settle("Koki is a base", "Kalki is a base of notes"), draft("Kalki is a base", "of notes"));
    }

    #[test]
    fn the_canary_says_when_a_machine_is_too_slow() {
        assert_eq!(pace(PLANNED), Pace { live: true, alarm: None });
        let late = pace(PLANNED * 2);
        assert!(late.live && late.alarm.unwrap().contains("took it 1.2 s to hear, and 0.6 s was planned"));
        let slow = pace(TOO_SLOW * 2);
        assert!(!slow.live && slow.alarm.unwrap().contains("at each pause"));
        // said once; timed again until it is fast enough, and then no more
        assert!(canary(|| Ok(PLANNED * 2)).unwrap().alarm.is_some());
        assert!(canary(|| Ok(PLANNED * 2)).unwrap().alarm.is_none());
        assert!(canary(|| Ok(PLANNED)).unwrap().live);
        assert!(canary(|| panic!("timed again")).unwrap().live);
    }

    #[test]
    fn a_phrase_is_drafted_while_it_is_said_and_its_end_takes_the_draft_away() {
        let d = Dictation::new();
        let (tell, rx) = mpsc::channel();
        let worker = d.clone();
        let heard = std::thread::spawn(move || {
            worker.listen(rx, (RATE, RATE), true, || (), |p| Ok(line(["so", "so far", "so far so", "so far so good"][((seconds(p) - 0.8).max(0.0) as usize).min(3)])))
        });
        tell.send(Ok(sound(1.0, 0.001))).unwrap();
        let mut seen = vec![];
        for _ in 0..3 {
            tell.send(Ok(sound(1.0, 0.2))).unwrap();
            loop {
                let h = d.next().unwrap();
                assert!(h.text.is_empty());
                if h.draft.is_some() && h.draft != seen.last().cloned().flatten() {
                    seen.push(h.draft);
                    break;
                }
                let _ = tell.send(Ok(vec![])); // time goes by
            }
        }
        let settled: Vec<String> = seen.iter().flatten().map(|d| d.settled.clone()).collect();
        assert_eq!(settled[0], "");
        assert!(settled[1].starts_with("so") && settled[2].starts_with("so far"), "{seen:?}");
        tell.send(Ok(sound(1.5, 0.001))).unwrap();
        let end = loop {
            let h = d.next().unwrap();
            if !h.text.is_empty() {
                break h;
            }
        };
        assert!(end.draft.is_none() && end.text.starts_with("so far so"), "{end:?}");
        drop(tell);
        assert_eq!(heard.join().unwrap(), Ok(()));
    }

    fn all(d: &Dictation) -> (Vec<String>, Result<(), String>) {
        let mut text = vec![];
        loop {
            match d.next() {
                Ok(h) => {
                    assert!(!h.done || h.draft.is_none());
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
                let how = worker.listen(rx, (RATE, RATE), false, || hushed = true, |_| {
                    n += 1;
                    Ok(line(&format!("phrase {n}")))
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
            let heard = d.listen(rx, (RATE, RATE), true, || (), |_| panic!("nothing is transcribed"));
            assert_eq!(heard, Ok(()));
        }
    }

    /// The timing this was made for, with the real model and a voice played at the speed it was said:
    /// `COQUI_TEST_RECORDING=speech.wav cargo test canary_ -- --ignored --nocapture` (16 kHz mono, 16 bit).
    #[test]
    #[ignore]
    fn canary_this_machine_keeps_up_with_a_real_voice() {
        let bytes = std::fs::read(std::env::var("COQUI_TEST_RECORDING").unwrap()).unwrap();
        let data = bytes.windows(4).position(|w| w == b"data").unwrap() + 8;
        let voice: Vec<f32> = bytes[data..].chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0).collect();
        let said = resampled(&voice, RATE, 48_000);
        let ear = transcribe::ear().unwrap();
        let took = ear.benchmark(10.0).unwrap();
        println!("10 s of speech: {took:?}, and {PLANNED:?} was planned");
        let d = Dictation::new();
        let (tell, rx) = mpsc::channel();
        let worker = d.clone();
        std::thread::spawn(move || {
            let how = worker.listen(rx, (48_000, ear.sample_rate()), true, || (), |p| {
                let heard = ear.transcribe(p, &TranscribeOptions::default(), |_| {}).map_err(|e| e.to_string())?;
                transcribe::as_line(&heard.segments)
            });
            worker.end(how);
        });
        let started = Instant::now();
        std::thread::spawn(move || {
            for (i, chunk) in said.chunks(480).enumerate() {
                std::thread::sleep((started + Duration::from_millis(10 * i as u64)).saturating_duration_since(Instant::now()));
                let _ = tell.send(Ok(chunk.to_vec()));
            }
        });
        let (mut first, mut drafts, mut text) = (None, 0, String::new());
        loop {
            let h = d.next().unwrap();
            if let Some(draft) = &h.draft {
                first.get_or_insert(started.elapsed());
                drafts += 1;
                println!("{:5.1} s  {} | {}", started.elapsed().as_secs_f32(), draft.settled, draft.faint);
            }
            if !h.text.is_empty() {
                println!("{:5.1} s  = {}", started.elapsed().as_secs_f32(), h.text);
                text.push_str(&h.text);
            }
            if h.done {
                break;
            }
        }
        let voice = Duration::from_secs_f32(seconds(&voice));
        let behind = started.elapsed().saturating_sub(voice);
        println!("first words at {first:?}, {drafts} drafts, all of it {behind:?} after the end");
        assert!(!text.is_empty());
        let alarm = pace(took).alarm;
        assert!(alarm.is_none(), "{}", alarm.unwrap());
        assert!(first.unwrap() < Duration::from_millis(2500), "the first words came at {first:?}");
        assert!(behind < Duration::from_millis(2500), "the end came {behind:?} late");
    }
}
