//! A second place, in the card's own memory, for the title memory the card
//! reads most (`VICTORY_NEAR=0`: none; `VICTORY_NEAR_MB`: how much).
//!
//! Title memory outside buffer objects is read by shaders in copies of windows
//! of it (`crate::shadow`), and where the card has little memory those lie in
//! the PC's: every load crosses the bus, again for every draw. On an RTX 2060
//! Mobile, whose bus has eight lanes, that was what frames took their time for:
//! the prison's corridor kept the bus as busy as scattered reads can, 5.5 GB a
//! second, in frames of 88 ms. A recorded frame with other buffers on the card
//! said which matter (2026-12-04): of 800 MB of windows the few that draws name
//! in tables (103 MB, half of the names 3 to 6 MB of it) and the busiest of those
//! that vertices come from (100 MB of 550): with these on the card it took 71 ms
//! instead of 91.
//!
//! So windows are counted as they are bound ([`used`]), and the ones read most
//! for their size get a [`Place`]: a buffer of the same bytes in a heap of the
//! card's memory made once. The window's own buffer goes on being kept as it
//! was. A refresh that changes it changes the place too, put in by the card ahead
//! of the submission's lists ([`changed`], [`take`]), so that both hold the same
//! for every list, and a view can be pointed from one to the other at any time:
//!
//! - lists ask [`there`] when they make a view for themselves, and hold the place
//!   until they are reset;
//! - the title's own descriptor slots are pointed at it as draws read them
//!   (`HostHeap::show_near`), and back before it goes (`HostHeap::near_back`).
//!   What a slot shows is then read by lists sent long before: no place is shown
//!   before the submission that filled it has finished, and none is used for
//!   other bytes while one that may have read it runs.
//!
//! Shaders never write a place. A window they may write has none ([`bar`]).

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, Weak};

use windows::Win32::Graphics::Direct3D12::*;

use crate::host::Host;
use crate::pool::Ranges;
use crate::shadow::Shadow;

/// The steps places and what they take are cut in: what a placed buffer needs.
const UNIT: u64 = 64 << 10;
/// The largest window that gets a place.
pub(crate) const MOST: u64 = 8 << 20;
/// Windows of at least this take their place from the heap's end, the others
/// from its start: so that what small ones leave free is no hole among big ones.
const BIG: u64 = 1 << 20;

/// What one use counts: a view named in a table, of which a draw reads a few
/// values, and a window vertices are fetched from.
pub(crate) const NAMED: u32 = 1;
pub(crate) const FETCHED: u32 = 6;

/// One use in so many is counted, for all of them: the counts are shared by the
/// threads that record, and the few windows half the uses are of would be
/// passed from one to another 40,000 times a frame.
const ONE_IN: u32 = 8;

/// Milliseconds between two looks at what was used.
const LOOK_MS: u64 = 250;
/// What a look's count is worth against what was known.
const NEW: f32 = 0.2;
/// Uses a frame for each [`UNIT`] under which a window is not worth a place.
const LEAST: f32 = 0.05;
/// A place stays unless others are so many times more used, and for so long.
const STAYS: f32 = 1.5;
const STAYS_MS: u64 = 2000;
/// Bytes of places one submission fills.
const FILL: u64 = 2 << 20;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The bytes of all places: `VICTORY_NEAR_MB`, else by the card's `budget`:
/// 5 % of it where windows have no room of their own on the card
/// (`crate::shadow::default_window_card_mb`), none where they have or where it is not known.
fn room_for(asked: Option<u64>, budget: Option<u64>) -> u64 {
    let mb = asked.unwrap_or_else(|| match budget.map(|b| b >> 20) {
        Some(mb) if (2048..8192).contains(&mb) => mb * 5 / 100,
        _ => 0,
    });
    (mb.min(4096) << 20) / UNIT * UNIT
}

