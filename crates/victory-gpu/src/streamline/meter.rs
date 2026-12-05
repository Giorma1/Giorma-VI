//! What DLSS is given to find a frame's points in the last one (feature `ab`):
//! the motion vectors of every frame, averaged in 40x24 tiles by a small
//! dispatch ahead of the upscaling, and a line with a picture of them for each
//! frame whose vectors are far from those of the frames around it. With wrong
//! ones DLSS finds nothing of the last frame there: what they are of shows the
//! raw picture for one frame.

use std::sync::{Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_R16G16_FLOAT, DXGI_FORMAT_R16G16_TYPELESS};

use super::{MOTION, Textures, plan};

/// `VICTORY_MOVEMENT=1`.
pub(super) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_MOVEMENT").is_some_and(|v| v == "1"))
}

const TILES: [usize; 2] = [40, 24];
/// Frames kept.
const FRAMES: u64 = 16;
/// A frame is looked at this many upscalings later: it has run by then.
const LATER: u64 = 8;

const SOURCE: &str = r#"
#define RS "RootConstants(num32BitConstants=6, b0), DescriptorTable(SRV(t0)), UAV(u0)"
cbuffer Look : register(b0) { uint2 size; float2 scale; uint at; uint number; };
Texture2D<float2> motion : register(t0);
RWByteAddressBuffer found : register(u0);
[RootSignature(RS)]
[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    uint2 from = id.xy * size / uint2(40u, 24u), to = (id.xy + 1u) * size / uint2(40u, 24u);
    float sum = 0.0, most = 0.0;
    uint n = 0u, bad = 0u;
    for (uint y = from.y; y < to.y; y += 2u) {
        for (uint x = from.x; x < to.x; x += 2u) {
            float2 m = motion.Load(int3(x, y, 0)) * scale;
            n++;
            if ((asuint(m.x) & 0x7f800000u) == 0x7f800000u || (asuint(m.y) & 0x7f800000u) == 0x7f800000u) { bad++; continue; }
            float l = length(m);
            sum += l;
            most = max(most, l);
        }
    }
    found.Store4(at + (id.y * 40u + id.x) * 16u, uint4(asuint(sum / float(max(n, 1u))), asuint(most), bad, number));
}
"#;

struct Meter {
    root: ID3D12RootSignature,
    pso: ID3D12PipelineState,
    views: ID3D12DescriptorHeap,
    step: usize,
    _found: ID3D12Resource,
    gpu: u64,
    at: usize,
}

// SAFETY: D3D12 objects are free-threaded; the mapping is only read.
unsafe impl Send for Meter {}
// SAFETY: as above.
unsafe impl Sync for Meter {}

const FRAME_BYTES: usize = TILES[0] * TILES[1] * 16;

fn meter() -> Option<&'static Meter> {
    static METER: OnceLock<Option<Meter>> = OnceLock::new();
    METER
        .get_or_init(|| {
            let host = crate::host::host()?;
            let code = crate::host::compile(SOURCE, windows::core::s!("main"), windows::core::s!("cs_5_1")).ok()?;
            let (found, at) = host.shared_buffer_now(FRAMES * FRAME_BYTES as u64)?;
            // SAFETY: plain creations; the root signature is inside the code.
            unsafe {
                let root: ID3D12RootSignature = host.device.CreateRootSignature(0, &code).ok()?;
                let pso: ID3D12PipelineState = host
                    .device
                    .CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
                        pRootSignature: std::mem::transmute_copy(&root),
                        CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
                        ..Default::default()
                    })
                    .ok()?;
                let kind = D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV;
                let views: ID3D12DescriptorHeap = host
                    .device
                    .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                        Type: kind,
                        NumDescriptors: FRAMES as u32,
                        Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                        ..Default::default()
                    })
                    .ok()?;
                let step = host.device.GetDescriptorHandleIncrementSize(kind) as usize;
                let gpu = found.GetGPUVirtualAddress();
                Some(Meter { root, pso, views, step, _found: found, gpu, at: at as usize })
            }
        })
        .as_ref()
}

/// One upscaling: its number, when it was recorded (seconds since 1970), the
/// jitter, the title's reset and the title's time for the frame.
#[derive(Clone, Copy, Default)]
struct Frame {
    number: u64,
    when: f64,
    jitter: [f32; 2],
    reset: bool,
    ms: f32,
}

struct Tile {
    mean: f32,
    most: f32,
    bad: u32,
}

static KEPT: Mutex<(u64, [Frame; FRAMES as usize])> =
    Mutex::new((0, [Frame { number: 0, when: 0.0, jitter: [0.0; 2], reset: false, ms: 0.0 }; FRAMES as usize]));

