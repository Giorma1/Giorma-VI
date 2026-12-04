//! Measuring (builds with the feature `ab`): which copies of title memory the
//! title's lists bind, by how, and where those lie. What a shader reads of a
//! copy in the PC's memory crosses the bus, every time: a laptop's card on
//! eight lanes took 5 to 6 GB a second of that, all such a bus carries, in
//! frames of 88 ms the card was busy for all of (2026-12-04).

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};

/// How a copy is bound.
pub(crate) const ROOT: usize = 0;
pub(crate) const VERTEX: usize = 1;
pub(crate) const INDEX: usize = 2;
pub(crate) const TABLE: usize = 3;
pub(crate) const PICKED: usize = 4;
pub(crate) const WRITTEN: usize = 5;
pub(crate) const ROOT_TABLE: usize = 6;
const ROUTES: usize = 7;
const NAMES: [&str; ROUTES] = ["root views", "vertex", "index", "tables", "picked by index", "root unordered", "root views as tables"];

/// Of one copy, since the last line.
#[derive(Default)]
pub(crate) struct Seen {
    binds: [AtomicU32; ROUTES],
    /// The least offset asked for, from [`u64::MAX`] down, and the most.
    low: AtomicU64,
    high: AtomicU64,
    /// Bytes refreshes took of title memory.
    taken: AtomicU64,
}

impl Seen {
    /// Offsets `[from, to)` of the copy are bound by `route`.
    pub(crate) fn bound(&self, route: usize, from: u64, to: u64) {
        self.binds[route].fetch_add(1, Relaxed);
        self.low.fetch_max(u64::MAX - from, Relaxed);
        self.high.fetch_max(to, Relaxed);
    }

    pub(crate) fn took(&self, bytes: usize) {
        self.taken.fetch_add(bytes as u64, Relaxed);
    }
}

/// A copy as the report sees it.
pub(crate) struct One {
    pub(crate) start: u64,
    pub(crate) len: u64,
    pub(crate) window: bool,
    pub(crate) card: bool,
    pub(crate) unsized_asks: bool,
    binds: [u32; ROUTES],
    span: u64,
    taken: u64,
}

impl One {
    /// Takes what was counted; `None` if nothing was.
    pub(crate) fn take(seen: &Seen, (start, len): (u64, u64), [window, card, unsized_asks]: [bool; 3]) -> Option<One> {
        let binds = std::array::from_fn(|i| seen.binds[i].swap(0, Relaxed));
        let (low, high, taken) = (seen.low.swap(0, Relaxed), seen.high.swap(0, Relaxed), seen.taken.swap(0, Relaxed));
        (binds.iter().any(|&n| n > 0) || taken > 0).then(|| One {
            start,
            len,
            window,
            card,
            unsized_asks,
            binds,
            span: high.saturating_sub(u64::MAX - low),
            taken,
        })
    }

    /// Binds by a draw or dispatch that reads it (not: that its view is there
    /// to be picked).
    fn read(&self) -> u32 {
        self.binds.iter().enumerate().filter(|(i, _)| *i != PICKED).map(|(_, n)| n).sum()
    }
}

/// `VICTORY_HEADS=<file>`: what title memory holds where root views begin
/// (the shaders that fetch vertices find their streams by it), each address
/// with each pipeline once: `h <address> <param> <c or g> <pipeline> <bytes>`;
/// and with every report, how often each was bound since the last:
/// `n <frames>`, then `<address> <binds>` of each.
struct Heads {
    out: std::io::BufWriter<std::fs::File>,
    seen: std::collections::HashSet<(u64, usize)>,
    binds: std::collections::HashMap<u64, u32>,
}

fn heads() -> Option<&'static std::sync::Mutex<Heads>> {
    static HEADS: std::sync::OnceLock<Option<std::sync::Mutex<Heads>>> = std::sync::OnceLock::new();
    HEADS
        .get_or_init(|| {
            let file = std::fs::File::create(std::env::var_os("VICTORY_HEADS")?).ok()?;
            let out = std::io::BufWriter::new(file);
            Some(std::sync::Mutex::new(Heads { out, seen: Default::default(), binds: Default::default() }))
        })
        .as_ref()
}

