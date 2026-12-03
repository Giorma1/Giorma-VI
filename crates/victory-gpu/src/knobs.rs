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
    /// `VICTORY_PUTS_IN_TURN`.
    Turn,
    /// `VICTORY_PLACED_WAIT`: 0 off, 1 narrow, 2 refuse.
    Placed,
    /// 1: as with `VICTORY_FILL_TITLE=0`.
    NoFill,
}

const NAMES: [&str; 14] = [
    "wait_first", "wait_last", "wait_stage", "wait_when", "wait_from_mb", "wait_to_mb", "own", "own_mb", "words", "present_wait", "picked", "turn", "placed", "nofill",
];
static VALUES: [AtomicI64; NAMES.len()] = [const { AtomicI64::new(0) }; NAMES.len()];

/// The value of `k` now.
pub(crate) fn get(k: K) -> i64 {
    VALUES[k as usize].load(Relaxed)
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
pub(crate) static COUNTS: [AtomicU64; 10] = [const { AtomicU64::new(0) }; 10];

pub(crate) fn count(i: usize, by: u64) {
    COUNTS[i].fetch_add(by, Relaxed);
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
                 ({} KB), {} of them with news from the title's buffer copies ({} KB); {} submissions; {} frames; {} refreshes of memory                  that flights write through another copy ({} KB)",
                c[0],
                c[1] / 1000,
                c[2],
                c[3] >> 10,
                c[4],
                c[5] >> 10,
                c[6],
                c[7],
                c[8],
                c[9] >> 10
            );
        }
    }
}