/// Records the look at this upscaling's motion vectors into the open `list` (whose
/// heaps, root signature and pipeline are other ones after it), and reads the
/// one of some frames ago.
pub(super) fn look(list: &ID3D12GraphicsCommandList, textures: &Textures, camera: &plan::Camera, frame_ms: f32) {
    let (Some(host), Some(meter), Some((motion, _))) = (crate::host::host(), meter(), &textures[MOTION]) else {
        return;
    };
    // SAFETY: a live texture.
    let format = unsafe { motion.GetDesc() }.Format;
    if format != DXGI_FORMAT_R16G16_FLOAT && format != DXGI_FORMAT_R16G16_TYPELESS {
        return;
    }
    let number = {
        let mut kept = KEPT.lock().unwrap_or_else(|e| e.into_inner());
        kept.0 += 1;
        let number = kept.0;
        let when = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |t| t.as_secs_f64());
        kept.1[(number % FRAMES) as usize] = Frame { number, when, jitter: camera.jitter, reset: camera.reset, ms: frame_ms };
        number
    };
    let slot = (number % FRAMES) as usize;
    let size = camera.motion_size();
    let scale = camera.motion_scale;
    let at = (slot * FRAME_BYTES) as u32;
    let constants = [size[0], size[1], scale[0].to_bits(), scale[1].to_bits(), at, number as u32];
    // SAFETY: an open list; a slot of our heap that ran long ago; objects that live
    // as long as the process.
    unsafe {
        let cpu = D3D12_CPU_DESCRIPTOR_HANDLE { ptr: meter.views.GetCPUDescriptorHandleForHeapStart().ptr + slot * meter.step };
        let gpu = D3D12_GPU_DESCRIPTOR_HANDLE { ptr: meter.views.GetGPUDescriptorHandleForHeapStart().ptr + (slot * meter.step) as u64 };
        host.device.CreateShaderResourceView(
            motion,
            Some(&D3D12_SHADER_RESOURCE_VIEW_DESC {
                Format: DXGI_FORMAT_R16G16_FLOAT,
                ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
                Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 { Texture2D: D3D12_TEX2D_SRV { MipLevels: 1, ..Default::default() } },
            }),
            cpu,
        );
        list.SetDescriptorHeaps(&[Some(meter.views.clone())]);
        list.SetComputeRootSignature(&meter.root);
        list.SetPipelineState(&meter.pso);
        list.SetComputeRoot32BitConstants(0, constants.len() as u32, constants.as_ptr().cast(), 0);
        list.SetComputeRootDescriptorTable(1, gpu);
        list.SetComputeRootUnorderedAccessView(2, meter.gpu);
        list.Dispatch(TILES[0] as u32 / 8, TILES[1] as u32 / 8, 1);
    }
    if number > LATER + 2 {
        read(meter, number - LATER);
    }
}

fn tiles(meter: &Meter, number: u64) -> Option<Vec<Tile>> {
    let from = meter.at + (number % FRAMES) as usize * FRAME_BYTES;
    (0..TILES[0] * TILES[1])
        .map(|i| {
            // SAFETY: inside the mapped buffer.
            let [mean, most, bad, of] = unsafe { ((from + i * 16) as *const [u32; 4]).read_volatile() };
            (of == number as u32).then_some(Tile { mean: f32::from_bits(mean), most: f32::from_bits(most), bad })
        })
        .collect()
}

/// A tile's character: 0 for less than a quarter of a point, one more for each
/// doubling; `*` with a number that is none.
fn shown(tile: &Tile) -> char {
    if tile.bad > 0 {
        return '*';
    }
    match tile.mean {
        m if m < 0.25 => '.',
        m => char::from(b'0' + ((m * 4.0).log2() as u8).min(9)),
    }
}

/// Looks at frame `number` beside the ones around it.
fn read(meter: &Meter, number: u64) {
    let [Some(before), Some(now), Some(after)] = [number - 1, number, number + 1].map(|n| tiles(meter, n)) else {
        tracing::warn!(number, "movement: a frame is not there yet");
        return;
    };
    let frame = KEPT.lock().unwrap_or_else(|e| e.into_inner()).1[(number % FRAMES) as usize];
    if frame.number != number {
        return;
    }
    // A tile that moves much more than before and after, or is not a number.
    let jumps = |i: &usize| now[*i].bad > 0 || now[*i].mean > 1.0 + 3.0 * before[*i].mean.max(after[*i].mean);
    // Or one that stands still where it moved before and after.
    let stops = |i: &usize| now[*i].mean * 4.0 + 1.0 < before[*i].mean.min(after[*i].mean);
    let all = 0..TILES[0] * TILES[1];
    let (up, down) = (all.clone().filter(jumps).count(), all.clone().filter(stops).count());
    let mean = |t: &[Tile]| t.iter().map(|t| f64::from(t.mean)).sum::<f64>() / t.len() as f64;
    let most = now.iter().map(|t| t.most).fold(0.0, f32::max);
    let Frame { when, jitter, reset, ms, .. } = frame;
    let means = [mean(&before), mean(&now), mean(&after)];
    if up + down >= 12 || reset {
        let rows: Vec<String> = now
            .chunks(TILES[0])
            .zip(before.chunks(TILES[0]))
            .map(|(now, before)| format!("{}   {}", before.iter().map(shown).collect::<String>(), now.iter().map(shown).collect::<String>()))
            .collect();
        tracing::warn!(
            "movement: upscaling {number} recorded at {when:.3}: {up} tiles of 960 move far more than before and after, {down} far less; means \
             {:.2} {:.2} {:.2} points, most {most:.1}; jitter {jitter:?}, reset {reset}, {ms:.1} ms (before | now)\n{}",
            means[0],
            means[1],
            means[2],
            rows.join("\n")
        );
    } else {
        tracing::info!(
            "movement: upscaling {number} recorded at {when:.3}: {up} up, {down} down; means {:.2} {:.2} {:.2}, most {most:.1}; jitter {:.3} {:.3}, {ms:.1} ms",
            means[0],
            means[1],
            means[2],
            jitter[0],
            jitter[1]
        );
    }
}