/// The heap all places lie in, and its bytes; made when first asked for, while
/// the title starts: what the textures may take of the card is then counted with
/// it.
fn heap() -> Option<&'static (ID3D12Heap, u64)> {
    static HEAP: OnceLock<Option<(ID3D12Heap, u64)>> = OnceLock::new();
    HEAP.get_or_init(|| {
        if std::env::var_os("VICTORY_NEAR").is_some_and(|v| v == "0") || !crate::host::sends_own() {
            return None;
        }
        let host = crate::host::host()?;
        let asked = std::env::var("VICTORY_NEAR_MB").ok().and_then(|v| v.trim().parse().ok());
        let bytes = room_for(asked, host.video_memory().map(|[budget, ..]| budget));
        if bytes == 0 {
            return None;
        }
        let desc = D3D12_HEAP_DESC {
            SizeInBytes: bytes,
            Properties: D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() },
            Alignment: 0,
            Flags: D3D12_HEAP_FLAG_ALLOW_ONLY_BUFFERS | crate::host::not_resident(),
        };
        let mut made: Option<ID3D12Heap> = None;
        // SAFETY: plain creation.
        let result = unsafe { host.device.CreateHeap(&desc, &mut made) };
        let there = result.and_then(|()| {
            let heap = made.ok_or_else(windows::core::Error::empty)?;
            crate::host::resident(&host.device, &heap)?;
            crate::host::mapped(&host.device)?;
            Ok(heap)
        });
        match there {
            Ok(heap) => {
                tracing::info!(mb = bytes >> 20, "room on the card for the title memory it reads most (VICTORY_NEAR_MB)");
                *lock(&FREE) = Some(Ranges::new(bytes));
                Some((heap, bytes))
            }
            Err(e) => {
                tracing::warn!(error = %e, mb = bytes >> 20, "no room on the card for the title memory it reads most");
                None
            }
        }
    })
    .as_ref()
}

/// What of the heap no place has.
static FREE: Mutex<Option<Ranges>> = Mutex::new(None);

/// Whether there are places at all.
static ON: AtomicBool = AtomicBool::new(false);

/// Whether views show them (`VICTORY_AB` can turn that off and on: the places
/// are kept up to date meanwhile).
fn shown() -> bool {
    crate::toggled!("VICTORY_NEAR")
}

/// A place's states: not filled yet; views may show it; it is to go.
const FILLING: u32 = 0;
const THERE: u32 = 1;
const LEAVING: u32 = 2;

/// The bytes of a window in the card's memory.
pub(crate) struct Place {
    /// Not 0, and no other place's.
    id: u32,
    /// The number of the copy it is of (`Shadow::id`), and where that starts.
    of: u64,
    start: u64,
    pub(crate) buffer: ID3D12Resource,
    gpu: u64,
    /// Its part of the heap.
    at: u64,
    bytes: u64,
    state: AtomicU32,
    /// The submission it was filled ahead of (0: not yet).
    filled: AtomicU64,
    /// Offsets that take title memory's bytes ahead of the next submission.
    notes: Mutex<Vec<(usize, usize)>>,
}

// SAFETY: a D3D12 object (free-threaded); the rest is plain data.
unsafe impl Send for Place {}
// SAFETY: as above.
unsafe impl Sync for Place {}

impl Place {
    pub(crate) fn id(&self) -> u32 {
        self.id
    }

    /// The number of the copy it is of (`Shadow::id`), and the title address its
    /// first byte is of.
    pub(crate) fn of(&self) -> (u64, usize) {
        (self.of, self.start as usize)
    }

    /// Whether views may show it.
    pub(crate) fn there(&self) -> bool {
        self.state.load(Ordering::SeqCst) == THERE
    }

    /// The GPU address of a title address of the window.
    pub(crate) fn gpu(&self, address: u64) -> u64 {
        self.gpu + (address - self.start)
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        if let Some(free) = lock(&FREE).as_mut() {
            free.give(self.at, self.bytes);
        }
        HELD[0].fetch_sub(1, Ordering::Relaxed);
        HELD[1].fetch_sub(self.bytes, Ordering::Relaxed);
    }
}

/// Places alive and their bytes.
static HELD: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// What a copy knows of its place.
#[derive(Default)]
pub(crate) struct Side {
    /// What was counted of its uses since the last look.
    uses: AtomicU32,
    /// [`NONE`], [`KEPT`] or [`SHOWN`].
    is: AtomicU8,
    /// Shaders may write it: it gets no place.
    barred: AtomicBool,
    place: Mutex<Weak<Place>>,
}

