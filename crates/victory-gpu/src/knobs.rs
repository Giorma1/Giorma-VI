//! Test aid, never in a release: numbers that change while the title runs, read from a file (`VICTORY_KNOBS=<file>`, lines
//! `name=value`; looked at five times a second, a line in the log for every change). One run in one scene then tries any
//! number of cases, where each had to load the title and find the scene again.

use std::sync::atomic::{AtomicI64, AtomicU64, Ordering::Relaxed};

/// What can be set. 0 is off everywhere.
#[derive(Clone, Copy)]
#[repr(usize)]
pub(crate) enum K {
    /// The submissions of a frame (1: its first) that wait for the frames before: from, to.
    WaitFirst,
    WaitLast,
    /// Where in the submission: 1 at its start ... 8 before it is sent (`Host::submit`).
    WaitStage,
    /// When: 0 or 1 always, 2 only if a copy of one side that flights read is about to change, 3 only if a buffer copy of the
    /// title's changes it, 4 only if something else does, 5 only if a copy reads title memory that flights' shaders write through
    /// another copy.
    WaitWhen,
    /// Only copies of title memory that lie in these addresses (in MB) count for 2 to 4 above.
    WaitFromMb,
    WaitToMb,
    /// Second sides for copies that change under their readers: 1 whatever changes them, 2 only what the title's buffer copies
    /// change, and the most MB of them.
    Own,
    OwnMb,
    /// Copies of two sides go up by the dwords the title changed: 1 those of write-combined memory, 2 those shaders were declared to
    /// write as well, 3 all.
    Words,
    /// The present waits: 1 for the frames before its own.
    PresentWait,
    /// `VICTORY_PICKED_WRITES`.
    Picked,
    /// `VICTORY_PUTS_IN_TURN`; 2: whatever is in the air counts as reading every copy.
    Turn,
    /// `VICTORY_PLACED_WAIT`: 0 off, 1 narrow, 2 refuse.
    Placed,
    /// 1: as with `VICTORY_FILL_TITLE=0`.
    NoFill,
    /// Where it would wait it sleeps so many microseconds instead, whatever is in the air.
    DelayUs,
    /// With `wait_stage=12`: the refreshes in front of a submission's steps are done in two goes with the wait between them. The kinds of
    /// copies that are left for the second (a bit each, [`kind`]); all others come first.
    SplitMask,
    /// Of those kinds only the copies whose address, spread, has bit `split_bit - 1` as `split_value` (0: all).
    SplitBit,
    SplitValue,
    /// With `wait_stage=12`: the second go is all of them once more.
    Twice,
    /// As its value changes: that many submissions are written to the log, step by step.
    Dump,
    /// With `wait_stage=14`: the wait is behind so many groups of steps (a run of one kind) after the frame's first free placed copy,
    /// with what came before them done first (`wait_flush`: 0 all of it, 1 only the fills, 2 only the refreshes, 3 nothing).
    WaitGroup,
    WaitFlush,
    /// With `wait_stage=14`: the copies the group before the wait refreshed are compared with title memory behind it.
    Probe,
}

const NAMES: [&str; 23] = [
    "wait_first", "wait_last", "wait_stage", "wait_when", "wait_from_mb", "wait_to_mb", "own", "own_mb", "words", "present_wait", "picked", "turn", "placed", "nofill",
    "delay_us", "split_mask", "split_bit", "split_value", "twice", "dump", "wait_group", "wait_flush", "probe",
];
static VALUES: [AtomicI64; NAMES.len()] = [const { AtomicI64::new(0) }; NAMES.len()];

/// The value of `k` now.
pub(crate) fn get(k: K) -> i64 {
    VALUES[k as usize].load(Relaxed)
}

/// The kind of a copy, a bit: 1 on the PC's side alone and never written by shaders, 2 the same of a window, 4 and 8 written by them,
/// 16 to 128 the same four with two sides. (256: textures.)
pub(crate) fn kind(shadow: &crate::shadow::Shadow) -> i64 {
    1 << (i64::from(shadow.is_window()) + 2 * i64::from(shadow.written()) + 4 * i64::from(shadow.carded()))
}

/// Textures, as a [`kind`].
pub(crate) const TEXTURES: i64 = 256;

/// Whether the refresh of `shadow` is left for the second go (`split_mask`).
pub(crate) fn later(shadow: &crate::shadow::Shadow) -> bool {
    let mask = get(K::SplitMask);
    if kind(shadow) & mask == 0 {
        return false;
    }
    let (start, _) = shadow.span();
    let (low, high) = ((get(K::WaitFromMb) as u64) << 20, (get(K::WaitToMb) as u64) << 20);
    if high != 0 && !(low..high).contains(&start) {
        return false;
    }
    let bit = get(K::SplitBit);
    bit == 0 || ((start >> 8).wrapping_mul(0x9e37_79b9_7f4a_7c15) >> (40 + bit - 1) & 1) as i64 == get(K::SplitValue)
}

