//! How long the card works on our own lists, by its own timestamps
//! (`VICTORY_CARD_SPANS=1`, builds with the feature `ab`): what goes ahead of
//! a submission, the compare behind it, and what is put into the other copies
//! of the same memory. (`super::spans`: whole submissions, the compare among
//! them.)

use std::collections::VecDeque;
use std::sync::Mutex;

use windows::Win32::Graphics::Direct3D12::*;

use super::Host;

/// Lists timed at once.
const MOST: usize = 8192;

pub(super) const SENDS: usize = 0;
pub(super) const COMPARES: usize = 1;
pub(super) const ECHOES: usize = 2;

struct Parts {
    heap: ID3D12QueryHeap,
    back: ID3D12Resource,
    /// The mapped results, two a list.
    data: usize,
    ticks_per_ms: f64,
    next: usize,
    /// Recorded and not read yet: the place and the part.
    open: VecDeque<(usize, usize)>,
    /// Lists, ticks.
    sums: [(u64, u64); 3],
}

// SAFETY: free-threaded objects and a mapping only touched behind the lock.
unsafe impl Send for Parts {}

static PARTS: Mutex<Option<Option<Parts>>> = Mutex::new(None);

/// The list begins: its place among the results, if they are asked for.
pub(super) fn begin(host: &Host, list: &ID3D12GraphicsCommandList) -> Option<usize> {
    if !super::spans::on() {
        return None;
    }
    let mut parts = PARTS.lock().unwrap_or_else(|e| e.into_inner());
    let parts = parts.get_or_insert_with(|| host.make_parts().ok()).as_mut()?;
    let at = parts.next;
    parts.next = (at + 1) % MOST;
    // SAFETY: two results inside the mapping, of a list that landed long ago;
    // the heap holds as many queries.
    unsafe {
        (parts.data as *mut [u64; 2]).add(at).write_volatile([0; 2]);
        list.EndQuery(&parts.heap, D3D12_QUERY_TYPE_TIMESTAMP, 2 * at as u32);
    }
    Some(at)
}

/// It ends, and was of `part`.
pub(super) fn end(list: &ID3D12GraphicsCommandList, at: Option<usize>, part: usize) {
    let Some(at) = at else { return };
    let mut parts = PARTS.lock().unwrap_or_else(|e| e.into_inner());
    let Some(Some(parts)) = parts.as_mut() else { return };
    // SAFETY: as above.
    unsafe {
        list.EndQuery(&parts.heap, D3D12_QUERY_TYPE_TIMESTAMP, 2 * at as u32 + 1);
        list.ResolveQueryData(&parts.heap, D3D12_QUERY_TYPE_TIMESTAMP, 2 * at as u32, 2, &parts.back, 16 * at as u64);
    }
    parts.open.push_back((at, part));
}

impl Host {
    fn make_parts(&self) -> windows::core::Result<Parts> {
        // SAFETY: plain object creation; a read-back buffer is mapped for good.
        unsafe {
            let mut heap: Option<ID3D12QueryHeap> = None;
            let desc = D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: 2 * MOST as u32, NodeMask: 0 };
            self.device.CreateQueryHeap(&desc, &mut heap)?;
            let back = self.read_back_buffer(16 * MOST as u64).ok_or_else(windows::core::Error::empty)?;
            let mut data = std::ptr::null_mut();
            back.Map(0, None, Some(&mut data))?;
            Ok(Parts {
                heap: heap.ok_or_else(windows::core::Error::empty)?,
                back,
                data: data as usize,
                ticks_per_ms: self.queue.GetTimestampFrequency()? as f64 / 1000.0,
                next: 0,
                open: VecDeque::new(),
                sums: [(0, 0); 3],
            })
        }
    }
}

/// For the frame-rate line.
pub(super) fn line(frames: f64) {
    let mut parts = PARTS.lock().unwrap_or_else(|e| e.into_inner());
    let Some(Some(parts)) = parts.as_mut() else { return };
    while let Some(&(at, part)) = parts.open.front() {
        // SAFETY: inside the mapping; the card writes both results at once,
        // the later one last.
        let [start, end] = unsafe { (parts.data as *const [u64; 2]).add(at).read_volatile() };
        if end == 0 {
            // Not run yet (or never: then those behind it say so).
            if parts.open.len() < MOST / 2 {
                break;
            }
        } else if start != 0 && end >= start {
            parts.sums[part].0 += 1;
            parts.sums[part].1 += end - start;
        }
        parts.open.pop_front();
    }
    let sums = std::mem::take(&mut parts.sums);
    let ms = |i: usize| sums[i].1 as f64 / parts.ticks_per_ms / frames;
    let n = |i: usize| sums[i].0 as f64 / frames;
    tracing::info!(
        "our own lists on the card per frame: {:.1} ahead of submissions {:.2} ms, {:.1} compares behind them {:.2} ms, {:.1} copies into \
         the other copies of the same memory {:.2} ms",
        n(SENDS),
        ms(SENDS),
        n(COMPARES),
        ms(COMPARES),
        n(ECHOES),
        ms(ECHOES),
    );
}