/// No place; one that is to be kept as the copy is; one that views show.
const NONE: u8 = 0;
const KEPT: u8 = 1;
const SHOWN: u8 = 2;

impl Side {
    /// Offsets `[from, to)` of the copy take title memory's bytes: its place is to
    /// take them too.
    pub(crate) fn changed(&self, from: usize, to: usize) {
        if self.is.load(Ordering::Acquire) == NONE || from >= to {
            return;
        }
        // (Not filled yet: what fills it is the copy's own buffer, behind this.)
        let Some(place) = lock(&self.place).upgrade().filter(|p| p.filled.load(Ordering::Acquire) != 0) else {
            return;
        };
        let first = {
            let mut notes = lock(&place.notes);
            notes.push((from, to));
            notes.len() == 1
        };
        if first {
            lock(&TOUCHED).push(place);
        }
    }

    /// Whether views may show its place.
    pub(crate) fn shows(&self) -> bool {
        self.is.load(Ordering::Acquire) == SHOWN
    }

    /// Its place, if views may show it. Whoever makes one for a list has the list
    /// hold the place (`HostList::hold_place`).
    pub(crate) fn there(&self) -> Option<Arc<Place>> {
        if !self.shows() {
            return None;
        }
        lock(&self.place).upgrade().filter(|p| p.there())
    }

    /// Shaders may write the copy: it has no place from here on.
    pub(crate) fn bar(&self) {
        if !self.barred.load(Ordering::Relaxed) {
            self.barred.store(true, Ordering::Release);
            let _ = self.is.compare_exchange(SHOWN, KEPT, Ordering::AcqRel, Ordering::Relaxed);
        }
    }

    pub(crate) fn barred(&self) -> bool {
        self.barred.load(Ordering::Acquire)
    }
}

/// Places with something in `notes`.
static TOUCHED: Mutex<Vec<Arc<Place>>> = Mutex::new(Vec::new());

/// Copies that were used since the last look.
static ASKED: Mutex<Vec<Weak<Shadow>>> = Mutex::new(Vec::new());

/// Uses counted since the last memory line: all of copies in the PC's memory,
/// those of them whose place is shown, and those that may have none.
static USES: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

/// Whether this use is the one in [`ONE_IN`] that is counted. (By chance, not by
/// turns: draws name the same views in the same order.)
fn counted() -> bool {
    thread_local! {
        static CHANCE: std::cell::Cell<u64> = const { std::cell::Cell::new(0x9e37_79b9_7f4a_7c15) };
    }
    let next = CHANCE.get().wrapping_mul(0x5851_f42d_4c95_7f2d).wrapping_add(0x1405_7b7e_f767_814f);
    CHANCE.set(next);
    ((next >> 32) as u32).is_multiple_of(ONE_IN)
}

/// A draw or dispatch reads `shadow`, `weight` worth ([`NAMED`], [`FETCHED`]).
pub(crate) fn used(shadow: &Arc<Shadow>, weight: u32) {
    if !ON.load(Ordering::Relaxed) || !counted() || shadow.carded() {
        return;
    }
    let side = &shadow.near;
    let uses = weight * ONE_IN;
    USES[0].fetch_add(u64::from(uses), Ordering::Relaxed);
    if !shadow.may_be_near() {
        USES[2].fetch_add(u64::from(uses), Ordering::Relaxed);
        return;
    }
    if side.shows() {
        USES[1].fetch_add(u64::from(uses), Ordering::Relaxed);
    }
    if side.uses.fetch_add(uses, Ordering::Relaxed) == 0 {
        lock(&ASKED).push(Arc::downgrade(shadow));
    }
}

/// A copy that was used lately, or has a place.
struct Known {
    shadow: Weak<Shadow>,
    units: u32,
    /// Uses a frame, smoothed.
    heat: f32,
    place: Option<Arc<Place>>,
    /// When it got the place (ms).
    since: u64,
}

/// What the looks know, by the copies' numbers.
struct Table {
    known: Option<HashMap<u64, Known>>,
    /// When the last look was (ms), and in which frame.
    last: (u64, u64),
    /// Whether the places are shown.
    shown: bool,
}

static TABLE: Mutex<Table> = Mutex::new(Table { known: None, last: (0, 0), shown: false });

