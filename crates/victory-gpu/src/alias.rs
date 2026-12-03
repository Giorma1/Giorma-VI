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

/// Whether what a submission's shaders write goes into the copies of the same bytes at other addresses too, on the card behind its
/// lists (`VICTORY_ALIAS=0`: not before it has landed, as it was).
pub(crate) fn on() -> bool {
    if crate::knobs::on() {
        return crate::knobs::get(crate::knobs::K::Alias) >= 4 && crate::shadow::relay() && crate::land::on();
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| crate::shadow::relay() && crate::land::on() && std::env::var_os("VICTORY_ALIAS").is_none_or(|v| v != "0"))
}

/// What a submission's shaders may write of `from`, from title address `here` on, and where `to` holds the same bytes: `len` of them.
#[derive(Clone)]
pub(crate) struct Pair {
    pub(crate) from: Arc<Shadow>,
    pub(crate) here: usize,
    pub(crate) to: Arc<Shadow>,
    pub(crate) there: usize,
    pub(crate) len: usize,
}

/// Per copy, ranges of it as title addresses (from, to).
type Declared = (Arc<Shadow>, Vec<(usize, usize)>);

fn joined(mut ranges: Vec<(usize, usize)>) -> Vec<(usize, usize)> {
    ranges.sort_unstable();
    let mut out: Vec<(usize, usize)> = Vec::with_capacity(ranges.len());
    for (a, b) in ranges {
        match out.last_mut() {
            Some(last) if a <= last.1 => last.1 = last.1.max(b),
            _ => out.push((a, b)),
        }
    }
    out
}

/// The [`Pair`]s of `declared`; with `same` also the copies that hold the same addresses.
pub(crate) fn pairs(declared: &[Declared], same: bool) -> Vec<Pair> {
    pairs_in(declared, same, crate::shadow::holding)
}

/// [`pairs`] with the copies `holding` gives of a range of title addresses: all there are.
pub(crate) fn pairs_in(declared: &[Declared], same: bool, holding: impl Fn(usize, usize) -> Vec<Arc<Shadow>>) -> Vec<Pair> {
    let mut out: Vec<Pair> = Vec::new();
    for (shadow, ranges) in declared {
        let (start, len) = shadow.span();
        for (a, b) in joined(ranges.clone()) {
            let (a, b) = (a.max(start as usize), b.min((start + len) as usize));
            if a >= b {
                continue;
            }
            let here = same.then_some((a, a, b - a));
            for (at, there, n) in here.into_iter().chain(shown(a, b)) {
                for other in holding(there, there + n) {
                    if Arc::ptr_eq(&other, shadow) || other.in_place() {
                        continue;
                    }
                    let (s, l) = other.span();
                    let (lo, hi) = (there.max(s as usize), (there + n).min((s + l) as usize));
                    if lo < hi {
                        out.push(Pair { from: shadow.clone(), here: at + (lo - there), to: other, there: lo, len: hi - lo });
                    }
                }
            }
        }
    }
    out
}

/// The pairs of `declared` that the card can put into the other copy behind the submission's lists: both in its memory, and the other
/// not written by these lists itself. Of the rest: how many, and their bytes.
pub(crate) fn echoes(declared: &[Declared]) -> Vec<Pair> {
    let began = std::time::Instant::now();
    let mut out = pairs(declared, false);
    let own: std::collections::HashMap<usize, Vec<(usize, usize)>> =
        declared.iter().map(|(shadow, ranges)| (Arc::as_ptr(shadow) as usize, joined(ranges.clone()))).collect();
    STATS[1].fetch_add(out.len() as u64, Relaxed);
    out.retain(|p| {
        let kind = p.from.carded() && p.to.carded();
        let apart = own
            .get(&(Arc::as_ptr(&p.to) as usize))
            .is_none_or(|ranges| !ranges.iter().any(|&(a, b)| a < p.there + p.len && b > p.there));
        if !kind {
            STATS[5].fetch_add(1, Relaxed);
            STATS[6].fetch_add(p.len as u64, Relaxed);
        } else if !apart {
            STATS[7].fetch_add(1, Relaxed);
        }
        kind && apart
    });
    STATS[2].fetch_add(out.iter().map(|p| p.len as u64).sum(), Relaxed);
    STATS[0].fetch_add(began.elapsed().as_micros() as u64, Relaxed);
    out
}

/// Behind the submission being prepared the card puts the one copy's bytes of `pairs` into the other: where the CPU's sides of the two may
/// not be alike they are made so ([`Shadow::echoed`]). `since`: the last asking about title memory before the submission's preparing began.
pub(crate) fn alike(pairs: &[Pair], since: u64) {
    let began = std::time::Instant::now();
    for p in pairs {
        for (a, b) in p.to.unsure(p.there, p.there + p.len, since) {
            let changed = p.from.echoed(p.here + (a - p.there), &p.to, a, b - a);
            STATS[8].fetch_add((b - a) as u64, Relaxed);
            STATS[9].fetch_add(changed as u64, Relaxed);
        }
    }
    STATS[10].fetch_add(began.elapsed().as_micros() as u64, Relaxed);
}

