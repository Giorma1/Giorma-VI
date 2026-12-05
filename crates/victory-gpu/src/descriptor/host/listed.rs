//! The views one recording of a list names, each made once.
//!
//! The title's culling and lighting dispatches each bind a table of their own
//! that differs in one constant buffer, and the same thirty views beside it:
//! each was found, checked, made and brought up to date anew for every
//! dispatch, some 2,500 indirect dispatches in the one recording job the frame
//! waits for last (timeline waits-2: 24 of 65 ms). Here a list makes a view
//! once, as it makes a table once (`crate::draw::State::tables`), and copies
//! its descriptor; and what it knows of the title memory behind a buffer view
//! (the host copy, and when that was last brought up to date) it does not ask
//! again at every draw.

use std::sync::Arc;

use super::*;

/// A buffer view's bytes: the host copy its descriptor shows ([`buffer_copy`])
/// and where in title memory.
pub(crate) struct Behind {
    pub(crate) shadow: Arc<crate::shadow::Shadow>,
    pub(crate) address: u64,
    pub(crate) len: u64,
    /// When it was last brought up to date, and declared written, by the list's
    /// count ([`crate::host::HostList::title_epoch`]).
    pub(crate) fresh: u64,
    pub(crate) written: u64,
}

/// What a recording knows of a record its tables hold.
pub(crate) struct ListView {
    pub(crate) view: View,
    /// Its descriptor's slot in [`ListViews`]; its raw twin's is the next.
    at: u32,
    twin: bool,
    stride_word: u32,
    /// What the slots that get the descriptor keep ([`HostHeap::keep`]), if they
    /// do ([`lists_hold`]).
    kept: Kept,
    pub(crate) kind: Option<victory_shader::native::ResourceType>,
    pub(crate) texture: bool,
    pub(crate) behind: Option<Behind>,
    /// Read at this epoch of the list ([`crate::host::HostList::epoch`]) with
    /// this depth target tested: up to date; and whether it is that target's.
    pub(crate) ready: (u64, usize, bool),
    /// The title's slot last noted for it, and whether the draw read it.
    pub(crate) tabled: Option<(u32, bool)>,
}

/// The descriptors a thread made for one recording of a list, by the record
/// they were made from, in a heap the card does not see.
pub(crate) struct ListViews {
    recording: u64,
    /// Another number each time `made` is emptied ([`ListViews::take`]).
    era: u32,
    heap: ID3D12DescriptorHeap,
    step: usize,
    start: usize,
    made: Vec<ListView>,
    /// Where in `made` a record's view is: the record's key and the era an
    /// entry is of. Entries of earlier eras are free, so that nothing is
    /// cleared between lists.
    ///
    /// (They were by the recording, which comes back: a thread translates a
    /// piece of one list, then of another, then the next piece of the first.
    /// Back at the first, `made` had been emptied, and its old entries pointed
    /// at what was made since: a draw's slot got another record's view, and
    /// for one frame objects were drawn from other buffers, stretched or with
    /// wrong motion. Runs lists2, find0, holds0 of 2026-12-04/05.)
    index: Box<[(u64, u32, u32)]>,
}

const INDEX: usize = 16384;

/// Whether the list holds what the slots it took show, once for all of them
/// ([`crate::host::Shown`]; `VICTORY_LIST_HOLDS=0`: every slot holds what it
/// shows until it is made anew).
pub(crate) fn lists_hold() -> bool {
    crate::toggled!("VICTORY_LIST_HOLDS")
}

thread_local! {
    static LIST_VIEWS: std::cell::Cell<Option<Box<ListViews>>> = const { std::cell::Cell::new(None) };
}

/// A record's two words as one ([`super::record_key`]).
fn key_of(words: [u32; 3]) -> u64 {
    u64::from(words[2]) << 32 | u64::from(words[1])
}

impl ListViews {
    const SLOTS: u32 = 8192;