/// Places to be filled.
static FILLS: Mutex<VecDeque<(Weak<Shadow>, Arc<Place>)>> = Mutex::new(VecDeque::new());

/// Since the last memory line: places made, places gone, bytes filled, bytes of
/// changes put in, the title's slots pointed at places, and back; windows worth a
/// place that found no room at the last look.
static STATS: [AtomicU64; 7] = [const { AtomicU64::new(0) }; 7];

/// The title's slots were pointed at places (`HostHeap::show_near`).
pub(crate) fn pointed(slots: u64) {
    STATS[4].fetch_add(slots, Ordering::Relaxed);
}

/// A copy to choose from.
#[derive(Clone, Copy, Debug)]
struct One {
    id: u64,
    units: u32,
    heat: f32,
    /// Whether it has a place, and whether that may go.
    placed: bool,
    fixed: bool,
}

/// Which of `all` are to have a place, the most used for their size first: at most
/// `units` in all. Those that have one count [`STAYS`] times as much, and stay
/// whatever they are worth if they are fixed.
fn choose(all: &[One], units: u32) -> Vec<u64> {
    let score = |o: &One| if o.fixed { f32::MAX } else { o.heat / o.units.max(1) as f32 * if o.placed { STAYS } else { 1.0 } };
    let mut order: Vec<(f32, &One)> = all.iter().map(|o| (score(o), o)).filter(|(s, _)| *s >= LEAST).collect();
    order.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.id.cmp(&b.1.id)));
    let mut left = units;
    let mut out = Vec::new();
    for (_, one) in order {
        if one.units <= left {
            left -= one.units;
            out.push(one.id);
        }
    }
    out
}

/// A place for the `bytes` of window `shadow`; `None`: there is no room now.
fn make(host: &Host, heap: &ID3D12Heap, shadow: &Shadow) -> Option<Arc<Place>> {
    static NEXT: AtomicU32 = AtomicU32::new(1);
    let width = shadow.width();
    let bytes = width.next_multiple_of(UNIT);
    let at = {
        let mut free = lock(&FREE);
        let free = free.as_mut()?;
        if bytes >= BIG { free.take_high(bytes, UNIT)? } else { free.take(bytes, UNIT)? }
    };
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Width: width,
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        SampleDesc: windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        ..Default::default()
    };
    let mut made: Option<ID3D12Resource> = None;
    // SAFETY: that part of the heap is no one else's, and the heap stays.
    let result = unsafe { host.device.CreatePlacedResource(heap, at, &desc, D3D12_RESOURCE_STATE_COMMON, None, &mut made) };
    let (Ok(()), Some(buffer)) = (result, made) else {
        if let Some(free) = lock(&FREE).as_mut() {
            free.give(at, bytes);
        }
        return None;
    };
    let (start, len) = shadow.span();
    crate::host::name(&buffer, || format!("title memory {start:#x}+{len:#x} near"));
    HELD[0].fetch_add(1, Ordering::Relaxed);
    HELD[1].fetch_add(bytes, Ordering::Relaxed);
    STATS[0].fetch_add(1, Ordering::Relaxed);
    // SAFETY: a live buffer.
    let gpu = unsafe { buffer.GetGPUVirtualAddress() };
    Some(Arc::new(Place {
        id: NEXT.fetch_add(1, Ordering::Relaxed).max(1),
        of: shadow.id(),
        start,
        buffer,
        gpu,
        at,
        bytes,
        state: AtomicU32::new(FILLING),
        filled: AtomicU64::new(0),
        notes: Mutex::default(),
    }))
}

