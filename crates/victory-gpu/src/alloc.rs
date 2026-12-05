//! The memory of this program's own lists, tables and boxes
//! (`VICTORY_ALLOC=0`: Windows' heap, as before).
//!
//! Preparing a frame makes and lets go hundreds of thousands of them: steps
//! of lists, ranges, tables of draws, most of them on one thread and gone on
//! another. Windows' heap gives blocks of some KB and more under one lock for
//! the whole process, and takes the pages of those let go back, to give them
//! out again page fault by page fault: 8% of the submitting thread's time, 9%
//! of the threads that translate lists and 12 to 25% of those that clear up
//! behind them (run hall1).
//!
//! Here blocks of a few dozen sizes lie ready in lists of the thread's own,
//! which take no lock and no other thread's cache lines. What is more than a
//! few goes, many at once, to lists all threads share. Blocks of more than
//! [`MOST`] bytes, and those aligned to more than 16, are Windows' as before.
//! What was taken from the system is kept for the next block of that size:
//! the pages are the program's working set, as far as they are used.
//!
//! A block is known by its address: all of them lie in one range of addresses
//! reserved at the start. So either side may be asked at any time, and what
//! cannot be had here comes from Windows.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::UnsafeCell;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU8, AtomicU64, AtomicUsize, Ordering};

use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_NOACCESS, PAGE_READWRITE, VirtualAlloc};

// (`crate::copystat` counts in front of it in diagnostics builds.)
#[cfg(not(feature = "diagnostics"))]
#[global_allocator]
static ALLOC: Own = Own;

pub(crate) struct Own;

/// The biggest block given here.
const MOST: usize = 128 << 10;
/// (Not among the constants of the crate we use.)
const MEM_TOP_DOWN: u32 = 0x10_0000;
/// 16 to 128 bytes in steps of 16, then four sizes to each doubling.
const SIZES: usize = 8 + 4 * 10;
/// The addresses reserved. (Not memory: that is taken as it is needed.)
const RANGE: usize = 64 << 30;
/// Memory is taken from the system by this much, and given to one size by
/// this much (or four blocks of it).
const TAKEN: usize = 1 << 20;
const SLAB: usize = 64 << 10;

const fn size_of_class(class: usize) -> usize {
    if class < 8 {
        (class + 1) * 16
    } else {
        let (doubling, step) = ((class - 8) / 4, (class - 8) % 4);
        (5 + step) << (5 + doubling)
    }
}

const fn class_of(size: usize) -> usize {
    if size <= 128 {
        (size + (size == 0) as usize).div_ceil(16) - 1
    } else {
        let n = size - 1;
        let log = 63 - n.leading_zeros() as usize;
        8 + (log - 7) * 4 + ((n >> (log - 2)) & 3)
    }
}

/// How many blocks go to and come from the shared lists at once. A thread
/// keeps twice as many at most.
const fn many(class: usize) -> usize {
    let n = (32 << 10) / size_of_class(class);
    if n > 64 {
        64
    } else if n == 0 {
        1
    } else {
        n
    }
}

/// A block that is free. The first of a bunch also has the next bunch's
/// address, with this one's count in the bits addresses do not use.
struct Free {
    next: *mut Free,
    more: u64,
}

const COUNT_SHIFT: u32 = 48;

/// Bunches of one size, for any thread.
#[repr(align(128))]
struct Shared(Mutex<u64>);

static SHARED: [Shared; SIZES] = [const { Shared(Mutex::new(0)) }; SIZES];

/// What a thread has ready. (Nothing here is dropped: a thread-local value
/// that is would be noted by the standard library in memory it asks for here.
/// [`thread_ends`] empties it.)
struct Mine {
    first: [*mut Free; SIZES],
    count: [u16; SIZES],
}

thread_local! {
    static MINE: UnsafeCell<Mine> = const { UnsafeCell::new(Mine { first: [std::ptr::null_mut(); SIZES], count: [0; SIZES] }) };
}

/// Where the addresses reserved begin; until then no address lies behind it.
static BASE: AtomicUsize = AtomicUsize::new(1 << 63);
/// 0: not looked at yet, 1: another thread is about to, 2: on, 3: off.
static STATE: AtomicU8 = AtomicU8::new(0);
/// Offsets from [`BASE`]: the next slab, and how far there is memory.
static NEXT: Mutex<(usize, usize)> = Mutex::new((0, 0));
/// Bunches of blocks fetched by threads; blocks of Windows' heap; threads that
/// ended and left what they kept to the others.
static STATS: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

