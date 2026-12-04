//! Measuring (builds with the feature `ab`): the waits for earlier shader
//! writes that are recorded into the title's lists, by what asked for them,
//! and how many of them have no work of the list between them and the wait
//! before. `VICTORY_AB` may name `VICTORY_X_<kind>`: then that kind is left
//! out in every other phase, to see what it costs the card. For timing only:
//! without the waits a shader may read what another has not finished writing.

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

/// Who asks for a wait.
#[derive(Clone, Copy)]
pub(crate) enum Wait {
    /// The title's enhanced barriers.
    Groups = 0,
    /// Its pipeline syncs.
    Sync,
    /// Its barriers on buffers.
    Buffers,
    /// Ours, in front of a pass that bounds an indirect execution's arguments.
    Indirect,
}

const KINDS: usize = 4;

static COUNTED: [[AtomicU64; 2]; KINDS] = [const { [const { AtomicU64::new(0) }; 2] }; KINDS];
/// Texture transitions and the commands that carry them.
static MOVED: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// A wait is about to be recorded; `worked`: whether the list did anything
/// since its last one. Whether it is to be left out.
pub(crate) fn left_out(kind: Wait, worked: bool) -> bool {
    COUNTED[kind as usize][0].fetch_add(1, Relaxed);
    if !worked {
        COUNTED[kind as usize][1].fetch_add(1, Relaxed);
    }
    match kind {
        Wait::Groups => crate::asked_for!("VICTORY_X_GROUPS"),
        Wait::Sync => crate::asked_for!("VICTORY_X_SYNC"),
        Wait::Buffers => crate::asked_for!("VICTORY_X_BUFFERS"),
        Wait::Indirect => crate::asked_for!("VICTORY_X_INDIRECT"),
    }
}

/// The title moves `n` textures from state to state in one command.
pub(crate) fn moved(n: usize) {
    if n > 0 {
        MOVED[0].fetch_add(n as u64, Relaxed);
        MOVED[1].fetch_add(1, Relaxed);
    }
}

/// For the frame-rate line.
pub(crate) fn line(frames: f64) {
    let of = |a: &AtomicU64| a.swap(0, Relaxed) as f64 / frames;
    let [groups, sync, buffers, indirect] = std::array::from_fn(|i| {
        let [n, idle] = [0, 1].map(|j| of(&COUNTED[i][j]));
        format!("{n:.0} ({idle:.0} with nothing before them)")
    });
    tracing::info!(
        "waits for earlier shader writes in the title's lists per frame: {groups} by enhanced barriers, {sync} by pipeline syncs, \
         {buffers} by barriers on buffers, {indirect} in front of passes that bound arguments; {:.0} textures moved by {:.0} barriers",
        of(&MOVED[0]),
        of(&MOVED[1]),
    );
}