/// Four times a second: what was used since the last look is weighed, the most
/// used get places, and those that others need go. Called by the thread that
/// submits, when a submission's refreshes are done and before [`take`].
pub(crate) fn look(host: &Host) {
    let now = crate::host::now_ms();
    let mut table = lock(&TABLE);
    if now < table.last.0 + LOOK_MS {
        return;
    }
    let Some((heap, bytes)) = heap() else {
        table.last.0 = u64::MAX - LOOK_MS;
        return;
    };
    ON.store(true, Ordering::Relaxed);
    let frame = crate::frame::current();
    let frames = frame.saturating_sub(table.last.1).clamp(1, 1000) as f32;
    table.last = (now, frame);
    let is_shown = shown();
    let was_shown = std::mem::replace(&mut table.shown, is_shown);
    let known = table.known.get_or_insert_default();
    // What was used.
    for k in known.values_mut() {
        k.heat *= 1.0 - NEW;
    }
    let asked = std::mem::take(&mut *lock(&ASKED));
    for weak in asked {
        let Some(shadow) = weak.upgrade() else {
            continue;
        };
        let uses = shadow.near.uses.swap(0, Ordering::Relaxed) as f32 / frames;
        let k = known.entry(shadow.id()).or_insert_with(|| Known {
            shadow: weak,
            units: shadow.width().div_ceil(UNIT) as u32,
            heat: 0.0,
            place: None,
            since: 0,
        });
        k.heat += uses * NEW;
    }
    // The places that are filled are shown from here on; those of copies that
    // went, or that shaders may write, are not.
    let finished = crate::host::submissions().1;
    let mut gone: Vec<Arc<Place>> = Vec::new();
    known.retain(|_, k| {
        let Some(place) = &k.place else {
            return k.heat > LEAST / 4.0;
        };
        let Some(shadow) = k.shadow.upgrade().filter(|s| s.may_be_near()) else {
            gone.extend(k.place.take());
            return false;
        };
        let filled = place.filled.load(Ordering::Acquire);
        if filled != 0 && filled <= finished && place.state.load(Ordering::Acquire) == FILLING {
            place.state.store(THERE, Ordering::SeqCst);
            if is_shown {
                shadow.near.is.store(SHOWN, Ordering::Release);
            }
        } else if place.there() && is_shown != was_shown {
            shadow.near.is.store(if is_shown { SHOWN } else { KEPT }, Ordering::Release);
        }
        true
    });
    // Who is to have one.
    let all: Vec<One> = known
        .iter()
        .map(|(&id, k)| One { id, units: k.units, heat: k.heat, placed: k.place.is_some(), fixed: k.place.is_some() && now < k.since + STAYS_MS })
        .collect();
    let units = (bytes / UNIT) as u32;
    let wanted = choose(&all, units);
    let mut without = 0;
    let mut without_bytes = 0;
    for &id in &wanted {
        let Some(k) = known.get_mut(&id).filter(|k| k.place.is_none()) else {
            continue;
        };
        let Some(shadow) = k.shadow.upgrade().filter(|s| s.may_be_near()) else {
            continue;
        };
        // (One that was to go and has not yet was kept as it should be.)
        let old = lock(&shadow.near.place).upgrade();
        let place = match old {
            Some(place) => {
                let filled = place.filled.load(Ordering::Acquire);
                place.state.store(if filled != 0 && filled <= finished { THERE } else { FILLING }, Ordering::SeqCst);
                place
            }
            None => match make(host, heap, &shadow) {
                Some(place) => {
                    *lock(&shadow.near.place) = Arc::downgrade(&place);
                    lock(&FILLS).push_back((k.shadow.clone(), place.clone()));
                    place
                }
                None => {
                    without += 1;
                    without_bytes += u64::from(k.units) * UNIT;
                    continue;
                }
            },
        };
        shadow.near.is.store(if place.there() && is_shown { SHOWN } else { KEPT }, Ordering::Release);
        k.place = Some(place);
        k.since = now;
    }
    // For those without one the least used that are not wanted go, as many as they
    // need beside what is on its way out already.
    if without > 0 {
        let wanted: HashSet<u64> = wanted.into_iter().collect();
        let there: u64 = known.values().filter_map(|k| Some(k.place.as_ref()?.bytes)).sum();
        let leaving = HELD[1].load(Ordering::Relaxed).saturating_sub(there);
        let mut need = without_bytes.saturating_sub(leaving);
        let mut least: Vec<(f32, &mut Known)> = known
            .iter_mut()
            .filter(|(id, k)| k.place.is_some() && !wanted.contains(id))
            .map(|(_, k)| (k.heat / k.units.max(1) as f32, k))
            .collect();
        least.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (_, k) in least {
            if need == 0 {
                break;
            }
            need = need.saturating_sub(u64::from(k.units) * UNIT);
            if let Some(shadow) = k.shadow.upgrade() {
                shadow.near.is.store(KEPT, Ordering::Release);
            }
            gone.extend(k.place.take());
        }
    }
    STATS[6].store(without, Ordering::Relaxed);
    // The title's slots back to the copies' own buffers: of those that go, or of
    // all while they are not shown.
    for place in &gone {
        place.state.store(LEAVING, Ordering::SeqCst);
    }
    let hidden: HashSet<u32> = if was_shown && !is_shown {
        known.values().filter_map(|k| Some(k.place.as_ref()?.id)).collect()
    } else {
        HashSet::new()
    };
    drop(table);
    if !gone.is_empty() || !hidden.is_empty() {
        let mut ids: HashSet<u32> = gone.iter().map(|p| p.id).collect();
        ids.extend(hidden);
        let back = crate::descriptor::near_back(&ids);
        STATS[5].fetch_add(back, Ordering::Relaxed);
        STATS[1].fetch_add(gone.len() as u64, Ordering::Relaxed);
        // Lists that run may have read them through such a slot; places are kept
        // as they should be until then.
        for place in gone {
            crate::host::retire(place);
        }
    }
}

