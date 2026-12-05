//! The title's busy waits for a value in memory, as real waits.
//!
//! Where it must not be late, the title waits for what the card writes at the
//! end of its pipe with `monitorx` and `mwaitx`: the console's processor rests
//! until the line is written. A PC's processor may not have those instructions,
//! and in their place stood a `pause` (`victory_loader`, `console_insn`): one
//! thread of the title's polled such a value, with a processor of its own, for
//! 40 % of the time at the prison guard's door, on a laptop whose twelve all
//! have work to do.
//!
//! What writes such values wakes who waits at their address
//! ([`crate::queue::Written::write`], [`crate::fence::set`]), as it must for the
//! title's own `WaitOnAddress`. So the thread can wait there.

/// As long as a wait lasts at most, in ms: a value somebody else writes, or that
/// is written at another address of the same memory, wakes nobody.
const MOST_MS: u32 = 1;

/// Looks at the value ahead of a wait: one that comes at once is not waited for
/// in Windows (some 5 us).
const LOOKS: u32 = 100;

/// The title's thread has found that the eight bytes at `address` are not yet
/// what it waits for. It looks again when this returns.
pub extern "system" fn value_wait(address: usize) {
    use windows_sys::Win32::System::Threading::WaitOnAddress;
    if !crate::toggled!("VICTORY_VALUE_WAITS") {
        std::hint::spin_loop();
        return;
    }
    // SAFETY: the title reads them ahead of the call and behind it.
    let look = || unsafe { (address as *const u64).read_volatile() };
    let seen = look();
    #[cfg(feature = "ab")]
    let began = std::time::Instant::now();
    for _ in 0..LOOKS {
        std::hint::spin_loop();
        if look() != seen {
            #[cfg(feature = "ab")]
            counts::add(counts::AT_ONCE, began);
            return;
        }
    }
    // SAFETY: eight readable bytes, and eight of ours to compare them with.
    let woken = unsafe { WaitOnAddress(address as *const _, (&raw const seen).cast(), 8, MOST_MS) } != 0;
    #[cfg(feature = "ab")]
    counts::add(
        match (woken, look() != seen) {
            (true, _) => counts::WOKEN,
            (false, true) => counts::MISSED,
            (false, false) => counts::NOT_YET,
        },
        began,
    );
    #[cfg(not(feature = "ab"))]
    let _ = woken;
}

/// Measuring (feature `ab`): how the waits ended.
#[cfg(feature = "ab")]
mod counts {
    use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

    pub(super) const AT_ONCE: usize = 0;
    pub(super) const WOKEN: usize = 1;
    pub(super) const MISSED: usize = 2;
    pub(super) const NOT_YET: usize = 3;
    /// Waits and microseconds.
    static WAITS: [[AtomicU64; 2]; 4] = [const { [const { AtomicU64::new(0) }; 2] }; 4];

    pub(super) fn add(how: usize, began: std::time::Instant) {
        WAITS[how][0].fetch_add(1, Relaxed);
        WAITS[how][1].fetch_add(began.elapsed().as_micros() as u64, Relaxed);
    }

    pub(super) fn take() -> [[u64; 2]; 4] {
        WAITS.each_ref().map(|w| w.each_ref().map(|n| n.swap(0, Relaxed)))
    }
}

/// For the frame-rate line.
#[cfg(feature = "ab")]
pub(crate) fn line(frames: f64) {
    let all = counts::take();
    if all.iter().all(|w| w[0] == 0) {
        return;
    }
    let one = |i: usize| format!("{:.2} in {:.2} ms", all[i][0] as f64 / frames, all[i][1] as f64 / 1000.0 / frames);
    tracing::info!(
        "the title's busy waits for a value, per frame: {} changed at once, {} woken, {} changed and not woken, {} not changed after {MOST_MS} ms",
        one(counts::AT_ONCE),
        one(counts::WOKEN),
        one(counts::MISSED),
        one(counts::NOT_YET)
    );
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

    /// A wait ends with the write that wakes it, and by itself when nobody does.
    #[test]
    fn a_wait_ends_with_the_write() {
        let value: &'static AtomicU64 = Box::leak(Box::new(AtomicU64::new(5)));
        let address = value.as_ptr() as usize;
        let done: &'static AtomicBool = Box::leak(Box::new(AtomicBool::new(false)));
        let waiter = std::thread::spawn(move || {
            let mut waits = 0;
            while value.load(Ordering::Acquire) != 6 {
                super::value_wait(address);
                waits += 1;
            }
            done.store(true, Ordering::Release);
            waits
        });
        std::thread::sleep(std::time::Duration::from_millis(60));
        assert!(!done.load(Ordering::Acquire));
        crate::queue::Written::Value(6).write(address as *mut u8, 8);
        let waits = waiter.join().expect("ended");
        // (It was woken now and then by its limit, and did not poll.)
        assert!((1..2000).contains(&waits), "{waits} waits in 60 ms");
    }
}