fn ours(at: *mut u8) -> bool {
    (at as usize).wrapping_sub(BASE.load(Ordering::Relaxed)) < RANGE
}

/// Whether blocks are given here. Asked once; nothing here may ask for memory.
#[cold]
fn begin() -> bool {
    if STATE.compare_exchange(0, 1, Ordering::AcqRel, Ordering::Acquire).is_err() {
        // (Meanwhile that thread's blocks are Windows'.)
        return STATE.load(Ordering::Acquire) == 2;
    }
    let mut value = [0u16; 2];
    let name: [u16; 14] = std::array::from_fn(|i| if i < 13 { b"VICTORY_ALLOC"[i] as u16 } else { 0 });
    // SAFETY: a name that ends with zero and room for two characters.
    let len = unsafe { windows_sys::Win32::System::Environment::GetEnvironmentVariableW(name.as_ptr(), value.as_mut_ptr(), 2) };
    let off = len == 1 && value[0] == u16::from(b'0');
    let base = if off {
        std::ptr::null_mut()
    } else {
        // From the top: the low addresses are for what shaders read by
        // address (`crate::upload::reserve_space`) and for the title.
        // SAFETY: addresses anywhere.
        unsafe { VirtualAlloc(std::ptr::null(), RANGE, MEM_RESERVE | MEM_TOP_DOWN, PAGE_NOACCESS) }
    };
    if base.is_null() {
        STATE.store(3, Ordering::Release);
        return false;
    }
    BASE.store(base as usize, Ordering::Release);
    STATE.store(2, Ordering::Release);
    true
}

fn on() -> bool {
    match STATE.load(Ordering::Acquire) {
        2 => true,
        0 => begin(),
        _ => false,
    }
}

/// From here on blocks come from here, or from Windows' heap (`VICTORY_AB`).
#[cfg(feature = "ab")]
pub(crate) fn switch(ours: bool) {
    if BASE.load(Ordering::Acquire) != 1 << 63 {
        STATE.store(if ours { 2 } else { 3 }, Ordering::Release);
    }
}

/// Puts `count` blocks, `first` and those linked behind it, with the shared
/// ones.
///
/// # Safety
/// Free blocks of this class that nothing else refers to.
unsafe fn share(class: usize, first: *mut Free, count: usize) {
    let mut bunches = SHARED[class].0.lock().unwrap_or_else(|e| e.into_inner());
    // SAFETY: the caller's.
    unsafe { (*first).more = *bunches | (count as u64) << COUNT_SHIFT };
    *bunches = first as u64;
}

/// A bunch of blocks: the first, and how many; from other threads' or new.
#[cold]
fn fetch(class: usize) -> Option<(*mut Free, usize)> {
    STATS[0].fetch_add(1, Ordering::Relaxed);
    {
        let mut bunches = SHARED[class].0.lock().unwrap_or_else(|e| e.into_inner());
        if *bunches != 0 {
            let first = *bunches as *mut Free;
            // SAFETY: the first of a bunch in the list.
            let more = unsafe { (*first).more };
            *bunches = more & ((1 << COUNT_SHIFT) - 1);
            return Some((first, (more >> COUNT_SHIFT) as usize));
        }
    }
    let size = size_of_class(class);
    let slab = (4 * size).next_multiple_of(SLAB);
    let at = {
        let mut next = NEXT.lock().unwrap_or_else(|e| e.into_inner());
        if next.0 + slab > RANGE {
            return None;
        }
        let base = BASE.load(Ordering::Acquire);
        if next.0 + slab > next.1 {
            let more = (next.0 + slab - next.1).next_multiple_of(TAKEN);
            // SAFETY: inside the addresses reserved.
            let taken = unsafe { VirtualAlloc((base + next.1) as *const _, more, MEM_COMMIT, PAGE_READWRITE) };
            if taken.is_null() {
                return None;
            }
            next.1 += more;
        }
        let at = base + next.0;
        next.0 += slab;
        at
    };
    // Cut into bunches; the last may be a smaller one.
    let (blocks, bunch) = (slab / size, many(class));
    let mut given = None;
    let mut i = 0;
    while i < blocks {
        let n = bunch.min(blocks - i);
        let first = (at + i * size) as *mut Free;
        for k in 0..n {
            // SAFETY: blocks of the slab, which is this thread's alone until
            // they are shared.
            unsafe {
                let block = (at + (i + k) * size) as *mut Free;
                (*block).next = if k + 1 < n { (at + (i + k + 1) * size) as *mut Free } else { std::ptr::null_mut() };
            }
        }
        if given.is_none() {
            given = Some((first, n));
        } else {
            // SAFETY: `n` linked blocks.
            unsafe { share(class, first, n) };
        }
        i += n;
    }
    given
}