/// The submission being prepared writes the other copies of `pairs` too: refreshes leave those ranges alone until it has landed.
/// Returns them, for its flight.
pub(crate) fn declare(pairs: &[Pair]) -> Vec<Declared> {
    let mut by: Vec<Declared> = Vec::new();
    for p in pairs {
        let range = (p.there, p.there + p.len);
        match by.iter_mut().find(|(shadow, _)| Arc::ptr_eq(shadow, &p.to)) {
            Some((_, ranges)) => ranges.push(range),
            None => by.push((p.to.clone(), vec![range])),
        }
    }
    for (shadow, ranges) in &mut by {
        *ranges = joined(std::mem::take(ranges));
        for &(a, b) in ranges.iter() {
            shadow.writing(a, b - a);
        }
    }
    by
}

/// Where a landing through one copy also goes: the bytes `here` (title addresses, from and to) of it are the other's from `there` on.
pub(crate) struct Mirror<'a> {
    here: (usize, usize),
    to: &'a Shadow,
    there: usize,
}

impl Mirror<'_> {
    /// What of `[from, to)` it holds: the address, the other copy, the address there, bytes.
    pub(crate) fn part(&self, from: usize, to: usize) -> Option<(usize, &Shadow, usize, usize)> {
        let (a, b) = (from.max(self.here.0), to.min(self.here.1));
        (a < b).then(|| (a, self.to, self.there + (a - self.here.0), b - a))
    }
}

/// By the copy (its address) landed through, where else that goes, for the flights of `pairs`.
pub(crate) fn mirrors<'a>(pairs: impl Iterator<Item = &'a Pair>) -> std::collections::HashMap<usize, Vec<Mirror<'a>>> {
    let mut all: Vec<&Pair> = pairs.collect();
    all.sort_by_key(|p| (Arc::as_ptr(&p.from) as usize, Arc::as_ptr(&p.to) as usize, p.there.wrapping_sub(p.here), p.here));
    let mut out: std::collections::HashMap<usize, Vec<Mirror<'a>>> = std::collections::HashMap::new();
    for p in all {
        let list = out.entry(Arc::as_ptr(&p.from) as usize).or_default();
        // (Two flights that declared the same, or ranges that touch.)
        if let Some(last) = list.last_mut()
            && std::ptr::eq(last.to, &*p.to)
            && p.there.wrapping_sub(p.here) == last.there.wrapping_sub(last.here.0)
            && p.here <= last.here.1
        {
            last.here.1 = last.here.1.max(p.here + p.len);
            continue;
        }
        list.push(Mirror { here: (p.here, p.here + p.len), to: &p.to, there: p.there });
    }
    out
}

/// Test aid ([`crate::knobs`], `alias`): what is in the air, as [`Pair`]s with the submission's number.
static AIR: Mutex<Vec<(u64, Pair)>> = Mutex::new(Vec::new());
/// Since the last line: microseconds spent finding pairs, pairs, the bytes of those put into the other copy, refreshes that would have
/// to wait for a flight, their bytes; pairs of which a copy is not in the card's memory, their bytes; pairs whose other copy the same
/// submission writes itself; bytes of the CPU's sides looked at ([`alike`]), those that were others, microseconds.
static STATS: [AtomicU64; 11] = [const { AtomicU64::new(0) }; 11];

/// Submission `number` goes to the card.
pub(crate) fn sent(number: u64, finished: u64, declared: &[Declared]) {
    let began = std::time::Instant::now();
    let found = pairs(declared, true);
    STATS[0].fetch_add(began.elapsed().as_micros() as u64, Relaxed);
    STATS[1].fetch_add(found.len() as u64, Relaxed);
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
    for (number, p) in air.iter() {
        if *number <= finished || shown_only && p.here == p.there {
            continue;
        }
        if by.get(&(Arc::as_ptr(&p.to) as usize)).is_some_and(|&(a, b)| p.there < b && p.there + p.len > a) {
            STATS[3].fetch_add(1, Relaxed);
            STATS[4].fetch_add(p.len as u64, Relaxed);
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
pub(crate) fn dump(number: u64, in_frame: u64, declared: &[Declared]) {
    let mut by: std::collections::BTreeMap<(String, String, bool), (usize, usize, usize, usize)> = std::collections::BTreeMap::new();
    for p in pairs(declared, true) {
        let e = by.entry((kind(&p.from), kind(&p.to), p.here == p.there)).or_insert((0, 0, p.here, p.there));
        e.0 += 1;
        e.1 += p.len;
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

/// For the frame-rate line.
pub(crate) fn log(frames: f64) {
    let s = STATS.each_ref().map(|s| s.swap(0, Relaxed));
    if s[1] == 0 {
        return;
    }
    let per = |n: u64| n as f64 / frames;
    tracing::info!(
        "memory the title shows twice, per frame (VICTORY_ALIAS={}): {:.1} ranges that shaders may write are in another copy as well, \
         found in {:.2} ms; {:.1} MB put into the other copy on the card, {:.1} KB looked at in {:.2} ms, {:.1} KB of them others; \
         left as they were: {:.1} with a copy in the PC's memory ({:.1} KB), {:.1} whose other copy the same submission writes; \
         {:.1} times a later submission asked for such bytes with the writer in the air ({:.1} MB)",
        u8::from(on()),
        per(s[1]),
        per(s[0]) / 1000.0,
        per(s[2]) / (1 << 20) as f64,
        per(s[8]) / 1024.0,
        per(s[10]) / 1000.0,
        per(s[9]) / 1024.0,
        per(s[5]),
        per(s[6]) / 1024.0,
        per(s[7]),
        per(s[3]),
        per(s[4]) / (1 << 20) as f64,
    );
}
