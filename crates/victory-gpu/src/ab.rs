//! Diagnostics: switches that change while the title runs, so that one run
//! measures both sides in the same scene. `VICTORY_AB=<seconds>,<switch>[,<switch>..]`:
//! every so many seconds, at a present, the next phase begins; switch number
//! n is on in the phases whose number has bit n, so that all combinations
//! come one after another, again and again. Each phase's frame times are
//! logged at its end (the frames of its first second left out). A switch
//! named here does not go by its own variable any more. Switches with a `+`
//! between them go on and off as one. With an `e` behind the seconds one switch is
//! on at a time, in their order, after a phase with none.
//! `VICTORY_AB_AFTER=<seconds>`: the first phase (none is on) is so much longer.

use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};

struct Asked {
    seconds: f64,
    switches: Vec<String>,
    /// One switch at a time.
    each: bool,
}

impl Asked {
    /// The switches that are on in phase `number`, a bit each.
    fn bits(&self, number: u64) -> u32 {
        if !self.each {
            return (number % (1 << self.switches.len())) as u32;
        }
        match number % (self.switches.len() as u64 + 1) {
            0 => 0,
            n => 1 << (n - 1),
        }
    }
}

fn parse(text: &str) -> Option<Asked> {
    let mut parts = text.split(',').map(str::trim);
    let seconds = parts.next()?;
    let each = seconds.ends_with('e');
    let seconds = seconds.trim_end_matches('e').parse::<f64>().ok().filter(|s| *s > 1.0)?;
    let switches: Vec<String> = parts.filter(|s| !s.is_empty()).map(str::to_string).collect();
    (!switches.is_empty() && switches.len() <= if each { 31 } else { 8 }).then_some(Asked { seconds, switches, each })
}

fn asked() -> Option<&'static Asked> {
    static ASKED: OnceLock<Option<Asked>> = OnceLock::new();
    ASKED.get_or_init(|| parse(&std::env::var("VICTORY_AB").ok()?)).as_ref()
}

/// How much longer the first phase is, in seconds.
fn after() -> f64 {
    static AFTER: OnceLock<f64> = OnceLock::new();
    *AFTER.get_or_init(|| std::env::var("VICTORY_AB_AFTER").ok().and_then(|v| v.trim().parse().ok()).unwrap_or(0.0))
}

/// The switches that are on now, a bit each.
static BITS: AtomicU32 = AtomicU32::new(0);

/// Whether `switch` is on now, if it is one of those that change.
#[cfg_attr(not(feature = "diagnostics"), allow(dead_code))]
pub(crate) fn pick(switch: &str) -> Option<bool> {
    bit(switch).map(on)
}

/// The switches that change, by their numbers.
pub(crate) fn names() -> &'static [String] {
    asked().map_or(&[], |a| &a.switches)
}

/// Which of `switches` is `switch`, or holds it ([`parts`]).
fn place(switches: &[String], switch: &str) -> Option<u32> {
    Some(switches.iter().position(|s| parts(s).any(|one| one == switch))? as u32)
}

/// The switches that go on and off with one of those named.
fn parts(switch: &str) -> impl Iterator<Item = &str> {
    switch.split('+')
}

/// The number of `switch` among those that change.
pub(crate) fn bit(switch: &str) -> Option<u32> {
    place(&asked()?.switches, switch)
}

/// Whether the switch of that number is on now.
pub(crate) fn on(bit: u32) -> bool {
    BITS.load(Relaxed) >> bit & 1 != 0
}

/// What the run has seen of the phase under way.
struct Phase {
    started: std::time::Instant,
    number: u64,
    began: std::time::Instant,
    last: std::time::Instant,
    drawn: u64,
    frames: Vec<f32>,
    draws: u64,
}

/// The frames' mean, median and nine tenths.
fn summary(frames: &mut [f32]) -> (f32, f32, f32) {
    if frames.is_empty() {
        return (0.0, 0.0, 0.0);
    }
    let mean = frames.iter().sum::<f32>() / frames.len() as f32;
    frames.sort_by(f32::total_cmp);
    (mean, frames[frames.len() / 2], frames[frames.len() * 9 / 10])
}

/// The title's present ends on this thread. `change`: called when another
/// phase begins, before any switch changes, with what `switch` is and what it
/// will be.
pub(crate) fn presented(change: impl Fn(&str, bool, bool)) {
    let Some(asked) = asked() else {
        return;
    };
    static PHASE: Mutex<Option<Phase>> = Mutex::new(None);
    let now = std::time::Instant::now();
    let drawn = crate::draw::drawn();
    let mut phase = PHASE.lock().unwrap_or_else(|e| e.into_inner());
    let p = phase.get_or_insert_with(|| Phase {
        started: now,
        number: 0,
        began: now,
        last: now,
        drawn,
        frames: Vec::new(),
        draws: 0,
    });
    if (now - p.began).as_secs_f64() > 1.0 {
        p.frames.push((now - p.last).as_secs_f32() * 1000.0);
        p.draws += drawn.saturating_sub(p.drawn);
    }
    (p.last, p.drawn) = (now, drawn);
    let number = (((now - p.started).as_secs_f64() - after()).max(0.0) / asked.seconds) as u64;
    if number == p.number {
        return;
    }
    let (was, will) = (asked.bits(p.number), asked.bits(number));
    let (mean, median, most) = summary(&mut p.frames);
    let on: Vec<&str> = asked.switches.iter().enumerate().filter(|(n, _)| was >> n & 1 != 0).map(|(_, s)| s.as_str()).collect();
    tracing::info!(
        "A/B phase {} bits {was} on [{}]: {} frames, mean {mean:.1} ms, median {median:.1}, p90 {most:.1}, {:.0} draws a frame",
        p.number,
        on.join(" "),
        p.frames.len(),
        p.draws as f64 / p.frames.len().max(1) as f64
    );
    for (n, switch) in asked.switches.iter().enumerate().flat_map(|(n, s)| parts(s).map(move |one| (n, one))) {
        change(switch, was >> n & 1 != 0, will >> n & 1 != 0);
    }
    BITS.store(will, Relaxed);
    (p.number, p.began, p.draws) = (number, now, 0);
    p.frames.clear();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switches_and_seconds_are_read_and_frames_summed_up() {
        let a = parse("10, VICTORY_A,VICTORY_B").unwrap();
        assert_eq!((a.seconds, a.switches.clone(), a.each), (10.0, vec!["VICTORY_A".to_string(), "VICTORY_B".to_string()], false));
        assert_eq!([0, 1, 2, 3, 4].map(|n| a.bits(n)), [0, 1, 2, 3, 0]);
        let each = parse("5e,X:a|b,X:c").unwrap();
        assert_eq!((each.seconds, each.each, each.switches.len()), (5.0, true, 2));
        assert_eq!([0, 1, 2, 3, 4].map(|n| each.bits(n)), [0, 1, 2, 0, 1]);
        let joined = parse("8,VICTORY_A+VICTORY_B,VICTORY_C").unwrap().switches;
        let places = ["VICTORY_A", "VICTORY_B", "VICTORY_C", "VICTORY"].map(|s| place(&joined, s));
        assert_eq!(places, [Some(0), Some(0), Some(1), None]);
        assert!(parse("10").is_none());
        assert!(parse("x,VICTORY_A").is_none());
        assert!(parse("0,VICTORY_A").is_none());
        assert_eq!(summary(&mut [30.0, 10.0, 20.0]), (20.0, 20.0, 30.0));
        assert_eq!(summary(&mut []), (0.0, 0.0, 0.0));
        assert_eq!(pick("VICTORY_NONE_SUCH"), None);
    }
}