fn take(class: usize) -> *mut u8 {
    MINE.with(|mine| {
        let mine = mine.get();
        // SAFETY: this thread's own, and nothing called here comes back here.
        unsafe {
            let first = (*mine).first[class];
            if !first.is_null() {
                (*mine).first[class] = (*first).next;
                (*mine).count[class] -= 1;
                return first.cast();
            }
            let Some((first, count)) = fetch(class) else {
                return std::ptr::null_mut();
            };
            (*mine).first[class] = (*first).next;
            (*mine).count[class] = (count - 1) as u16;
            first.cast()
        }
    })
}

/// # Safety
/// A block of this class from [`take`] that nothing refers to any more.
unsafe fn give(class: usize, at: *mut u8) {
    MINE.with(|mine| {
        let (mine, at) = (mine.get(), at.cast::<Free>());
        // SAFETY: as in `take`; the block is the caller's to give.
        unsafe {
            (*at).next = (*mine).first[class];
            (*mine).first[class] = at;
            (*mine).count[class] += 1;
            if usize::from((*mine).count[class]) >= 2 * many(class) {
                give_many(mine, class);
            }
        }
    });
}

/// Of the blocks a thread keeps of one size, those given last stay (they are
/// in the processor's caches), the others go to the shared ones.
#[cold]
unsafe fn give_many(mine: *mut Mine, class: usize) {
    let stay = many(class);
    // SAFETY: the thread's own list, of at least `stay` + 1 blocks: the
    // caller has just put the last of 2 * `stay` in.
    unsafe {
        let mut last = (*mine).first[class];
        for _ in 1..stay {
            last = (*last).next;
        }
        let rest = (*last).next;
        (*last).next = std::ptr::null_mut();
        let count = usize::from((*mine).count[class]) - stay;
        (*mine).count[class] = stay as u16;
        share(class, rest, count);
    }
}

/// The thread ends: what it kept goes to the others.
fn thread_ends() {
    MINE.with(|mine| {
        let mine = mine.get();
        for class in 0..SIZES {
            // SAFETY: as in `take`.
            unsafe {
                let (first, count) = ((*mine).first[class], usize::from((*mine).count[class]));
                if first.is_null() {
                    continue;
                }
                (*mine).first[class] = std::ptr::null_mut();
                (*mine).count[class] = 0;
                share(class, first, count);
            }
        }
    });
}

/// The system calls what lies in this section at the end of every thread, in
/// the sections' order: the standard library's, which drops the thread's
/// values, is `.CRT$XLB`.
#[used]
#[unsafe(link_section = ".CRT$XLD")]
static THREAD_ENDS: unsafe extern "system" fn(*mut std::ffi::c_void, u32, *mut std::ffi::c_void) = {
    unsafe extern "system" fn called(_: *mut std::ffi::c_void, why: u32, _: *mut std::ffi::c_void) {
        const DLL_THREAD_DETACH: u32 = 3;
        if why == DLL_THREAD_DETACH {
            STATS[2].fetch_add(1, Ordering::Relaxed);
            thread_ends();
        }
    }
    called
};

// SAFETY: blocks of at least the size asked for, aligned to 16 (the slabs are
// to 64 KiB, and every size is a multiple of 16), each given once until it
// comes back; what is not given here is the system allocator's, and goes back
// to it: the address says whose it is.
unsafe impl GlobalAlloc for Own {
    #[inline]
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if layout.size() <= MOST && layout.align() <= 16 && on() {
            let at = take(class_of(layout.size()));
            if !at.is_null() {
                return at;
            }
        }
        STATS[1].fetch_add(1, Ordering::Relaxed);
        // SAFETY: the caller's.
        unsafe { System.alloc(layout) }
    }

    #[inline]
    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        if ours(at) {
            // SAFETY: the caller gives back what it was given with this layout.
            unsafe { give(class_of(layout.size()), at) };
        } else {
            // SAFETY: the caller's; not one of ours.
            unsafe { System.dealloc(at, layout) };
        }
    }

    #[inline]
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        if layout.size() <= MOST && layout.align() <= 16 {
            // SAFETY: the caller's; a block of that many bytes.
            unsafe {
                let at = self.alloc(layout);
                if !at.is_null() {
                    at.write_bytes(0, layout.size());
                }
                at
            }
        } else {
            STATS[1].fetch_add(1, Ordering::Relaxed);
            // SAFETY: the caller's.
            unsafe { System.alloc_zeroed(layout) }
        }
    }

    #[inline]
    unsafe fn realloc(&self, at: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        if !ours(at) {
            // SAFETY: the caller's; not one of ours.
            return unsafe { System.realloc(at, layout, size) };
        }
        if size <= MOST && class_of(size) == class_of(layout.size()) {
            return at;
        }
        // SAFETY: the caller's: `size` is no more than a layout may have, and
        // the old block holds its layout's bytes until it is given back.
        unsafe {
            let new = self.alloc(Layout::from_size_align_unchecked(size, layout.align()));
            if !new.is_null() {
                std::ptr::copy_nonoverlapping(at, new, layout.size().min(size));
                self.dealloc(at, layout);
            }
            new
        }
    }
}

