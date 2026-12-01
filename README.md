# VIctory-Didgori

*(formerly VIctory-Lite)*

**VIctory for low-memory PCs: 16 GB of RAM and a 6 GB NVIDIA card.**

The other VIctory forks are developed and measured on desktops with 32-64 GB
of RAM and 12-24 GB cards. On a laptop with 16 GB of RAM and an RTX 2060
Mobile 6 GB the same builds ran at about 3 fps, drew the walls black and
crashed after a few minutes: the card's memory or the memory Windows lets
the card share with the PC ran full. VIctory-Didgori is the work of finding out
why, run by run, and fixing it: code changes where the emulator chose the
wrong GPU or kept memory it did not need, and a launcher with every setting
measured on that machine.

It is a fork of [trustno1-coder/VIctory-NVIDIA](https://github.com/trustno1-coder/VIctory-NVIDIA),
kept close to it, see [Credits](#credits).

This repository holds **no game files**. You need your own copy; see
[docs/asset-policy.md](docs/asset-policy.md).

## Status (2026-11-30)

Measured on **ASUS ROG Zephyrus M15** (Windows 11, Intel i7-10750H 6 cores, **NVIDIA RTX 2060
Mobile 6 GB** with Intel UHD Optimus, **16 GB RAM**, NVMe SSD). Series S
profile, `Play-Lite.cmd` (720p output in a 1920x1080 window, DLSS Quality).

| Loads | Boots | Menu | In-game | FPS prison / open world | Stability |
|---|---|---|---|---|---|
| Yes | Yes | Yes | Yes (prison & open world) | **~13–14 fps** prison, up to 18 in lighter scenes (was ~10) / **~9–13 fps** open world (5–9 fps in busy places or while a new area loads) | Plays without crashing in normal play. Crashes on big scene changes: **loading a save from the pause menu** and **skipping a cutscene that goes from inside a building to the open world** (see Known issues). |

### What's new (2026-11-30, update 2: release `v2026.11.31`)

- **About 30% faster:** the prison goes from ~10 to ~13–14 fps (scripted cell-window
  benchmark: 98.1 → 77.3 ms a frame).
- **Smoother:** fewer big stutters (the slowest 5% of frames: 138 → 84–94 ms).
- **Less waiting inside the emulator:** the CPU and GPU stop and wait for each other
  much less, and the GPU no longer runs a "keep awake" loop, so it runs cooler.
  Code: the submitting thread's locks in `victory-gpu` (`host.rs`, `shadow.rs`,
  `watch.rs`); launcher: `VICTORY_CARD_AWAKE=0`, `VICTORY_PLACED_READS=1`,
  `VICTORY_FILL_TITLE=1`, `VICTORY_FAULT_UNLOCKED=1`, wider submission joining.
- **The window fits the screen:** 1920x1080 (was 2560x1440).
- **Updating from 2026-11-30:** replace the files; `Setup-Lite.cmd` and
  `Build-Pipelines.cmd` are not needed again.

| | Detail |
|---|---|
| First 2-4 minutes of a new scene (textures streaming) | 3-9 fps |
| Card memory (budget 5,187 MB) | peak 4.75 GB |
| Shared GPU memory (budget 7,423 MB with 16 GB of RAM) | 4.1–4.4 GB in the prison; in the open world 3.5-4.7 GB, 7.0 GB peak while a new area loads (7.7 GB and a lost device with the 512 KB grid) |
| Memory the emulator holds | 16.6–17.5 GB in the prison (19.3 GB before upstream's memory stack) |
| Pipelines refused by the driver | 0 (64-lane programs now run on 32-lane NVIDIA waves) |

The same laptop with the upstream settings: about 3 fps in the prison, black
walls, crashes after 2-16 minutes.

Videos of this version on that laptop (update 2, recorded on the laptop itself
with NVIDIA's recorder, which costs about 2 fps; the overlay shows the real fps,
GPU and CPU use; 720p with DLSS Quality, no frame generation):

- [Part 1: Lucia, prison (~13-14 fps, up to 18 in lighter scenes)](https://www.youtube.com/watch?v=AQWisqXGqaM)
- [Part 2: Jason, open world and the boat mission (~9-13 fps)](https://www.youtube.com/watch?v=CH_34JbxYoU)

Before (the first version, 2026-11-28, filmed with a phone):
[Part 1: prison prologue](https://www.youtube.com/watch?v=sAJfiAuPFjY),
[Part 2: open world and the Gone Fishing mission](https://www.youtube.com/watch?v=I-yNB_StpCM).

Compared with VIctory-NVIDIA as shipped, on the same laptop and the same
scripted route (2026-11-28): VIctory-Didgori (then VIctory-Lite) 10.2 fps with 76-97% of the picture
drawn; VIctory-NVIDIA 7.6 fps with 4-17% drawn, the textures waiting for room
its 3 GB render-target reserve keeps on a 6 GB card.

Other PCs: it should run on any PC with 16 GB of RAM and a 6-8 GB RTX card,
and the memory settings do no harm on bigger ones, but only the laptop above
has been tested. Reports are welcome: open an issue with your log and your
hardware.

## What VIctory-Didgori changes

### Code

Each is its own commit:

- (Optimus laptops: VIctory-Didgori first made the device on the high-performance
  adapter so a hybrid laptop does not run on its Intel GPU; upstream now picks
  the card with its own memory, which does the same, and that fix was dropped.)
- **720p output** (`VICTORY_OUTPUT=1280x720`, with `VICTORY_RENDER_SCALE`
  and `VICTORY_UPSCALER`): Belobug's resolution patch, ported. With DLSS on it
  works on the Series S profile, whose FSR4 refuses 720p otherwise. The
  title's render targets shrink: peak card memory 5,154 -> 4,571 MB at the
  same frame rate.
- **Mouse as the camera** (`VICTORY_MOUSE_LOOK=1` with
  `VICTORY_MOUSE_CAPTURE=1`): the title reads only the pad, so the mouse's
  motion becomes the right stick; left button RT, right button LT. The stick
  follows the mouse's speed averaged over 60 ms and any motion is put past the
  dead zone: at 8-10 fps the title reads the pad every 100-120 ms, and the
  motion of the last 8 ms alone was lost. `VICTORY_MOUSE_SENS`,
  `VICTORY_MOUSE_INVERT_Y=1`. The launcher now uses upstream's mouse and
  keyboard (below) and keeps this as the fallback.
- **foxhound 0.2.0-pre.5** ported (readmet3xt-lab/foxhound, newer than
  VIctory-NVIDIA's base): textures the card has no room for are made in the
  PC's memory instead of staying black, fewer copies on the card, THIN bake
  draws. **Mouse and keyboard** from VIctory-NVIDIA (ItsMK1/VIctory-MnK-patches),
  keys in `bindings.ini`.
- **VIctory-NVIDIA's shader translator** (2026-11-29, 72 shader fixes: quad
  reads in divergent flow, whole-wave sections, constant tables, the trees'
  instance culling that showed trees and bushes only up close) and its
  **window reach** at 512 KB (`VICTORY_WINDOW_REACH_KB=512`, 2 MB upstream): a
  mesh bound without a length whose streams began near the end of its window
  read zeros and drew triangles stretched to its origin, the flickering
  shapes. Upstream's whole update was tried too: on 16 GB it held about
  2.3 GB more shared GPU memory and lost the device in 3 of 4 runs, so only
  these parts are taken. Same scene, same frame rate as before (6.8 -> 6.9
  fps), 0.5 GB more shared memory; 21 minutes walking without a crash, peak
  6.1 of 7.4 GB.
- **foxhound v0.8's write faults** (`VICTORY_FAULT_ASK`, `VICTORY_PLANE_PIN`):
  faults no longer ask Windows whether a block another thread opens is
  writable.
- **Shader loops stop after 4,096 rounds** (1,048,576 upstream): the limit
  holds for each entry into a loop, so a loop inside a loop on data not
  mirrored yet ran for billions of rounds and Windows reset the GPU after its
  2 seconds (`dispatch 1x1x1`, found with `VICTORY_D3D12_DRED=1`). Same
  picture and frame rate in the open world.
- **Keys for the title's own controller scheme** (`bindings.ini`): Shift run
  (left stick click), Space jump, Ctrl crouch, R melee, F/E interact, Q cover,
  Tab holster, C look behind, M map. The title drives with the triggers, so
  **V switches to a driving layout** where W accelerates and S brakes/reverses
  (`DriveToggle` in `bindings.ini`).
- **The F1 menu works with `Play-Lite.cmd`**: the menu saved its choices to
  a file no launcher of ours read. `Play-Lite.cmd` now applies it at every
  start, maps its DLSS, picture size and frame-rate cap,
  and SAVE AND RESTART starts it again. The picture sizes are the title's
  own (the patch refuses others).
- **Texture uploads 80 ms a pass** (16 in the base settings): the open world
  fills in about six times faster (4,000 textures left after 4 minutes
  instead of 24,000), and the frame rate goes up (5.2 -> 6.7 fps in a busy
  scene), shared memory 6.0 of 7.4 GB.
- **`VICTORY_TEXTURES_IN_PC_PERCENT`**: the line of shared GPU memory under
  which textures the card has no room for go to the PC's memory (75 as
  foxhound has it).
- **A floor for the stand-in light** (`VICTORY_AMBIENT=<level>+<floor>`, e.g.
  `1.5+0.3`): dark rooms dim instead of black. Off in the launcher.
- **Window eviction under shared-memory pressure** (`VICTORY_WINDOW_EVICT=1`):
  the copies of title memory a slot shows stayed as long as the slot did, and
  in the open world they grew to 5 GB until the PC's memory shared with the
  card ran out. Over 85% of its budget, idle windows shown only by slots a
  draw makes again by itself get those slots put back to null, as upstream's
  slot eviction does for textures; the window then goes and is made anew if
  read again. Forced at 60% for 8 minutes: no crash, no picture fault, same
  frame rate. In the open world it frees little (0-3 MB a pass): the heap's
  per-frame pass over its buffer views holds nearly every window and keeps
  it in use. It stays on as a last guard; the 64 KB window grid (below) is
  what keeps the open world under the line.
- **A larger window** (`VICTORY_WINDOW_SCALE=1.5`): the 720p output in a
  1920x1080 window; the picture is stretched, the render size stays.
- **Submitting-thread and lock-contention fast paths** (`victory-gpu`): fused
  step-span walks, lock-free `has_pending`/`all_copied` checks, 64-way striped
  `Shadow::merging` locks, and non-straggler `wide_each` dispatch, paired with
  `VICTORY_D3D12_DRED=faults`, `VICTORY_CARD_AWAKE=0`, `VICTORY_PLACED_READS=1`,
  `VICTORY_FILL_TITLE=1`, `VICTORY_FAULT_UNLOCKED=1`, and wider submission
  joining (`VICTORY_JOIN_PARTS=16`, `VICTORY_JOIN_LISTS=96`,
  `VICTORY_LATE_WAIT_LISTS=512`), cutting prison scene frame time from 98.1 ms
  to 77.3 ms (~10 → ~13 fps, p95 138 → 84–94 ms).

### Settings

`Play-Lite.cmd` sets each of these; every one was measured in the same
scripted 5-8 minute run against the one before:

| Setting | Why | Measured |
|---|---|---|
| `VICTORY_CARD_ROOM_FOR_TARGETS_MB=1024` | The 3,072 MB kept for render targets is only let go once they reach half of it; at 720p they never do, so textures waited for good with 1 GB of the card free: **black walls** | textures on the card 1.3 -> 1.9 GB, walls textured |
| `VICTORY_TEXTURE_POOL=0` | the pool's 64 MB blocks held shared and card memory | shared GPU memory -1 GB, card -700 MB, no "pooled texture" errors |
| `VICTORY_WINDOW_KB=64`, `VICTORY_WINDOW_TAILS=1` | copies of title memory cut closer to what is read: a window is the PC's memory, all of it, however little of it is read | 4 MiB -> 512 KB: window copies 3.1 -> 2.2 GB. 512 -> 256 -> 128 -> 64 KB (8-minute runs, same frame rate): shared GPU memory on average 4.79 -> 4.50 -> 4.24 -> 4.08 GB, slot windows 2.33 -> 1.66 GB. **In the open world this is what stopped the crash** |
| `VICTORY_OUTPUT=1280x720`, DLSS Quality | smaller render targets, less card time | card -600 MB; DLSS alone 5.7 -> 9.5 fps |
| `VICTORY_TEXTURE_ROOM_PERCENT=90` | room for textures once the above freed it | faster texture loading, card still under 4.8 GB |
| `VICTORY_PIPELINE_LOWEST=0` | pipeline compilers starved at the lowest priority on 6 cores | hundreds of pipelines no longer stuck "being made" |
| `VICTORY_SLOT_EVICT=1`, `VICTORY_ALLOCATOR_TRIM=1`, `VICTORY_BUDGET_PACK=1` | upstream's memory stack (texture slots left unused given back, old command allocators renewed, small buffers packed), on in upstream's own launcher | memory held 19.3 -> 17.5 GB, shared GPU memory peak 6.35 -> 6.1 GB |

Tried and left out: `VICTORY_LEVELS_ON_DEMAND=1` (no gain here), faster
texture staging (`VICTORY_TEXTURE_STAGE_MS=120`: ran the shared GPU memory
out), DLSS Ultra Performance (flicker, slower loading), the renderer ports of
Belobug's fork (`VICTORY_PORT_*`: less CPU time, but the memory they pin
crashed earlier), title memory in place (`VICTORY_INPLACE=1`: only 166
windows, 147 MB, could be opened; the other ~8,900 lie in the title's page
pool, which the host cannot open). For frame rate in the open world (8-minute
scripted runs, two plain runs differ by up to 1 fps): DLSS Performance
(+0.3-1 fps for a much blurrier picture), `VICTORY_FILL_TITLE=1` (the wait
for the card moved to the next read, no gain), `VICTORY_CARD_AWAKE=0` and the
stand-in's air and reflections off (no gain beyond the noise), a release build
without diagnostics (no gain seen in 53 minutes of play).

### What is learned

- On 16 GB of RAM the limit is the **shared GPU memory** (half of the RAM),
  not the RAM itself: the emulator keeps copies of the console's memory there
  for the card. When it runs out the device is lost. Everything that shrinks
  those copies helps more than anything that saves CPU or GPU time.
- On a 6 GB card the emulator's reserves, sized for 12-24 GB cards, starve
  the textures.
- The frame rate in the open world is the card's: it is busy 98% of a
  frame, the title's own commands alone take about 58 ms of it (timed per
  command), and the laptop's card runs at its heat limit (84-85 C, 1,700
  instead of 1,965 MHz) most of the time. Once a frame the emulator also
  waits for the card before it reads memory a shader may have written, so the
  processor and the card take turns for part of the frame.
- The first world load needs every pipeline built ahead
  (`victory.exe warm`); without it most of the world is drawn black while
  hundreds of pipelines compile.

## Quick start (release zip)

1. Download the zip from [Releases](https://github.com/didgori-1121/VIctory-Didgori/releases)
   and put its files into your own dump's folder, beside `game_scarlett_master.exe`.
2. Run `Get-NVIDIA-DLSS.cmd` once (NVIDIA's DLSS files from NVIDIA's GitHub,
   about 70 MB). Without them the game runs at 1080p without DLSS, slower.
3. Run `Setup-Lite.cmd` once: it translates the game's shaders (a few minutes).
4. Run `Play-Lite.cmd` and play until the first scene, then close the game.
5. Run `Build-Pipelines.cmd` once: it builds every pipeline the game uses (up to
   an hour; it goes on where it stopped). Without it most of the world is drawn
   black for minutes while pipelines compile.
6. Play with `Play-Lite.cmd`.

Keys (`bindings.ini`, change them there): WASD move, mouse camera, left/right
mouse shoot/aim, Shift run, Space jump, Ctrl crouch, R melee, F or E
interact/enter vehicle, Q cover, Tab holster, C look behind, M map, Esc pause,
F1 settings. **In a vehicle press V**: W accelerates, S brakes and reverses
(press V again on foot). An Xbox pad works too.

**F1 menu** (in the game): DLSS (Quality, Balanced, Performance, DLAA, off),
the picture size (1280x720, 1664x936, 1920x1080), the frame-rate cap,
fullscreen, the light estimate and the other switches. Left/Right change a
line; SAVE AND RESTART starts the game again with them (the picture size
cannot change while the game runs). What F1 saves is in
`victory-settings.txt` beside `Play-Lite.cmd`; delete it to go back to the
defaults.

The first start of a new build can be black or slow for a few minutes while
your GPU driver builds its shaders; let it finish, the next starts are fast.

**Do not load a save from the pause menu or start a new game from it**: the game starts in your latest
save; loading another one while a world is loaded loses the GPU (see Known
issues). **Do not skip cutscenes that take you from inside a building to the
open world**: let them play.

## Building from source

1. Install Rust (rustup) and Visual Studio's C++ build tools.
2. Build: `cargo build --locked --profile diag -p victory --features diagnostics`
3. Copy `victory.example.toml` to `victory.toml` and set `game_dir` to your own copy.
4. Get NVIDIA's DLSS files once: `Get-NVIDIA-DLSS.cmd` (from NVIDIA's GitHub).
   Without them `Play-Lite.cmd` runs at 1080p without DLSS.
5. Translate the shaders once (a few minutes):
   `target\diag\victory.exe shaders "<your copy>\shaders.rpf" --jobs 6`
6. Play once to the first scene with
   `Play-Lite.cmd "<your copy>\game_scarlett_master.exe"`, close it, then build
   every pipeline the game knows (about an hour on 6 cores; it goes on where it
   stopped): `target\diag\victory.exe warm --jobs 6`
7. Play with `Play-Lite.cmd`. Without a pad: WASD move, mouse or IJKL camera,
   left/right mouse button triggers, Enter A, Backspace B, X/Y, Q/E bumpers,
   Esc menu. An Xbox pad works too.

Logs go to `logs\` next to the launcher. For everything else (the F1 menu,
frame generation, all switches) see
[VIctory-NVIDIA's README](https://github.com/trustno1-coder/VIctory-NVIDIA#readme)
and [docs/](docs/).

## Known issues

### What crashes and what does not (tested on the laptop above)

| Works | Crashes |
|---|---|
| Starting the game (it loads your latest save) | Loading a save from the **pause menu** |
| Playing the prison and the open world, driving, missions | Starting a **new game from the pause menu** |
| Pausing and resuming (4 × 30 s in the prison) | **Skipping a cutscene that goes from inside a building to the open world** |
| Skipping cutscenes that stay in one place | Resuming after a long pause in a **busy open-world spot** (happened once) |
| Letting cutscenes play to the end | |
| The F1 menu, SAVE AND RESTART | |

If it crashes: start `Play-Lite.cmd` again; the game continues from your last save.

- **Loading a save from the pause menu, or starting a new game from it, crashes** (the device is lost), in
  every VIctory build tested, VIctory-NVIDIA as shipped too: the GPU reads the
  old world's memory after it was freed (a page fault "inside freed" in the
  crash data). Start the game in the save you want instead (it starts in the
  latest one).
- **Skipping a cutscene that goes from inside a building to the open world
  crashes the same way**: after its loading screen, the first frame of the open
  world loses the GPU. Skipping cutscenes that stay in one place works. Resuming
  after a long pause in a busy open-world spot crashed once too. All of these
  are the same old bug (big scene changes), the one being worked on next.
- 16 GB of RAM is still tight: the emulator holds 17.5-23 GB, so Windows pages
  to the SSD, and loading a new area is slow for a few minutes. 32 GB helps
  most.
- In the open world the shared GPU memory still reaches 7.0 of 7.4 GB for a
  minute or two while a new area loads; frame rate drops to 3-5 fps then.
- Busy places (the houses by the docks: 6,000-12,000 draws a frame) run at
  5-9 fps. Walls in shade and nights are dark: the stand-in for the
  ray-traced light does not reach them.
- No frame generation: DLSS's needs an RTX 40/50, and MFG Unlocker (F1) did
  not start it on the RTX 2060 here.
- Stretched shapes: the window reach fixes most; a mesh whose streams lie
  more than 512 KB past its window can still show one for a frame.
- No ray tracing, as upstream: a stand-in estimates the indirect light.
- The title's 64-lane compute programs now run on NVIDIA's 32-lane waves
  (upstream, 2026-11-28): no pipeline is refused any more on the RTX 2060.

## Credits

VIctory-Didgori is a small layer on a tree of other people's work; the whole
history is kept in this repository.

- **[VIctory-NVIDIA](https://github.com/trustno1-coder/VIctory-NVIDIA)** by
  trustno1-coder and its contributors: the base of this fork (DLSS, frame
  generation, the F1 menu, NVIDIA fixes).
- **[foxhound](https://github.com/readmet3xt-lab/foxhound)** by readmet3xt-lab:
  VIctory-NVIDIA's base.
- **[VIctory](https://github.com/Marvisak/VIctory)** by Marvisak and its
  contributors: the loader, the runtime services, the Direct3D 12 back end and
  the shader recompiler.
- **Belobug's VIctory-Belobug-AMD**: `crates/victory-loader/src/resolution.rs`
  (the output-size patch) and the adapter choice the Optimus fix follows.
- fxceless's victory-fork, avatarmanz's VIctory-7900XTX, codec-d's cool_fox,
  DexNom's VIctory and the others the upstream READMEs name.
- NVIDIA Streamline, DLSS and Reflex are NVIDIA's; they are loaded at run time
  from a folder you supply and are not part of this repository.
- This fork's changes were developed with
  [Claude Code](https://claude.com/claude-code).

## License

GPL-3.0-or-later, as VIctory. See [LICENSE](LICENSE); the one file that is not
covered is named in [docs/asset-policy.md](docs/asset-policy.md).