    fn new() -> Option<Box<ListViews>> {
        let host = host()?;
        // SAFETY: plain object creation.
        unsafe {
            let heap: ID3D12DescriptorHeap = host
                .device
                .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                    Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
                    NumDescriptors: Self::SLOTS,
                    ..Default::default()
                })
                .ok()?;
            let step = host.device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV) as usize;
            let start = heap.GetCPUDescriptorHandleForHeapStart().ptr;
            let index = vec![(0, 0, 0); INDEX].into_boxed_slice();
            Some(Box::new(ListViews { recording: 0, era: 1, heap, step, start, made: Vec::new(), index }))
        }
    }

    /// This thread's, for `recording`: what it made for another is forgotten.
    /// Given back with [`ListViews::give`]. (Out of its place meanwhile: what is
    /// made ready for a draw may record a list of its own.)
    pub(crate) fn take(recording: u64) -> Option<Box<ListViews>> {
        let mut views = LIST_VIEWS.take().or_else(ListViews::new)?;
        if views.recording != recording {
            views.recording = recording;
            views.made.clear();
            views.era = views.era.wrapping_add(1);
            if views.era == 0 {
                // (Once in four billion: entries that old would count again.)
                views.index.fill((0, 0, 0));
                views.era = 1;
            }
        }
        Some(views)
    }

    pub(crate) fn give(self: Box<Self>) {
        LIST_VIEWS.set(Some(self));
    }

    fn slot(&self, i: u32) -> D3D12_CPU_DESCRIPTOR_HANDLE {
        debug_assert!(i < Self::SLOTS && !windows::core::Interface::as_raw(&self.heap).is_null());
        D3D12_CPU_DESCRIPTOR_HANDLE { ptr: self.start + i as usize * self.step }
    }

    /// The entry of `key`: there (`Ok`, its place in `made`), or where it goes.
    fn look(&self, key: u64) -> Result<usize, usize> {
        let mut at = (key.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 50) as usize;
        loop {
            match self.index[at] {
                (k, era, i) if era == self.era => {
                    if k == key {
                        return Ok(i as usize);
                    }
                }
                _ => return Err(at),
            }
            at = (at + 1) % INDEX;
        }
    }

    /// What this recording knows of the record `words`, if it has made its view.
    pub(crate) fn known(&mut self, words: [u32; 3]) -> Option<&mut ListView> {
        let i = self.look(key_of(words)).ok()?;
        self.made.get_mut(i)
    }

    /// As [`ListViews::known`], made if it is not there; `None`: not a view kept
    /// so. The list is to hold what is put on `held` and in `shown`.
    pub(crate) fn of(
        &mut self,
        words: [u32; 3],
        shown: &mut crate::host::Shown,
        held: &mut Vec<Arc<crate::near::Place>>,
    ) -> Option<&mut ListView> {
        let key = key_of(words);
        let free = match self.look(key) {
            Ok(i) => return self.made.get_mut(i),
            Err(free) => free,
        };
        let view = super::super::view_at(words[1], words[2])?;
        let at = 2 * self.made.len() as u32;
        // (A constant buffer's bytes are copied for each draw.)
        if at >= Self::SLOTS || matches!(view, View::Constant(..)) {
            return None;
        }
        let twin = twinned(&view);
        #[cfg(feature = "ab")]
        {
            use crate::asks::{C, add, made};
            match &view {
                View::Placed(_, r, _) if r[0] == 1 => made(words),
                _ if is_texture_view(&view) => add(C::Texture, 1),
                _ if twin => add(C::Entry, 1),
                _ => add(C::Other, 1),
            }
        }
        let mut place = None;
        let shows = make_twinned(&view, self.slot(at), Some(self.slot(at + 1)), Some(&mut place))?;
        held.extend(place);
        let mut kept = None;
        if lists_hold() {
            shows.hold(shown);
        } else {
            kept = shows.clone().kept();
        }
        let behind = match shows {
            // (The console is lax: a view may begin past its buffer's end.)
            Shows::Copy(shadow) => buffer_range(&view)
                .filter(|&(address, len)| {
                    let (start, bytes) = shadow.span();
                    len > 0 && address >= start && address - start < bytes
                })
                .map(|(address, len)| Behind { shadow, address, len, fresh: 0, written: 0 }),
            _ => None,
        };
        self.made.push(ListView {
            at,
            twin,
            stride_word: view_stride_word(&view),
            kept,
            kind: crate::draw::view_kind(&view),
            texture: is_texture_view(&view),
            behind,
            ready: (0, 0, false),
            tabled: None,
            view,
        });
        self.index[free] = (key, self.era, self.made.len() as u32 - 1);
        self.made.last_mut()
    }
}

