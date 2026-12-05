//! Measuring (builds with the feature `ab`): work of the title's that is left
//! out in some phases of `VICTORY_AB`, to see what it costs the card and the
//! bus. A name in its list that begins with `X:` is such a switch: the rest is
//! words parted by `|`, and a draw or dispatch is left out in the switch's
//! phases if its pipeline's name holds one of them (in any case). The words
//! `#dispatch`, `#dispatch-indirect`, `#mesh`, `#draw`, `#indexed` and the same
//! with `-indirect` stand for all work of that kind. For timing only: what is
//! left out is missing in the picture, and in what the title reads back.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, OnceLock, RwLock};

use crate::pipeline::host::HostPipeline;

/// Kinds of work.
pub(crate) const DISPATCH: usize = 0;
pub(crate) const MESH: usize = 1;
pub(crate) const DRAW: usize = 2;
pub(crate) const INDEXED: usize = 3;
const KINDS: [&str; 4] = ["dispatch", "mesh", "draw", "indexed"];

struct One {
    /// The switches that leave it out.
    bits: Vec<u32>,
    ran: AtomicU64,
    name: String,
    kind: usize,
    indirect: bool,
}

type Seen = RwLock<HashMap<(usize, usize, bool), Arc<One>>>;

fn seen() -> &'static Seen {
    static SEEN: OnceLock<Seen> = OnceLock::new();
    SEEN.get_or_init(Default::default)
}

/// The switches: their numbers and words.
fn switches() -> &'static Vec<(u32, Vec<String>)> {
    static SWITCHES: OnceLock<Vec<(u32, Vec<String>)>> = OnceLock::new();
    SWITCHES.get_or_init(|| {
        crate::ab::names()
            .iter()
            .enumerate()
            .filter_map(|(n, name)| Some((n as u32, words(name.strip_prefix("X:")?))))
            .collect()
    })
}

fn words(text: &str) -> Vec<String> {
    text.split('|').map(|w| w.trim().to_lowercase()).filter(|w| !w.is_empty()).collect()
}

/// Whether work of `kind` by a pipeline named `name` is meant by `words`.
fn meant(words: &[String], kind: usize, indirect: bool, name: &str) -> bool {
    let name = name.to_lowercase();
    words.iter().any(|w| match w.strip_prefix('#') {
        Some(of) => match of.strip_suffix("-indirect") {
            Some(of) => indirect && of == KINDS[kind],
            None => !indirect && of == KINDS[kind],
        },
        None => name.contains(w.as_str()),
    })
}

/// A draw or dispatch is about to be recorded. Whether it is to be left out.
pub(crate) fn left_out(kind: usize, indirect: bool, p: &HostPipeline) -> bool {
    let key = (std::ptr::from_ref(p) as usize, kind, indirect);
    let there = seen().read().unwrap_or_else(|e| e.into_inner()).get(&key).cloned();
    let one = there.unwrap_or_else(|| {
        let bits = switches().iter().filter(|(_, words)| meant(words, kind, indirect, &p.name)).map(|(bit, _)| *bit).collect();
        let one = Arc::new(One { bits, ran: AtomicU64::new(0), name: p.name.clone(), kind, indirect });
        seen().write().unwrap_or_else(|e| e.into_inner()).entry(key).or_insert(one).clone()
    });
    one.ran.fetch_add(1, Relaxed);
    one.bits.iter().any(|&bit| crate::ab::on(bit))
}

/// Every thirtieth call: what ran most since the last report, by name.
pub(crate) fn line(frames: f64) {
    static SINCE: std::sync::Mutex<(u32, f64)> = std::sync::Mutex::new((0, 0.0));
    let frames = {
        let mut since = SINCE.lock().unwrap_or_else(|e| e.into_inner());
        *since = (since.0 + 1, since.1 + frames);
        if since.0 < 30 {
            return;
        }
        std::mem::take(&mut *since).1
    };
    let mut by: HashMap<(String, usize, bool), u64> = HashMap::new();
    for one in seen().read().unwrap_or_else(|e| e.into_inner()).values() {
        let n = one.ran.swap(0, Relaxed);
        if n > 0 {
            *by.entry((one.name.clone(), one.kind, one.indirect)).or_default() += n;
        }
    }
    let mut kinds = [[0u64; 2]; KINDS.len()];
    for (&(_, kind, indirect), n) in &by {
        kinds[kind][usize::from(indirect)] += n;
    }
    let per = |n: u64| n as f64 / frames;
    let kinds: Vec<String> =
        kinds.iter().zip(KINDS).map(|(n, name)| format!("{name} {:.0} and {:.0} indirect", per(n[0]), per(n[1]))).collect();
    tracing::info!("work of the title's per frame, {} pipelines: {}; the ones that run most:", by.len(), kinds.join(", "));
    let mut by: Vec<_> = by.into_iter().collect();
    by.sort_unstable_by_key(|(_, n)| std::cmp::Reverse(*n));
    for ((name, kind, indirect), n) in by.into_iter().take(400) {
        tracing::info!("  {:.1} {}{} {name}", per(n), KINDS[kind], if indirect { "-indirect" } else { "" });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_mean_names_and_kinds() {
        let w = words("Skin | #mesh-indirect|");
        assert_eq!(w, ["skin", "#mesh-indirect"]);
        assert!(meant(&w, DISPATCH, false, "CS_SkinBVH"));
        assert!(!meant(&w, DISPATCH, false, "CS_Other"));
        assert!(meant(&w, MESH, true, "MS_Other"));
        assert!(!meant(&w, MESH, false, "MS_Other"));
        assert!(meant(&words("#dispatch"), DISPATCH, false, "x"));
        assert!(!meant(&words("#dispatch"), DISPATCH, true, "x"));
        assert!(meant(&words("#dispatch-indirect"), DISPATCH, true, "x"));
    }
}