/// What a submission puts into places ahead of its lists.
#[derive(Default)]
pub(crate) struct Puts {
    /// Offsets that take title memory's bytes.
    pub(crate) changed: Vec<(Arc<Place>, Vec<(usize, usize)>)>,
    /// Those filled whole, out of the copy's own buffer.
    pub(crate) fills: Vec<(Arc<Shadow>, Arc<Place>)>,
}

impl Puts {
    pub(crate) fn is_empty(&self) -> bool {
        self.changed.is_empty() && self.fills.is_empty()
    }

    /// Nothing was put in for want of memory: the next submission's turn.
    pub(crate) fn again(&mut self) {
        for (place, ranges) in std::mem::take(&mut self.changed) {
            let mut notes = lock(&place.notes);
            let first = notes.is_empty();
            notes.extend(ranges);
            drop(notes);
            if first {
                lock(&TOUCHED).push(place);
            }
        }
    }

    /// Records the fills, behind what `list` puts into the copies' own buffers
    /// (`written`: whether it did into this one).
    ///
    /// # Safety
    /// An open list of ours.
    pub(crate) unsafe fn fill(&self, list: &ID3D12GraphicsCommandList, written: impl Fn(&Arc<Shadow>) -> bool) {
        if self.fills.is_empty() {
            return;
        }
        let mut before = Vec::with_capacity(self.fills.len());
        for (shadow, place) in &self.fills {
            before.push(D3D12_RESOURCE_BARRIER {
                Type: D3D12_RESOURCE_BARRIER_TYPE_ALIASING,
                Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
                Anonymous: D3D12_RESOURCE_BARRIER_0 {
                    Aliasing: std::mem::ManuallyDrop::new(D3D12_RESOURCE_ALIASING_BARRIER {
                        pResourceBefore: std::mem::ManuallyDrop::new(None),
                        // SAFETY: the same pointer without a count of its own, as barriers are given them.
                        pResourceAfter: unsafe { std::mem::transmute_copy(&place.buffer) },
                    }),
                },
            });
            if written(shadow) {
                before.push(crate::host::transition(&shadow.buffer, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_COPY_SOURCE));
            }
        }
        // SAFETY: the caller's; live buffers of the same width.
        unsafe {
            list.ResourceBarrier(&before);
            for (shadow, place) in &self.fills {
                list.CopyBufferRegion(&place.buffer, 0, &shadow.buffer, 0, shadow.width());
            }
        }
    }
}

/// Ranges in order, those that overlap or touch as one.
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