impl HostHeap {
    /// Makes slot `index` (a dynamic one) the view `words` names in `views`, and
    /// keeps that. `None` (the slot is not made): see [`ListViews::of`].
    pub(crate) fn make_listed<'a>(
        &self,
        views: &'a mut ListViews,
        words: [u32; 3],
        index: u32,
        shown: &mut crate::host::Shown,
        held: &mut Vec<Arc<crate::near::Place>>,
    ) -> Option<&'a mut ListView> {
        if self.sampler {
            return None;
        }
        let (start, step) = (views.start, views.step);
        let made = views.of(words, shown, held)?;
        let slot = |i: u32| D3D12_CPU_DESCRIPTOR_HANDLE { ptr: start + i as usize * step };
        #[cfg(feature = "ab")]
        crate::asks::add(crate::asks::C::Listed, 1);
        self.copy_from(index, slot(made.at));
        if made.twin && self.twins.get(index as usize).is_some() {
            self.copy_from(self.raw + index, slot(made.at + 1));
            self.twins[index as usize].store(true, Ordering::Relaxed);
        } else {
            self.clear_twin(index);
        }
        self.write_stride(index, made.stride_word);
        if !lists_hold() {
            self.keep(index, made.kept.clone());
        }
        Some(made)
    }
}

/// Whether a list makes a view its tables hold once (`VICTORY_LIST_VIEWS=0`:
/// for every table).
pub(crate) fn list_views() -> bool {
    crate::toggled!("VICTORY_LIST_VIEWS")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Records are found again in their recording and in no other, however many
    /// of them there are, and what a recording held is let go with it.
    #[test]
    fn views_are_known_in_their_recording() {
        let Some(mut views) = ListViews::take(u64::MAX - 5) else {
            return; // no host GPU
        };
        let memory = vec![0u8; 3 << 20];
        let base = (memory.as_ptr() as u64).next_multiple_of(1 << 16);
        let record = |n: u64| {
            let resource: [u32; 14] = [1, 0, 0, 0, 4096, 0, 1, 1 | 1 << 16, 0, 1, 0, 1, 0, 0];
            let mut desc = [0u32; 16];
            desc[..10].copy_from_slice(&[0, 1, 5768, 0, 0, 0, 8, 16, 0, 0]);
            let at = base + n * 256;
            (desc[10], desc[11]) = (at as u32, (at >> 32) as u32);
            let mut slot = [0u32; 8];
            crate::descriptor::record(slot.as_mut_ptr() as u64, View::Placed(false, resource, desc));
            [slot[0], slot[1], slot[2]]
        };
        let (mut shown, mut held) = Default::default();
        const MANY: u64 = 4096;
        for n in 0..MANY {
            let words = record(n);
            assert!(views.known(words).is_none());
            let made = views.of(words, &mut shown, &mut held).expect("a buffer view");
            let behind = made.behind.as_mut().expect("its bytes");
            assert_eq!((behind.address, behind.len), (base + n * 256, 128));
            behind.fresh = n + 1;
        }
        // (No room for more descriptors.)
        assert!(views.of(record(MANY), &mut shown, &mut held).is_none());
        for n in (0..MANY).rev() {
            let known = views.known(record(n)).expect("made above");
            assert_eq!(known.behind.as_ref().map(|b| b.fresh), Some(n + 1));
        }
        let shadow = views.known(record(0)).and_then(|v| v.behind.as_ref()).map(|b| b.shadow.clone()).unwrap();
        let count = Arc::strong_count(&shadow);
        views.give();
        let mut views = ListViews::take(u64::MAX - 4).expect("this thread's");
        assert!((0..MANY).all(|n| views.known(record(n)).is_none()), "another recording");
        assert!(Arc::strong_count(&shadow) < count, "let go of with the recording");
        // Of the same memory again: made anew, and up to date for nobody yet.
        let made = views.of(record(7), &mut shown, &mut held).expect("a buffer view");
        assert_eq!(made.behind.as_ref().map(|b| b.fresh), Some(0));
        views.give();
        // The first recording again (a thread takes up the next piece of its
        // list): what it made before is gone, and none of its old records is
        // taken for one made since.
        let mut views = ListViews::take(u64::MAX - 5).expect("this thread's");
        assert!((0..MANY).all(|n| views.known(record(n)).is_none()), "made before the other recording");
        for n in [9u64, 3, 700] {
            let made = views.of(record(n), &mut shown, &mut held).expect("a buffer view");
            assert_eq!(made.behind.as_ref().map(|b| b.address), Some(base + n * 256));
        }
        for n in (0..MANY).filter(|n| ![9, 3, 700].contains(n)) {
            assert!(views.known(record(n)).is_none(), "record {n} is not one of those made");
        }
        assert_eq!(views.known(record(3)).and_then(|v| v.behind.as_ref()).map(|b| b.address), Some(base + 3 * 256));
        views.give();
    }
}