/// A draw or dispatch of `pipeline` binds a root view of title memory at
/// `address` as parameter `param`.
pub(crate) fn head(address: u64, param: u32, compute: bool, pipeline: usize, name: impl FnOnce() -> String) {
    use std::io::Write;
    const MOST: usize = 40_000;
    const BYTES: usize = 384;
    let Some(heads) = heads() else {
        return;
    };
    let mut heads = heads.lock().unwrap_or_else(|e| e.into_inner());
    *heads.binds.entry(address).or_default() += 1;
    if heads.seen.len() >= MOST || !heads.seen.insert((address, pipeline)) {
        return;
    }
    let mut bytes = [0u8; BYTES];
    if !crate::host::read_into(address as *const u8, &mut bytes) {
        return;
    }
    let mut text = String::with_capacity(2 * BYTES);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(text, "{b:02x}");
    }
    let what = if compute { 'c' } else { 'g' };
    let _ = writeln!(heads.out, "h {address:x} {param} {what} {} {text}", name().replace(' ', "_"));
}

fn heads_line(frames: f64) {
    use std::io::Write;
    let Some(heads) = heads() else {
        return;
    };
    let mut heads = heads.lock().unwrap_or_else(|e| e.into_inner());
    let binds = std::mem::take(&mut heads.binds);
    let _ = writeln!(heads.out, "n {frames}");
    for (address, n) in binds {
        let _ = writeln!(heads.out, "{address:x} {n}");
    }
    let _ = heads.out.flush();
}

/// Every fifth call: a report of the copies `all` gives, over the frames since
/// the last.
pub(crate) fn line(frames: f64, all: impl FnOnce() -> Vec<One>) {
    static SINCE: std::sync::Mutex<(u32, f64)> = std::sync::Mutex::new((0, 0.0));
    let frames = {
        let mut since = SINCE.lock().unwrap_or_else(|e| e.into_inner());
        (since.0, since.1) = (since.0 + 1, since.1 + frames);
        if since.0 < 5 {
            return;
        }
        std::mem::take(&mut *since).1
    };
    heads_line(frames);
    let all = all();
    let mb = |b: u64| b as f64 / (1 << 20) as f64;
    for (name, window, card) in [
        ("windows in the PC's memory", true, false),
        ("windows on the card", true, true),
        ("title buffers in the PC's memory", false, false),
        ("title buffers on the card", false, true),
    ] {
        let mine: Vec<&One> = all.iter().filter(|o| (o.window, o.card) == (window, card)).collect();
        if mine.is_empty() {
            continue;
        }
        let of = |f: &dyn Fn(&One) -> u64| mine.iter().map(|o| f(o)).sum::<u64>();
        let routes: Vec<String> = (0..ROUTES)
            .map(|r| (r, of(&|o| u64::from(o.binds[r])), mine.iter().filter(|o| o.binds[r] > 0).map(|o| o.span).sum::<u64>(), mine.iter().filter(|o| o.binds[r] > 0).count()))
            .filter(|r| r.1 > 0)
            .map(|(r, n, span, copies)| format!("{} {:.0} a frame of {copies} copies ({:.0} MB asked of them)", NAMES[r], n as f64 / frames, mb(span)))
            .collect();
        tracing::info!(
            "bound since the last line: {} {name}, {:.0} MB, {:.0} MB of them asked for, {:.2} MB a frame taken of title memory: {}",
            mine.len(),
            mb(of(&|o| o.len)),
            mb(of(&|o| o.span)),
            mb(of(&|o| o.taken)) / frames,
            routes.join("; ")
        );
    }
    // The ones in the PC's memory that are bound most.
    let mut hot: Vec<&One> = all.iter().filter(|o| !o.card && o.read() > 0).collect();
    hot.sort_unstable_by_key(|o| std::cmp::Reverse(o.read()));
    let total: u64 = hot.iter().map(|o| u64::from(o.read())).sum();
    let mut text = String::new();
    for most in [32, 128, 512, 1024, 2048, 4096] {
        let some = &hot[..most.min(hot.len())];
        use std::fmt::Write;
        let _ = write!(
            text,
            " {}: {:.0} % of the binds, {:.0} MB ({:.0} asked for);",
            some.len(),
            100.0 * some.iter().map(|o| u64::from(o.read())).sum::<u64>() as f64 / total.max(1) as f64,
            mb(some.iter().map(|o| o.len).sum()),
            mb(some.iter().map(|o| o.span).sum()),
        );
        if most >= hot.len() {
            break;
        }
    }
    tracing::info!("of the copies in the PC's memory, {:.0} binds a frame; the ones bound most:{text}", total as f64 / frames);
    for o in hot.iter().take(24) {
        tracing::info!(
            "  {:#x}+{:#x} {}{}: {:?} a frame, {:.2} MB asked for, {:.2} MB a frame taken",
            o.start,
            o.len,
            if o.window { "window" } else { "buffer" },
            if o.unsized_asks { " (asked for without a length)" } else { "" },
            o.binds.map(|n| (f64::from(n) / frames * 10.0).round() / 10.0),
            mb(o.span),
            mb(o.taken) / frames
        );
    }
}