/// What the submission being prepared puts into places: all that changed since
/// the last, and some more are filled. Its refreshes are done.
pub(crate) fn take() -> Puts {
    if !ON.load(Ordering::Relaxed) {
        return Puts::default();
    }
    let mut puts = Puts::default();
    let touched = std::mem::take(&mut *lock(&TOUCHED));
    for place in touched {
        let ranges = joined(std::mem::take(&mut *lock(&place.notes)));
        STATS[3].fetch_add(ranges.iter().map(|r| (r.1 - r.0) as u64).sum(), Ordering::Relaxed);
        if !ranges.is_empty() {
            puts.changed.push((place, ranges));
        }
    }
    let number = crate::host::submissions().0;
    let mut bytes = 0;
    let mut fills = lock(&FILLS);
    while let Some((_, place)) = fills.front()
        && (bytes == 0 || bytes + place.bytes <= FILL)
    {
        let Some((shadow, place)) = fills.pop_front() else {
            break;
        };
        // (Its copy went, or it is to go before it was filled.)
        let Some(shadow) = shadow.upgrade() else {
            continue;
        };
        bytes += place.bytes;
        place.filled.store(number.max(1), Ordering::Release);
        puts.fills.push((shadow, place));
    }
    STATS[2].fetch_add(bytes, Ordering::Relaxed);
    puts
}

/// For the memory line.
pub(crate) fn line(seconds: f64) -> String {
    let Some((_, bytes)) = ON.load(Ordering::Relaxed).then(heap).flatten() else {
        return "none".into();
    };
    let [made, gone, filled, changed, pointed, back] = std::array::from_fn(|i| STATS[i].swap(0, Ordering::Relaxed));
    let [uses, near, never] = USES.each_ref().map(|c| c.swap(0, Ordering::Relaxed));
    let known = lock(&TABLE).known.as_ref().map_or(0, HashMap::len);
    let share = |n: u64| 100.0 * n as f64 / uses.max(1) as f64;
    let mb = |b: u64| b as f64 / (1 << 20) as f64;
    format!(
        "{} with {:.0} of {:.0} MB; {known} windows known by their uses, {} worth a place had no room at the last look; {made} made, {gone} gone, {:.1} MB a \
         second filled, {:.1} MB a second of changes, {pointed} of the title's slots pointed at them and {back} back; of what draws read of title memory in the \
         PC's memory {:.0} % is read there, {:.0} % is of copies that may have no place",
        HELD[0].load(Ordering::Relaxed),
        mb(HELD[1].load(Ordering::Relaxed)),
        mb(*bytes),
        STATS[6].load(Ordering::Relaxed),
        mb(filled) / seconds,
        mb(changed) / seconds,
        share(near),
        share(never)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn room_follows_the_budget() {
        let mb = |n: u64| n << 20;
        // A card of 6 GB; one whose windows have room of their own; one not known.
        assert_eq!(room_for(None, Some(mb(5187))), mb(259));
        assert_eq!(room_for(None, Some(mb(11229))), 0);
        assert_eq!(room_for(None, Some(mb(1024))), 0);
        assert_eq!(room_for(None, None), 0);
        // What is asked for goes.
        assert_eq!(room_for(Some(100), None), mb(100));
        assert_eq!(room_for(Some(0), Some(mb(5187))), 0);
    }

    #[test]
    fn changes_are_joined() {
        assert_eq!(joined(vec![(64, 128), (0, 16), (16, 32), (100, 200), (300, 301)]), [(0, 32), (64, 200), (300, 301)]);
        assert_eq!(joined(Vec::new()), []);
    }

    fn one(id: u64, units: u32, heat: f32) -> One {
        One { id, units, heat, placed: false, fixed: false }
    }

    /// The most used for their size come first, and what does not fit is passed
    /// over for a smaller one.
    #[test]
    fn the_most_used_for_their_size() {
        let all = [one(1, 64, 64.0), one(2, 1, 10.0), one(3, 8, 4.0), one(4, 1, 0.01)];
        assert_eq!(choose(&all, 100), [2, 1, 3]);
        assert_eq!(choose(&all, 65), [2, 1]);
        assert_eq!(choose(&all, 20), [2, 3]);
        assert_eq!(choose(&all, 0), [0u64; 0]);
    }

    /// Who has a place keeps it against one a little more used, not against one
    /// used much more; for the first seconds against everyone.
    #[test]
    fn places_stay() {
        let there = One { placed: true, ..one(1, 1, 10.0) };
        assert_eq!(choose(&[there, one(2, 1, 14.0)], 1), [1]);
        assert_eq!(choose(&[there, one(2, 1, 16.0)], 1), [2]);
        assert_eq!(choose(&[One { fixed: true, heat: 0.0, ..there }, one(2, 1, 16.0)], 1), [1]);
    }
}
