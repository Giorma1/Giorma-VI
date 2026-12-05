//! One line on memory every ten seconds, in every build: what the system
//! counts for the card and for the PC's memory shared with it, what the layer
//! holds of each, and what came and went since the line before. A player's log
//! then shows what was full when a run ended (until this line a plain build
//! said nothing of the shared memory, and the runs lost with it full were
//! looked for elsewhere).

use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

/// Buffers and textures the host refused to make since the start.
static REFUSED: AtomicU64 = AtomicU64::new(0);

/// The host refused to make something.
pub(crate) fn refused() {
    REFUSED.fetch_add(1, Relaxed);
}

/// How often the line comes.
const EVERY_MS: u64 = 10_000;

/// Counts that only grow, as they were at the last line.
const GROWING: usize = 23;

fn growing() -> [u64; GROWING] {
    let made = crate::host::MADE.each_ref().map(|c| c.load(Relaxed));
    let kinds = crate::resource::KINDS.each_ref().map(|c| c.load(Relaxed));
    let evicted = crate::resource::SLOT_EVICT.each_ref().map(|c| c.load(Relaxed));
    let [_, _, windows, window_bytes] = crate::shadow::window_totals();
    let [waited, waited_us, mapped, mapped_us] = crate::host::waited_for_memory();
    let windows_made = crate::shadow::windows_made();
    [
        made[0], made[1], made[2], made[3], made[4], made[5], // upload, shared, card: count, bytes
        kinds[2], kinds[3], kinds[4], kinds[5], kinds[6], // textures let go, made again (count, bytes), made
        evicted[0], evicted[4], // of those let go: with their slots; back within two seconds
        windows, window_bytes, // windows let go
        waited, waited_us, mapped, mapped_us,
        windows_made[0], windows_made[1], windows_made[2], windows_made[3], // windows made; of them back soon
    ]
}

/// Called for every presented frame.
pub(crate) fn frame() {
    static LAST: Mutex<(u64, [u64; GROWING])> = Mutex::new((0, [0; GROWING]));
    ballast();
    let now = crate::host::now_ms();
    let Ok(mut last) = LAST.try_lock() else { return };
    if now < last.0 + EVERY_MS {
        return;
    }
    let Some(host) = crate::host::host() else { return };
    let Some([budget, used, shared_budget, shared]) = host.video_memory() else { return };
    let seconds = (now - last.0).max(1) as f64 / 1e3;
    let all = growing();
    let mut since = [0u64; GROWING];
    for (s, (a, b)) in since.iter_mut().zip(all.iter().zip(last.1)) {
        *s = a.saturating_sub(b);
    }
    *last = (now, all);
    drop(last);
    let mb = |bytes: u64| bytes >> 20;
    let each = |n: u64| n as f64 / seconds;
    let [windows, window_bytes, _, _] = crate::shadow::window_totals();
    let kinds = crate::resource::KINDS.each_ref().map(|c| c.load(Relaxed));
    let [textures, small, staging, buffers] = crate::pool::memory();
    let turns = crate::shadow::TURN_STATS.each_ref().map(|c| c.swap(0, Relaxed));
    let [lists, fetched, theirs, ended] = crate::alloc::totals();
    tracing::info!(
        "memory: the card {} of {} MB, shared with the PC {} of {} MB, the PC has {} MB free; textures the title fills: {} alive {} MB; \
         since the last line: {:.0} made a second, {} let go ({} MB, {} of them with their slots), {} made again ({} MB, {} within two \
         seconds of going); windows of title memory: {} alive {} MB, let go {} ({} MB), made {} ({} MB), of them back within 15 seconds {} ({} MB); allocations a second: {:.0} upload ({:.1} MB), \
         {:.0} shared ({:.1} MB), {:.0} card ({:.1} MB), waited {:.0} ms a second to be resident and {:.0} ms to be mapped; blocks, MB and \
         what of it is held: textures {textures:?}, small ones {small:?}, staging {staging:?}, buffers {buffers:?}; {} refused by the host \
         since the start; put into copies by the card, in its turn: {:.0} a second ({:.1} MB), {} without memory, {} waits for them; memory the submissions' sends come from: {} MB; the \
         layer's own lists: {} MB, {:.0} bunches of blocks fetched a second, {:.0} blocks of Windows' heap, {} threads ended",
        mb(used),
        mb(budget),
        mb(shared),
        mb(shared_budget),
        mb(crate::host::available_physical_ram().unwrap_or(0)),
        kinds[0],
        mb(kinds[1]),
        each(since[10]),
        since[6],
        mb(since[7]),
        since[11],
        since[8],
        mb(since[9]),
        since[12],
        windows,
        mb(window_bytes),
        since[13],
        mb(since[14]),
        since[19],
        mb(since[20]),
        since[21],
        mb(since[22]),
        each(since[0]),
        mb(since[1]) as f64 / seconds,
        each(since[2]),
        mb(since[3]) as f64 / seconds,
        each(since[4]),
        mb(since[5]) as f64 / seconds,
        since[16] as f64 / 1e3 / seconds,
        since[18] as f64 / 1e3 / seconds,
        REFUSED.load(Relaxed),
        each(turns[0]),
        mb(turns[1]) as f64 / seconds,
        turns[2],
        turns[3],
        mb(crate::host::sends_alive()),
        mb(lists),
        each(fetched),
        each(theirs),
        ended,
    );
    tracing::info!("title memory the card reads most, in its own memory: {}", crate::near::line(seconds));
}