/// Whether there is a file of them.
pub(crate) fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let Some(path) = std::env::var_os("VICTORY_KNOBS").filter(|p| !p.is_empty()) else {
            return false;
        };
        let _ = std::thread::Builder::new().name("victory-knobs".into()).spawn(move || watch(&std::path::PathBuf::from(path)));
        true
    })
}

/// What is counted between two lines of the log: waits made for a knob, their microseconds, refreshes of copies of one side that
/// flights read and that had news, of those with news from the title's buffer copies, bytes of either, submissions.
pub(crate) static COUNTS: [AtomicU64; 16] = [const { AtomicU64::new(0) }; 16];

pub(crate) fn count(i: usize, by: u64) {
    COUNTS[i].fetch_add(by, Relaxed);
}

/// Submissions still to be written to the log (`dump`), and whether the one being prepared is, and what it is at.
static DUMPS: AtomicI64 = AtomicI64::new(0);
static DUMPING: AtomicI64 = AtomicI64::new(0);

pub(crate) fn dump_begin() {
    let left = DUMPS.load(Relaxed);
    if left > 0 {
        DUMPS.store(left - 1, Relaxed);
        DUMPING.store(1, Relaxed);
    }
}

pub(crate) fn dump_at(place: i64) {
    if DUMPING.load(Relaxed) != 0 {
        DUMPING.store(place, Relaxed);
    }
}

pub(crate) fn dumping() -> i64 {
    DUMPING.load(Relaxed)
}

fn watch(path: &std::path::Path) {
    let (mut last, mut said) = (String::new(), std::time::Instant::now());
    loop {
        std::thread::sleep(std::time::Duration::from_millis(200));
        if let Ok(text) = std::fs::read_to_string(path)
            && text != last
        {
            let mut new = [0i64; NAMES.len()];
            for line in text.lines() {
                if let Some((name, value)) = line.split_once('=')
                    && let Some(i) = NAMES.iter().position(|n| *n == name.trim())
                    && let Ok(value) = value.trim().parse()
                {
                    new[i] = value;
                }
            }
            let dump = new[K::Dump as usize];
            if dump != get(K::Dump) && dump > 0 {
                DUMPS.store(dump, Relaxed);
            }
            for (v, n) in VALUES.iter().zip(new) {
                v.store(n, Relaxed);
            }
            tracing::info!("knobs: {}", text.lines().collect::<Vec<_>>().join(" "));
            last = text;
        }
        if said.elapsed().as_secs() >= 10 {
            said = std::time::Instant::now();
            crate::ledger::line();
            let c = COUNTS.each_ref().map(|c| c.swap(0, Relaxed));
            tracing::info!(
                "knobs, in ten seconds: {} waits ({} ms); {} refreshes of copies of one side with news under flights that read them \
                 ({} KB), {} of them with news from the title's buffer copies ({} KB); {} submissions; {} frames; {} refreshes of memory \
                 that flights write through another copy ({} KB); changed by the CPU in copies of one side with anything in the air: {} \
                 refreshes ({} KB), {} of them of copies shaders wrote ({} KB)",
                c[0],
                c[1] / 1000,
                c[2],
                c[3] >> 10,
                c[4],
                c[5] >> 10,
                c[6],
                c[7],
                c[8],
                c[9] >> 10,
                c[10],
                c[11] >> 10,
                c[12],
                c[13] >> 10
            );
        }
    }
}

/// Groups of steps behind the frame's first free placed copy (`wait_stage=14`): how many have begun (below 0: that copy has not come),
/// what the last one was of, and whether the frame has had its copy.
static GROUPS: AtomicI64 = AtomicI64::new(-1);
static FIRST_HAD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static GROUP_OF: std::sync::Mutex<Option<u64>> = std::sync::Mutex::new(None);

/// A submission begins, a frame's first if `frame`.
pub(crate) fn groups_end(frame: bool) {
    GROUPS.store(-1, Relaxed);
    if frame {
        FIRST_HAD.store(false, Relaxed);
    }
}

/// The free placed copy is done.
pub(crate) fn groups_begin() {
    if !FIRST_HAD.swap(true, Relaxed) {
        GROUPS.store(0, Relaxed);
        *GROUP_OF.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}

/// A step comes, of the kind `of` in the list `list`: whether it begins the group asked for.
pub(crate) fn group<T: std::hash::Hash>(of: T, list: usize) -> bool {
    if GROUPS.load(Relaxed) < 0 {
        return false;
    }
    let mut hash = std::hash::DefaultHasher::new();
    std::hash::Hash::hash(&(of, list), &mut hash);
    let of = std::hash::Hasher::finish(&hash);
    let mut last = GROUP_OF.lock().unwrap_or_else(|e| e.into_inner());
    if *last == Some(of) {
        return false;
    }
    *last = Some(of);
    let n = GROUPS.fetch_add(1, Relaxed);
    BEFORE.store(n + 1 == get(K::WaitGroup), Relaxed);
    n == get(K::WaitGroup)
}

/// Whether the group that just began is the one before the one asked for (asked once).
static BEFORE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(crate) fn group_before() -> bool {
    BEFORE.swap(false, Relaxed)
}
