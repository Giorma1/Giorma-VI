//! What shaders write through one host copy and read through another.
//!
//! A host copy stands for a range of title addresses. The title's graphics
//! memory is one memory, and the same bytes have several such ranges: buffers
//! that lie over one another, and above all physical pages (64 KiB) that the
//! title shows at more than one address. Its characters' vertices are written
//! through the address of the pool they lie in and drawn, by the next frame's
//! lists, through a 50 MB range that shows the pool's pages a second time.
//! With every submission waited for that is no difference: what shaders wrote
//! is in title memory before the next submission brings its copies up to date
//! from there. With submissions sent ahead (`crate::host::late`) the next one
//! is prepared while the bytes are still on the card, and reads the older ones
//! through the second copy: triangles of the guard at the cell's door stretched
//! over the picture in every tenth frame.
use crate::shadow::Shadow;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};

const K64: usize = 64 << 10;

/// Where the title shows `[from, to)` at other addresses: the address here, the address there, bytes. What is in a row both here and
/// there is one.
pub(crate) fn shown(from: usize, to: usize) -> Vec<(usize, usize, usize)> {
    let mut out: Vec<(usize, usize, usize)> = Vec::new();
    if from >= to {
        return out;
    }
    // The runs that end with the page before.
    let mut open: Vec<usize> = Vec::new();
    for (page, others) in crate::inplace::shown_elsewhere(from & !(K64 - 1), to) {
        let (a, b) = (page.max(from), (page + K64).min(to));
        let mut now = Vec::with_capacity(others.len());
        for other in others {
            let there = other + (a - page);
            match open.iter().copied().find(|&i| out[i].0 + out[i].2 == a && out[i].1 + out[i].2 == there) {
                Some(i) => {
                    out[i].2 += b - a;
                    now.push(i);
                }
                None => {
                    now.push(out.len());
                    out.push((a, there, b - a));
                }
            }
        }
        open = now;
    }
    out
}

/// What a submission's shaders may write of a copy, and where another holds the same bytes: the copy, the address in it, the other
/// copy, the address in that one, bytes.
pub(crate) type Pair = (Arc<Shadow>, usize, Arc<Shadow>, usize, usize);

/// The [`Pair`]s of `declared` (per copy, the ranges as from and to).
pub(crate) fn pairs(declared: &[(Arc<Shadow>, Vec<(usize, usize)>)]) -> Vec<Pair> {
    let mut out: Vec<Pair> = Vec::new();
    for (shadow, ranges) in declared {
        let mut ranges = ranges.clone();
        ranges.sort_unstable();
        let mut joined: Vec<(usize, usize)> = Vec::with_capacity(ranges.len());
        for (a, b) in ranges {
            match joined.last_mut() {
                Some(last) if a <= last.1 => last.1 = last.1.max(b),
                _ => joined.push((a, b)),
            }
        }
        let (start, len) = shadow.span();
        for (a, b) in joined {
            let (a, b) = (a.max(start as usize), b.min((start + len) as usize));
            if a >= b {
                continue;
            }
            let here = std::iter::once((a, a, b - a));
            for (at, there, n) in here.chain(shown(a, b)) {
                for other in crate::shadow::holding(there, there + n) {
                    if Arc::ptr_eq(&other, shadow) || other.in_place() {
                        continue;
                    }
                    let (s, l) = other.span();
                    let (lo, hi) = (there.max(s as usize), (there + n).min((s + l) as usize));
                    if lo < hi {
                        out.push((shadow.clone(), at + (lo - there), other, lo, hi - lo));
                    }
                }
            }
        }
    }
    out
}

/// Test aid ([`crate::knobs`], `alias`): what is in the air, as [`Pair`]s with the submission's number.
static AIR: Mutex<Vec<(u64, Pair)>> = Mutex::new(Vec::new());
/// Since the last line: microseconds spent finding pairs, pairs, their bytes, refreshes that would have to wait, their bytes.
static STATS: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];

/// Submission `number` goes to the card.
pub(crate) fn sent(number: u64, finished: u64, declared: &[(Arc<Shadow>, Vec<(usize, usize)>)]) {
    let began = std::time::Instant::now();
    let found = pairs(declared);
    STATS[0].fetch_add(began.elapsed().as_micros() as u64, Relaxed);
    STATS[1].fetch_add(found.len() as u64, Relaxed);
    STATS[2].fetch_add(found.iter().map(|p| p.4 as u64).sum(), Relaxed);
    let mut air = AIR.lock().unwrap_or_else(|e| e.into_inner());
    air.retain(|a| a.0 > finished);
    air.extend(found.into_iter().map(|p| (number, p)));
}

/// The number of the last submission in the air whose shaders may write what `spans` (copies, from, to) bring up to date through
/// another copy; 0: none.
pub(crate) fn awaited(spans: &[(Arc<Shadow>, usize, usize)], finished: u64, shown_only: bool) -> u64 {
    let air = AIR.lock().unwrap_or_else(|e| e.into_inner());
    let by: std::collections::HashMap<usize, (usize, usize)> = spans.iter().map(|(s, a, b)| (Arc::as_ptr(s) as usize, (*a, *b))).collect();
    let mut last = 0;
    for (number, (_, here, other, at, len)) in air.iter() {
        if *number <= finished || shown_only && here == at {
            continue;
        }
        if by.get(&(Arc::as_ptr(other) as usize)).is_some_and(|&(a, b)| *at < b && *at + *len > a) {
            STATS[3].fetch_add(1, Relaxed);
            STATS[4].fetch_add(*len as u64, Relaxed);
            last = last.max(*number);
        }
    }
    last
}

fn kind(shadow: &Shadow) -> String {
    let (start, len) = shadow.span();
    format!("{}{} {start:#x}+{len:#x}", if shadow.carded() { "card" } else { "pc" }, if shadow.is_window() { " window" } else { "" })
}

/// Test aid: the pairs of a submission, one line for each two copies.
pub(crate) fn dump(number: u64, in_frame: u64, declared: &[(Arc<Shadow>, Vec<(usize, usize)>)]) {
    let mut by: std::collections::BTreeMap<(String, String, bool), (usize, usize, usize, usize)> = std::collections::BTreeMap::new();
    for (shadow, here, other, at, len) in pairs(declared) {
        let e = by.entry((kind(&shadow), kind(&other), here == at)).or_insert((0, 0, here, at));
        e.0 += 1;
        e.1 += len;
    }
    let mut all: Vec<_> = by.into_iter().collect();
    all.sort_by_key(|e| std::cmp::Reverse(e.1.1));
    for ((from, to, same), (n, bytes, here, at)) in all.iter().take(60) {
        tracing::info!(
            "alias: {number} (N.{in_frame}) writes {} KB in {n} pieces through {from}, held {} by {to} (first {here:#x} at {at:#x})",
            bytes >> 10,
            if *same { "at the same address" } else { "at ANOTHER ADDRESS" }
        );
    }
}

/// With the knobs' line.
pub(crate) fn line() {
    let s = STATS.each_ref().map(|s| s.swap(0, Relaxed));
    if s[1] > 0 {
        tracing::info!(
            "alias, in ten seconds: {} pairs of copies of the same bytes in what shaders write ({} MB), found in {} ms; {} times a later \
             submission asked for such bytes with the writer in the air ({} MB)",
            s[1],
            s[2] >> 20,
            s[0] / 1000,
            s[3],
            s[4] >> 20
        );
    }
}