/// Debugging aid: `VICTORY_BALLAST_MB=<n>[,<seconds>]` holds that much of the
/// PC's memory shared with the card for nothing, from that many seconds after
/// the first frame on (0): what happens when it runs out is then seen in
/// minutes, at any place of the title.
fn ballast() {
    static ASKED: std::sync::OnceLock<Option<(u64, u64)>> = std::sync::OnceLock::new();
    let Some((mb, seconds)) = *ASKED.get_or_init(|| {
        let text = std::env::var("VICTORY_BALLAST_MB").ok()?;
        let (mb, seconds) = text.split_once(',').unwrap_or((&text, "0"));
        Some((mb.trim().parse().ok().filter(|&mb| mb > 0)?, seconds.trim().parse().ok()?))
    }) else {
        return;
    };
    struct Held(#[allow(dead_code)] Vec<windows::Win32::Graphics::Direct3D12::ID3D12Resource>);
    // SAFETY: D3D12 objects are free-threaded; these are only held.
    unsafe impl Send for Held {}
    static HELD: Mutex<Option<Held>> = Mutex::new(None);
    static FIRST: AtomicU64 = AtomicU64::new(0);
    let now = crate::host::now_ms();
    let first = match FIRST.compare_exchange(0, now.max(1), Relaxed, Relaxed) {
        Ok(_) => now,
        Err(first) => first,
    };
    if now < first + seconds * 1000 {
        return;
    }
    let mut held = HELD.lock().unwrap_or_else(|e| e.into_inner());
    if held.is_some() {
        return;
    }
    let Some(host) = crate::host::host() else { return };
    const EACH: u64 = 64 << 20;
    let made: Vec<_> = (0..(mb << 20) / EACH)
        .map_while(|_| {
            let (buffer, data) = host.shared_buffer_now(EACH)?;
            // Touched, as used memory is.
            // SAFETY: the mapping of a buffer of that size.
            unsafe { std::ptr::write_bytes(data, 1, EACH as usize) };
            Some(buffer)
        })
        .collect();
    tracing::warn!(mb = made.len() as u64 * (EACH >> 20), asked_mb = mb, "VICTORY_BALLAST_MB: shared memory held for nothing from here on");
    *held = Some(Held(made));
}
