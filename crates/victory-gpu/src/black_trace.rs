//! Diagnostics (`VICTORY_BLACK_TRACE=1`, off by default): breaks down every
//! path that can leave a texture slot null, unmapped, or filled with zeros so
//! stuck black textures can be diagnosed before changing rendering behavior.

use std::collections::HashSet;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};

pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| crate::switch::on("VICTORY_BLACK_TRACE"))
}

static COUNTS: [AtomicU64; 10] = [const { AtomicU64::new(0) }; 10];
static SEEN_AWAY: Mutex<Option<HashSet<u64>>> = Mutex::new(None);
static SEEN_STALE: Mutex<Option<HashSet<u64>>> = Mutex::new(None);
static SEEN_GONE: Mutex<Option<HashSet<u64>>> = Mutex::new(None);
static SEEN_MIRROR: Mutex<Option<HashSet<u64>>> = Mutex::new(None);
static SEEN_NEUTRAL: Mutex<Option<HashSet<u64>>> = Mutex::new(None);
static SEEN_ZERO: Mutex<Option<HashSet<u64>>> = Mutex::new(None);
static SEEN_TOP_ZERO: Mutex<Option<HashSet<u64>>> = Mutex::new(None);

fn take_sample(seen: &Mutex<Option<HashSet<u64>>>, key: u64, cap: usize) -> bool {
    let mut guard = seen.lock().unwrap_or_else(|e| e.into_inner());
    let set = guard.get_or_insert_with(HashSet::new);
    set.len() < cap && set.insert(key)
}

pub(crate) fn note_away(slot: u32, address: u64, first: u32, len: u64, resource: &[u32; 14]) {
    if !on() {
        return;
    }
    if address == 0 {
        COUNTS[0].fetch_add(1, Relaxed);
        return;
    }
    COUNTS[1].fetch_add(1, Relaxed);
    let elsewhere =
        crate::inplace::shown_elsewhere(address as usize & !0xffff, address.saturating_add(len) as usize).len();
    if elsewhere > 0 {
        COUNTS[2].fetch_add(1, Relaxed);
    }
    if take_sample(&SEEN_AWAY, (u64::from(slot) << 40) ^ (address >> 12), 32) {
        tracing::info!(
            slot,
            address = format_args!("{address:#x}"),
            len = format_args!("{len:#x}"),
            first_mip = first,
            elsewhere_blocks = elsewhere,
            w = resource[4],
            h = resource[6],
            layers_mips = format_args!("{:#x}", resource[7]),
            fmt = resource[8],
            "BLACK_TRACE: away unmapped slot"
        );
    }
}

pub(crate) fn note_stale(
    new_slot: u32,
    start: u64,
    end: u64,
    old_start: u64,
    old_end: u64,
    stale_slots: usize,
) {
    if !on() || (start == 0 && old_start == 0) {
        return;
    }
    if start == old_start {
        COUNTS[3].fetch_add(stale_slots as u64, Relaxed);
        return;
    }
    COUNTS[4].fetch_add(stale_slots as u64, Relaxed);
    if take_sample(&SEEN_STALE, start ^ old_start.rotate_left(17), 32) {
        tracing::info!(
            new_slot,
            start = format_args!("{start:#x}"),
            end = format_args!("{end:#x}"),
            old_start = format_args!("{old_start:#x}"),
            old_end = format_args!("{old_end:#x}"),
            stale_slots,
            "BLACK_TRACE: stale neighbour clobber"
        );
    }
}

pub(crate) fn note_gone(slot: u32, key: u64, view_summary: &str) {
    if !on() {
        return;
    }
    COUNTS[5].fetch_add(1, Relaxed);
    if take_sample(&SEEN_GONE, u64::from(slot), 24) {
        tracing::info!(
            slot,
            key = format_args!("{key:#x}"),
            view = view_summary,
            "BLACK_TRACE: slot found unmapped and made null"
        );
    }
}

pub(crate) fn note_mirror_null(site: &'static str, slot: u32, view_summary: &str) {
    if !on() {
        return;
    }
    COUNTS[6].fetch_add(1, Relaxed);
    if take_sample(&SEEN_MIRROR, u64::from(slot), 24) {
        tracing::info!(
            site,
            slot,
            view = view_summary,
            "BLACK_TRACE: texture slot mirrored to null"
        );
    }
}

pub(crate) fn note_neutral_null(dimension: u32) {
    if !on() {
        return;
    }
    COUNTS[7].fetch_add(1, Relaxed);
    if take_sample(&SEEN_NEUTRAL, u64::from(dimension), 8) {
        tracing::info!(dimension, "BLACK_TRACE: non-2D waiting texture given null view");
    }
}

pub(crate) fn note_detile(
    memory: usize,
    first: u32,
    mips: u32,
    on_demand: bool,
    once: bool,
    layout: &victory_formats::texture::Layout,
    tiled: &[u8],
) {
    if !on() || tiled.is_empty() {
        return;
    }
    if tiled.iter().all(|&b| b == 0) {
        COUNTS[8].fetch_add(1, Relaxed);
        if take_sample(&SEEN_ZERO, memory as u64, 24) {
            tracing::info!(
                addr = format_args!("{memory:#x}"),
                bytes = tiled.len(),
                first,
                mips,
                bindless = once,
                desc = ?layout.desc,
                "BLACK_TRACE: detile all zero"
            );
        }
        return;
    }
    if !on_demand && layout.slices == 1 && mips > first + 1 && (first as usize) < layout.mips.len() {
        let mip_start = layout.mips[first as usize].offset as usize;
        let mip_end =
            (if first == 0 { layout.slice_size } else { layout.mips[first as usize - 1].offset }) as usize;
        if mip_start > 0
            && mip_start < mip_end
            && mip_end <= tiled.len()
            && tiled[mip_start..mip_end].iter().all(|&b| b == 0)
            && tiled[..mip_start].iter().any(|&b| b != 0)
        {
            COUNTS[9].fetch_add(1, Relaxed);
            if take_sample(&SEEN_TOP_ZERO, memory as u64, 32) {
                let mip_committed = crate::texture::committed((memory + mip_start) as *const u8, mip_end - mip_start);
                tracing::info!(
                    addr = format_args!("{memory:#x}"),
                    first,
                    mips,
                    mip_start = format_args!("{mip_start:#x}"),
                    mip_end = format_args!("{mip_end:#x}"),
                    mip_committed,
                    bindless = once,
                    desc = ?layout.desc,
                    "BLACK_TRACE: detile top mip zero while tail mips nonzero"
                );
            }
        }
    }
}

pub(crate) fn report() {
    if !on() {
        return;
    }
    let c = COUNTS.each_ref().map(|n| n.load(Relaxed));
    tracing::info!(
        "BLACK_TRACE summary: away(addr0={}, nonzero={}, elsewhere={}) stale(same_start={}, diff_start={}) \
         gone_nulled={} mirror_null_tex={} neutral_non2d_null={} detile(all_zero={}, top_mip_zero={})",
        c[0], c[1], c[2], c[3], c[4], c[5], c[6], c[7], c[8], c[9]
    );
}