/// For the memory line: bytes taken from the system for blocks given here,
/// and since the last line the bunches of blocks threads fetched, the blocks
/// that were Windows' heap's, and the threads that ended.
pub(crate) fn totals() -> [u64; 4] {
    let taken = NEXT.lock().unwrap_or_else(|e| e.into_inner()).1 as u64;
    let [fetched, theirs, ended] = STATS.each_ref().map(|s| s.swap(0, Ordering::Relaxed));
    [taken, fetched, theirs, ended]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// (One test's threads take the blocks the other's leave.)
    static ONE: Mutex<()> = Mutex::new(());

    #[test]
    fn every_size_has_the_smallest_class_that_holds_it() {
        assert_eq!(size_of_class(SIZES - 1), MOST);
        for class in 0..SIZES {
            assert!(size_of_class(class).is_multiple_of(16));
            assert!(class == 0 || size_of_class(class) > size_of_class(class - 1));
            assert!(many(class) >= 1 && 2 * many(class) < usize::from(u16::MAX));
        }
        for size in 0..=MOST {
            let class = class_of(size);
            assert!(size_of_class(class) >= size, "{size}");
            assert!(class == 0 || size_of_class(class - 1) < size, "{size}");
        }
    }

    /// Blocks of all sizes made, grown, shrunk and let go on several threads,
    /// many on another than they were made on, and threads that end
    /// meanwhile: each block holds what was put into it until it is let go.
    #[test]
    fn blocks_are_each_threads_own() {
        use std::sync::mpsc::{Receiver, Sender, channel};
        struct Block {
            at: usize,
            size: usize,
            align: usize,
            mark: u8,
        }
        fn layout(b: &Block) -> Layout {
            Layout::from_size_align(b.size, b.align).unwrap()
        }
        fn filled(b: &Block) {
            // SAFETY: the test's block.
            unsafe { (b.at as *mut u8).write_bytes(b.mark, b.size) };
        }
        fn check(b: &Block, bytes: usize) {
            // SAFETY: the test's block.
            let held = unsafe { std::slice::from_raw_parts(b.at as *const u8, bytes) };
            assert!(held.iter().all(|&x| x == b.mark), "a block of {} bytes was written by someone else", b.size);
        }
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let rounds: usize = std::env::var("VICTORY_TEST_ROUNDS").ok().and_then(|v| v.parse().ok()).unwrap_or(40_000);
        const THREADS: usize = 8;
        let (send, take): (Vec<Sender<Block>>, Vec<Receiver<Block>>) = (0..THREADS).map(|_| channel()).unzip();
        let work = |t: usize, take: Receiver<Block>, send: Vec<Sender<Block>>| {
            let mut seed = 0x9E37_79B9_7F4A_7C15u64.wrapping_mul(t as u64 + 1) | 1;
            let mut below = move |n: usize| {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                (seed >> 11) as usize % n
            };
            let mut held: Vec<Block> = Vec::new();
            for round in 0..rounds {
                match below(8) {
                    0..=2 => {
                        let size = match below(12) {
                            0 => 1 + below(MOST + 5000),
                            1 | 2 => 1 + below(9000),
                            _ => 1 + below(400),
                        };
                        let align = [1, 8, 16, 16, 64][below(5)];
                        let mut b = Block { at: 0, size, align, mark: below(256) as u8 };
                        let zeroed = below(4) == 0;
                        // SAFETY: a layout of some bytes.
                        b.at = unsafe { if zeroed { Own.alloc_zeroed(layout(&b)) } else { Own.alloc(layout(&b)) } } as usize;
                        assert!(b.at != 0 && b.at.is_multiple_of(align));
                        if zeroed {
                            let mark = std::mem::replace(&mut b.mark, 0);
                            check(&b, b.size);
                            b.mark = mark;
                        }
                        filled(&b);
                        held.push(b);
                    }
                    3 | 4 if !held.is_empty() => {
                        let b = held.swap_remove(below(held.len()));
                        check(&b, b.size);
                        // SAFETY: given with this layout, and let go here.
                        unsafe { Own.dealloc(b.at as *mut u8, layout(&b)) };
                    }
                    5 if !held.is_empty() => {
                        let i = below(held.len());
                        let b = &mut held[i];
                        let size = if below(2) == 0 { b.size * 2 } else { 1 + below(b.size) };
                        // SAFETY: given with this layout; the new size is no zero.
                        b.at = unsafe { Own.realloc(b.at as *mut u8, layout(b), size) } as usize;
                        assert!(b.at != 0 && b.at.is_multiple_of(b.align));
                        check(b, b.size.min(size));
                        b.size = size;
                        filled(b);
                    }
                    6 if !held.is_empty() => {
                        let b = held.swap_remove(below(held.len()));
                        let _ = send[below(THREADS)].send(b).map_err(|e| {
                            check(&e.0, e.0.size);
                            // SAFETY: as above; that thread is gone.
                            unsafe { Own.dealloc(e.0.at as *mut u8, layout(&e.0)) };
                        });
                    }
                    _ => held.extend(take.try_iter().take(4)),
                }
                if round % 5000 == 4999 {
                    // A thread that ends with blocks ready.
                    std::thread::spawn(|| drop((0..300usize).map(|i| vec![i as u8; i * 7]).collect::<Vec<_>>())).join().unwrap();
                }
            }
            drop(send);
            for b in held.into_iter().chain(take.iter()) {
                check(&b, b.size);
                // SAFETY: as above.
                unsafe { Own.dealloc(b.at as *mut u8, layout(&b)) };
            }
        };
        let work = &work;
        std::thread::scope(|s| {
            for (t, take) in take.into_iter().enumerate() {
                let send = send.clone();
                s.spawn(move || work(t, take, send));
            }
            drop(send);
        });
    }

    /// A thread that ends leaves nothing behind: what it kept is given out
    /// again.
    #[test]
    fn threads_that_end_give_back_what_they_kept() {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        // A size next to nothing else here asks for.
        const SIZE: usize = 77_777;
        let layout = Layout::from_size_align(SIZE, 16).unwrap();
        if !on() {
            return;
        }
        let mut seen = std::collections::HashSet::new();
        for _ in 0..500 {
            let at = std::thread::spawn(move || {
                // SAFETY: a block made and let go.
                unsafe {
                    let at = Own.alloc(layout);
                    Own.dealloc(at, layout);
                    at as usize
                }
            })
            .join()
            .unwrap();
            assert!(ours(at as *mut u8));
            seen.insert(at);
        }
        assert!(seen.len() < 50, "{} blocks for one at a time", seen.len());
    }

    /// `cargo test --release -p victory-gpu --lib -- --ignored --nocapture how_fast`
    #[test]
    #[ignore = "benchmark"]
    fn how_fast() {
        fn run(what: &str, a: &(impl GlobalAlloc + Sync)) {
            for (name, sizes) in [("small", [24usize, 64, 200, 100]), ("middle", [2_000, 6_000, 12_000, 9_000]), ("big", [40_000, 100_000, 70_000, 120_000])] {
                for threads in [1usize, 6] {
                    const N: usize = 200_000;
                    let began = std::time::Instant::now();
                    std::thread::scope(|s| {
                        for _ in 0..threads {
                            s.spawn(|| {
                                let mut held = [std::ptr::null_mut::<u8>(); 64];
                                for i in 0..N {
                                    let layout = Layout::from_size_align(sizes[i % 4], 8).unwrap();
                                    let slot = (i * 7) % 64 / 4 * 4 + i % 4;
                                    // SAFETY: each slot's blocks are of one layout.
                                    unsafe {
                                        if !held[slot].is_null() {
                                            a.dealloc(held[slot], layout);
                                        }
                                        held[slot] = a.alloc(layout);
                                        held[slot].write(1);
                                    }
                                }
                            });
                        }
                    });
                    println!("{what:8} {name:6} {threads} threads: {:6.0} ns for one made and one let go", began.elapsed().as_nanos() as f64 / N as f64);
                }
            }
        }
        run("Windows", &System);
        run("ours", &Own);
    }
}
