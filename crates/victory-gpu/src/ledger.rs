//! Test aid (`VICTORY_LEDGER=1`), never in a release: finds where a frame sees another frame's bytes.
//!
//! Title memory lies in many copies, and the same bytes may lie in several (windows cut on a grid of 64 KiB, tails, buffers of their
//! own). What shaders write through one of them reaches the others by way of title memory: a landing puts it there, a later refresh
//! takes it. A submission prepared before that landing reads through another copy what was there before. And a copy of one side (a
//! buffer of the PC's memory) is changed by the CPU where the card reads it, under the submissions in the air.
//!
//! Every submission's refreshes are kept for a while, as they were asked for. A landing's changes are looked up in those of the
//! submissions behind it that were prepared already ([`landed`]); a change of a copy of one side in those still in the air
//! ([`changed`]). The log says every ten seconds through which copies it happened, how often, and an example.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, RwLock};

use crate::shadow::Shadow;

pub(crate) fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_LEDGER").is_some_and(|v| v == "1"))
}

/// Asked ranges longer than this are kept apart: a view of all that is left of a heap says little of what is read.
const WIDE: usize = 1 << 20;

/// What a submission's lists asked for: from, to, the copy's number.
struct Sub {
    number: u64,
    /// In order of their start, with the furthest end so far.
    reads: Vec<(usize, usize, u64)>,
    most: Vec<usize>,
    wide: Vec<(usize, usize, u64)>,
}

impl Sub {
    /// The asked ranges that meet `[from, to)`.
    fn meeting(&self, from: usize, to: usize, mut f: impl FnMut(&(usize, usize, u64), bool)) {
        let mut i = self.reads.partition_point(|r| r.0 < to);
        while i > 0 && self.most[i - 1] > from {
            i -= 1;
            if self.reads[i].1 > from {
                f(&self.reads[i], false);
            }
        }
        for r in self.wide.iter().filter(|r| r.0 < to && from < r.1) {
            f(r, true);
        }
    }
}

static SUBS: RwLock<VecDeque<Arc<Sub>>> = RwLock::new(VecDeque::new());

/// Of a copy, by its number: its span and what kind it is.
#[derive(Clone, Copy, Default)]
struct Kind {
    start: u64,
    len: u64,
    /// 1 on the card, 2 a window, 4 shaders wrote it at some time.
    flags: u8,
}

static KINDS: RwLock<Option<HashMap<u64, Kind>>> = RwLock::new(None);

fn kind_of(shadow: &Shadow) -> Kind {
    let (start, len) = shadow.span();
    Kind {
        start,
        len,
        flags: u8::from(shadow.carded()) | u8::from(shadow.is_window()) << 1 | u8::from(shadow.written()) << 2,
    }
}

/// Submission `number` is being prepared and asks for `reads`.
pub(crate) fn prepared<'a>(number: u64, reads: impl Iterator<Item = (&'a Arc<Shadow>, usize, usize)>) {
    let mut seen = std::collections::HashSet::new();
    let (mut narrow, mut wide) = (Vec::new(), Vec::new());
    {
        let mut kinds = KINDS.write().unwrap_or_else(|e| e.into_inner());
        let kinds = kinds.get_or_insert_with(HashMap::new);
        let mut told = std::collections::HashSet::new();
        for (shadow, at, len) in reads {
            if shadow.in_place() || !seen.insert((shadow.id(), at, len)) {
                continue;
            }
            if told.insert(shadow.id()) {
                kinds.insert(shadow.id(), kind_of(shadow));
            }
            if len > WIDE { &mut wide } else { &mut narrow }.push((at, at + len, shadow.id()));
        }
    }
    narrow.sort_unstable();
    let mut most = Vec::with_capacity(narrow.len());
    let mut far = 0;
    for r in &narrow {
        far = far.max(r.1);
        most.push(far);
    }
    let sub = Arc::new(Sub { number, reads: narrow, most, wide });
    let mut subs = SUBS.write().unwrap_or_else(|e| e.into_inner());
    subs.push_back(sub);
    while subs.len() > 96 {
        subs.pop_front();
    }
}

