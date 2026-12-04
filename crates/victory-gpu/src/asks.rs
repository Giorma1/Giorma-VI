//! Measuring (builds with the feature `ab`, with `VICTORY_ASKS=1`: the counting
//! costs the threads time of its own): what the threads that translate the
//! title's lists ask for and make over and over: descriptors in slots of their
//! own, views, and host copies by address; and how much of it an answer kept from
//! before would have served.

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

macro_rules! counts {
    ($($name:ident: $what:literal,)*) => {
        #[derive(Clone, Copy)]
        #[allow(clippy::upper_case_acronyms)]
        pub(crate) enum C { $($name,)* }
        const NAMES: &[&str] = &[$($what,)*];
    };
}

counts! {
    Runs: "runs of slots",
    Slots: "slots",
    Listed: "views copied",
    Constant: "constants",
    MadeAt: "views made apart",
    RootSrv: "root views",
    RootUav: "root stores",
    Placed: "anew: placed buffers",
    PlacedThread: "… a thread made before",
    PlacedThreadSame: "… … and nothing changed since",
    PlacedAny: "… some thread made before",
    PlacedAnySame: "… … and nothing changed since",
    Entry: "anew: buffer objects",
    Texture: "anew: textures",
    Other: "anew: others",
    Finds: "finds",
    FindsQuick: "… remembered",
    FindsBuffer: "… in buffers",
    FindsRead: "… windows by name",
    FindsWrite: "… windows looked for",
    BuffersChanged: "buffer table taken",
    WindowsMade: "windows made",
    WindowsGone: "windows gone",
    Retired: "references let go",
    Shown: "… with their lists",
    Forgotten: "resources forgotten",
}

static COUNTS: [AtomicU64; 26] = [const { AtomicU64::new(0) }; 26];
const _: () = assert!(NAMES.len() == 26);

fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_ASKS").is_some_and(|v| v == "1"))
}

pub(crate) fn add(what: C, n: u64) {
    if on() {
        COUNTS[what as usize].fetch_add(n, Relaxed);
    }
}

/// Changes of what finds answer.
static CHANGES: AtomicU64 = AtomicU64::new(0);

pub(crate) fn changed(what: C, n: u64) {
    if n > 0 {
        add(what, n);
        CHANGES.fetch_add(1, Relaxed);
    }
}

/// A view made anew for a recording: the record's words.
pub(crate) fn made(words: [u32; 3]) {
    if !on() {
        return;
    }
    const SHARDS: usize = 64;
    static ANY: [Mutex<Option<HashMap<[u32; 3], u64>>>; SHARDS] = [const { Mutex::new(None) }; SHARDS];
    thread_local! {
        static MINE: std::cell::RefCell<HashMap<[u32; 3], u64>> = std::cell::RefCell::default();
    }
    let now = CHANGES.load(Relaxed);
    add(C::Placed, 1);
    let see = |map: &mut HashMap<[u32; 3], u64>, most: usize, before: C, same: C| {
        if map.len() > most {
            map.clear();
        }
        if let Some(at) = map.insert(words, now) {
            add(before, 1);
            if at == now {
                add(same, 1);
            }
        }
    };
    MINE.with(|m| see(&mut m.borrow_mut(), 32 << 10, C::PlacedThread, C::PlacedThreadSame));
    let shard = (words[1] ^ words[1] >> 12 ^ words[2]) as usize % SHARDS;
    let mut any = ANY[shard].lock().unwrap_or_else(|e| e.into_inner());
    see(any.get_or_insert_default(), (128 << 10) / SHARDS, C::PlacedAny, C::PlacedAnySame);
}

/// For the frame-rate line.
pub(crate) fn line(frames: f64) {
    if !on() {
        return;
    }
    let text: Vec<String> = NAMES
        .iter()
        .zip(&COUNTS)
        .map(|(name, n)| format!("{name} {:.1}", n.swap(0, Relaxed) as f64 / frames))
        .collect();
    tracing::info!("asked for and made by the translating threads, per frame: {}", text.join(", "));
}