/// The flights landing now: the first and the last.
static LANDING: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

pub(crate) fn landing(first: u64, last: u64) {
    LANDING[0].store(first, Relaxed);
    LANDING[1].store(last, Relaxed);
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
enum What {
    /// A submission behind the writer's read it through another copy before it had landed.
    Stale,
    /// The same, but the writer may be a later one of the flights that landed together.
    MaybeStale,
    /// The CPU changed it in the copy under a submission in the air that reads it there.
    Under,
}

#[derive(Default, Clone)]
struct Event {
    times: u64,
    bytes: u64,
    /// The last one: address, length, the first dword before and behind it, the asked range, how many submissions lie between.
    last: (usize, usize, u32, u32, (usize, usize), u64),
    frames: std::collections::HashSet<u64>,
}

/// By what it is, the copy written, the copy read, and whether the asked range is a wide one.
static EVENTS: Mutex<Option<HashMap<(What, u64, u64, bool, &'static str), Event>>> = Mutex::new(None);
/// All of them, by [`What`] and wide or not: times, bytes.
static SUMS: [[AtomicU64; 2]; 6] = [const { [const { AtomicU64::new(0) }; 2] }; 6];

fn note(what: What, writer: u64, reader: u64, wide: bool, why: &'static str, last: (usize, usize, u32, u32, (usize, usize), u64)) {
    let sum = &SUMS[what as usize * 2 + usize::from(wide)];
    sum[0].fetch_add(1, Relaxed);
    sum[1].fetch_add(last.1 as u64, Relaxed);
    let mut events = EVENTS.lock().unwrap_or_else(|e| e.into_inner());
    let e = events.get_or_insert_with(HashMap::new).entry((what, writer, reader, wide, why)).or_default();
    e.times += 1;
    e.bytes += last.1 as u64;
    e.last = last;
    e.frames.insert(crate::frame::current());
}

/// Runs of dwords that differ between `old` and `new` (which begin at `title`), those up to 64 bytes apart as one.
fn runs(title: usize, old: &[u8], new: &[u8], mut f: impl FnMut(usize, usize, u32, u32)) {
    let word = |b: &[u8], at: usize| b.get(at..at + 4).map_or(0, |w| u32::from_le_bytes([w[0], w[1], w[2], w[3]]));
    let n = old.len().min(new.len());
    let mut run: Option<(usize, usize, u32, u32)> = None;
    let mut at = 0;
    while at < n {
        let k = (at + 4).min(n);
        if old[at..k] != new[at..k] {
            match run.as_mut() {
                Some(r) if at <= r.1 + 64 => r.1 = k,
                _ => {
                    if let Some(r) = run.replace((at, k, word(old, at), word(new, at))) {
                        f(title + r.0, r.1 - r.0, r.2, r.3);
                    }
                }
            }
        }
        at = k;
    }
    if let Some(r) = run {
        f(title + r.0, r.1 - r.0, r.2, r.3);
    }
}

/// A landing puts `new` at `title`, where it was `old`, for what shaders wrote through `copy`.
pub(crate) fn landed(copy: &Shadow, title: usize, old: &[u8], new: &[u8]) {
    let (first, last) = (LANDING[0].load(Relaxed), LANDING[1].load(Relaxed));
    let subs: Vec<Arc<Sub>> = {
        let all = SUBS.read().unwrap_or_else(|e| e.into_inner());
        all.iter().filter(|s| s.number > first).cloned().collect()
    };
    if subs.is_empty() {
        return;
    }
    runs(title, old, new, |at, len, was, is| {
        for sub in &subs {
            let what = if sub.number > last { What::Stale } else { What::MaybeStale };
            sub.meeting(at, at + len, |r, wide| {
                if r.2 != copy.id() {
                    note(what, copy.id(), r.2, wide, "landing", (at, len, was, is, (r.0, r.1), sub.number - last.min(sub.number)));
                }
            });
        }
    });
    if let Ok(mut kinds) = KINDS.try_write()
        && let Some(kinds) = kinds.as_mut()
    {
        kinds.entry(copy.id()).or_insert_with(|| kind_of(copy));
    }
}

/// The CPU is about to put `new` (title memory from `title` on) into `copy`, of one side, where it holds `old`; `now` is being
/// prepared, and those up to `finished` have landed.
pub(crate) fn changed(copy: &Shadow, title: usize, old: &[u8], new: &[u8], now: u64, finished: u64, why: &'static str) {
    let subs: Vec<Arc<Sub>> = {
        let all = SUBS.read().unwrap_or_else(|e| e.into_inner());
        all.iter().filter(|s| s.number > finished && s.number < now).cloned().collect()
    };
    if subs.is_empty() {
        return;
    }
    runs(title, old, new, |at, len, was, is| {
        for sub in &subs {
            sub.meeting(at, at + len, |r, wide| {
                if r.2 == copy.id() {
                    note(What::Under, copy.id(), r.2, wide, why, (at, len, was, is, (r.0, r.1), now - sub.number));
                }
            });
        }
    });
}

/// What was found since the last time, in the log.
pub(crate) fn line() {
    if !on() {
        return;
    }
    let all = EVENTS.lock().unwrap_or_else(|e| e.into_inner()).take().unwrap_or_default();
    let s: Vec<u64> = SUMS.iter().flatten().map(|n| n.swap(0, Relaxed)).collect();
    tracing::info!(
        "ledger, in ten seconds: read through another copy before it had landed: {} changes ({} KB), {} ({} KB) of wide views; perhaps: \
         {} ({} KB), {} ({} KB); changed in a copy of one side under its readers: {} ({} KB), {} ({} KB) of wide views",
        s[0], s[1] >> 10, s[2], s[3] >> 10, s[4], s[5] >> 10, s[6], s[7] >> 10, s[8], s[9] >> 10, s[10], s[11] >> 10
    );
    let kinds = KINDS.read().unwrap_or_else(|e| e.into_inner());
    let none = HashMap::new();
    let kinds = kinds.as_ref().unwrap_or(&none);
    let name = |id: u64| {
        let k = kinds.get(&id).copied().unwrap_or_default();
        format!(
            "{:#x}+{:#x}{}{}{}",
            k.start,
            k.len,
            if k.flags & 1 != 0 { " card" } else { " pc" },
            if k.flags & 2 != 0 { " window" } else { " buffer" },
            if k.flags & 4 != 0 { " written" } else { "" }
        )
    };
    for (what, title) in [(What::Stale, "stale"), (What::Under, "under"), (What::MaybeStale, "perhaps stale")] {
        for wide in [false, true] {
            let mut some: Vec<_> = all.iter().filter(|(k, _)| k.0 == what && k.3 == wide).collect();
            some.sort_by_key(|(_, e)| std::cmp::Reverse((e.frames.len(), e.times)));
            for ((_, writer, reader, _, why), e) in some.into_iter().take(if wide { 6 } else { 16 }) {
                let (at, len, was, is, asked, between) = e.last;
                tracing::info!(
                    "ledger, {title}{}: {} in {} frames, {} bytes: {} -> {} ({why}); last {at:#x}+{len:#x} {was:08x}>{is:08x} ({:.4}>{:.4}), \
                     asked {:#x}+{:#x}, {between} submissions apart",
                    if wide { " (wide)" } else { "" },
                    e.times,
                    e.frames.len(),
                    e.bytes,
                    name(*writer),
                    if reader == writer { "itself".to_owned() } else { name(*reader) },
                    f32::from_bits(was),
                    f32::from_bits(is),
                    asked.0,
                    asked.1 - asked.0,
                );
            }
        }
    }
}
