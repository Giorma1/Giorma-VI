//! What crosses the bus between the PC's memory and the card (a test run by
//! hand): the driver's own counters beside small pieces of work that each do
//! one thing.
//! `cargo test --locked --release -p victory-gpu --features ab --lib bus_probe -- --ignored --nocapture`

use crate::tiled_probe::{Rig, buffer_desc};
use std::sync::atomic::{AtomicBool, Ordering};
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

/// The driver's counters (`nvml.dll`).
struct Bus {
    throughput: unsafe extern "C" fn(*mut std::ffi::c_void, u32, *mut u32) -> i32,
    card: usize,
}

impl Bus {
    fn new() -> Option<Bus> {
        use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
        let dll: Vec<u16> = "nvml.dll".encode_utf16().chain([0]).collect();
        // SAFETY: NUL-terminated names, System32 only; the exports have these
        // signatures.
        unsafe {
            let module = LoadLibraryExW(dll.as_ptr(), std::ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
            if module.is_null() {
                return None;
            }
            let export = |name: &std::ffi::CStr| GetProcAddress(module, name.as_ptr().cast());
            let init: unsafe extern "C" fn() -> i32 = std::mem::transmute(export(c"nvmlInit_v2")?);
            let handle: unsafe extern "C" fn(u32, *mut *mut std::ffi::c_void) -> i32 =
                std::mem::transmute(export(c"nvmlDeviceGetHandleByIndex_v2")?);
            let throughput = std::mem::transmute::<
                unsafe extern "system" fn() -> isize,
                unsafe extern "C" fn(*mut std::ffi::c_void, u32, *mut u32) -> i32,
            >(export(c"nvmlDeviceGetPcieThroughput")?);
            let mut card = std::ptr::null_mut();
            (init() == 0 && handle(0, &mut card) == 0).then_some(Bus { throughput, card: card as usize })
        }
    }

    /// MB a second to the card and from it, while `work` runs.
    fn during(&self, work: impl FnOnce()) -> (f64, f64) {
        let over = AtomicBool::new(false);
        std::thread::scope(|s| {
            let looking = s.spawn(|| {
                let (mut sums, mut n) = ([0f64; 2], 0.0);
                while !over.load(Ordering::Relaxed) {
                    for (way, sum) in sums.iter_mut().enumerate() {
                        let mut kb = 0;
                        // SAFETY: the export, with the card's handle.
                        unsafe { (self.throughput)(self.card as *mut _, way as u32, &mut kb) };
                        *sum += f64::from(kb) / 1000.0;
                    }
                    n += 1.0;
                }
                (sums[1] / n, sums[0] / n)
            });
            work();
            over.store(true, Ordering::Relaxed);
            looking.join().unwrap()
        })
    }
}

const SHADERS: &str = r#"
#define RS "RootConstants(num32BitConstants=8, b0), SRV(t0), UAV(u0), CBV(b1), DescriptorTable(SRV(t0, space=1, numDescriptors=1000000))"
cbuffer Part : register(b0) { uint mask; uint loops; uint seed; uint many; uint spread; uint3 rest; };
cbuffer Known : register(b1) { float4 known[4096]; };
ByteAddressBuffer from : register(t0);
RWByteAddressBuffer to : register(u0);
ByteAddressBuffer all[1000000] : register(t0, space1);
uint mix(uint x) { x ^= x >> 16; x *= 0x7feb352d; x ^= x >> 15; x *= 0x846ca68b; return x ^ (x >> 16); }
// All of it, dword after dword.
[RootSignature(RS)] [numthreads(64, 1, 1)]
void walk(uint3 id : SV_DispatchThreadID) {
    uint sum = 0;
    for (uint i = 0; i < loops; i++) sum += from.Load(((id.x + i * many) * 4) & mask);
    if (sum == 0x12345678) to.Store(0, sum);
}
// Anywhere in it.
[RootSignature(RS)] [numthreads(64, 1, 1)]
void jump(uint3 id : SV_DispatchThreadID) {
    uint sum = 0;
    for (uint i = 0; i < loops; i++) sum += from.Load(mix(id.x * loops + i + seed) & mask & ~3);
    if (sum == 0x12345678) to.Store(0, sum);
}
[RootSignature(RS)] [numthreads(64, 1, 1)]
void constants(uint3 id : SV_DispatchThreadID) {
    float4 sum = 0;
    for (uint i = 0; i < loops; i++) sum += known[(id.x * spread + i) & 4095];
    if (sum.x == 1.25) to.Store(0, 1);
}
// A buffer picked by its number in the heap, out of `many`.
[RootSignature(RS)] [numthreads(64, 1, 1)]
void picked(uint3 id : SV_DispatchThreadID) {
    uint sum = 0;
    for (uint i = 0; i < loops; i++) {
        uint n = mix(id.x * loops * spread + i + seed) % many;
        sum += all[NonUniformResourceIndex(n)].Load((n & 255) * 4);
    }
    if (sum == 0x12345678) to.Store(0, sum);
}
"#;

struct Probe {
    rig: Rig,
    bus: Bus,
    root: ID3D12RootSignature,
    passes: Vec<(&'static str, ID3D12PipelineState)>,
    out: ID3D12Resource,
}

fn heap(kind: D3D12_HEAP_TYPE) -> D3D12_HEAP_PROPERTIES {
    D3D12_HEAP_PROPERTIES { Type: kind, ..Default::default() }
}

/// The PC's memory as the copies of title memory lie in it.
fn back() -> D3D12_HEAP_PROPERTIES {
    D3D12_HEAP_PROPERTIES {
        Type: D3D12_HEAP_TYPE_CUSTOM,
        CPUPageProperty: D3D12_CPU_PAGE_PROPERTY_WRITE_BACK,
        MemoryPoolPreference: D3D12_MEMORY_POOL_L0,
        ..Default::default()
    }
}

impl Probe {
    fn new() -> Option<Probe> {
        let rig = Rig::new()?;
        let bus = Bus::new()?;
        let passes = [
            ("walk", windows::core::s!("walk")),
            ("jump", windows::core::s!("jump")),
            ("constants", windows::core::s!("constants")),
            ("picked", windows::core::s!("picked")),
        ];
        let mut root: Option<ID3D12RootSignature> = None;
        let mut made = Vec::new();
        for (name, entry) in passes {
            let code = crate::host::compile(SHADERS, entry, windows::core::s!("cs_5_1")).expect(name);
            // SAFETY: the code lives through the calls; the root signature is
            // in it.
            unsafe {
                if root.is_none() {
                    root = Some(rig.device.CreateRootSignature(0, &code).unwrap());
                }
                let desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
                    pRootSignature: std::mem::transmute_copy(root.as_ref().unwrap()),
                    CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
                    ..Default::default()
                };
                made.push((name, rig.device.CreateComputePipelineState(&desc).unwrap()));
            }
        }
        let out = buffer_on(&rig, heap(D3D12_HEAP_TYPE_DEFAULT), 64 << 10);
        Some(Probe { rig, bus, root: root?, passes: made, out })
    }

    fn buffer(&self, properties: D3D12_HEAP_PROPERTIES, bytes: u64) -> ID3D12Resource {
        buffer_on(&self.rig, properties, bytes)
    }

    fn pass(&self, name: &str) -> &ID3D12PipelineState {
        &self.passes.iter().find(|p| p.0 == name).unwrap().1
    }

    /// `record` again and again for some seconds. `data`: MB of data a run
    /// means to read out of the PC's memory, each byte once.
    fn phase(&mut self, name: &str, data: f64, record: impl Fn(&ID3D12GraphicsCommandList)) {
        let Probe { rig, bus, .. } = self;
        for _ in 0..3 {
            rig.run(&record);
        }
        let (mut runs, mut ms) = (0.0, 0.0);
        let began = std::time::Instant::now();
        let (rx, tx) = bus.during(|| {
            while began.elapsed().as_secs_f64() < 2.5 {
                ms += rig.run(&record);
                runs += 1.0;
            }
        });
        let wall = began.elapsed().as_secs_f64();
        println!(
            "{name:<74} {:>8.2} ms a run; to the card {:>8.2} MB a run (data {data:>7.2}), back {:>7.2} MB; {:>6.0} MB/s to it",
            ms / runs,
            rx * wall / runs,
            tx * wall / runs,
            rx
        );
    }
}

fn buffer_on(rig: &Rig, properties: D3D12_HEAP_PROPERTIES, bytes: u64) -> ID3D12Resource {
    let mut made: Option<ID3D12Resource> = None;
    let upload = properties.Type == D3D12_HEAP_TYPE_UPLOAD;
    let desc = D3D12_RESOURCE_DESC {
        Flags: if upload { D3D12_RESOURCE_FLAG_NONE } else { D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS },
        ..buffer_desc(bytes)
    };
    let state = if upload { D3D12_RESOURCE_STATE_GENERIC_READ } else { D3D12_RESOURCE_STATE_COMMON };
    // SAFETY: plain creation.
    unsafe { rig.device.CreateCommittedResource(&properties, D3D12_HEAP_FLAG_NONE, &desc, state, None, &mut made) }.unwrap();
    made.unwrap()
}

fn wait() -> D3D12_RESOURCE_BARRIER {
    D3D12_RESOURCE_BARRIER { Type: D3D12_RESOURCE_BARRIER_TYPE_UAV, ..Default::default() }
}

/// What a pass is given: `mask`, `loops`, `seed`, `many`, `spread`.
struct Given([u32; 8]);

impl Given {
    fn new(mask: u32, loops: u32, seed: u32, many: u32, spread: u32) -> Given {
        Given([mask, loops, seed, many, spread, 0, 0, 0])
    }
}

#[test]
#[ignore = "on the card: what crosses the bus"]
fn what_crosses_the_bus() {
    let Some(mut p) = Probe::new() else {
        println!("no such card, or no counters");
        return;
    };
    const MB: u64 = 1 << 20;
    const BIG: u64 = 64 * MB;
    let pc = p.buffer(back(), BIG);
    let upload = p.buffer(heap(D3D12_HEAP_TYPE_UPLOAD), BIG);
    let card = p.buffer(heap(D3D12_HEAP_TYPE_DEFAULT), BIG);
    for b in [&pc, &upload] {
        // SAFETY: memory the CPU maps, whole.
        unsafe {
            let mut at = std::ptr::null_mut();
            b.Map(0, None, Some(&mut at)).unwrap();
            std::slice::from_raw_parts_mut(at.cast::<u32>(), (BIG / 4) as usize).iter_mut().enumerate().for_each(|(i, w)| *w = i as u32);
        }
    }
    // SAFETY (here and below): live buffers, lists open, inside the buffers.
    let gpu = |b: &ID3D12Resource| unsafe { b.GetGPUVirtualAddress() };
    let (pc_at, upload_at, card_at, out_at) = (gpu(&pc), gpu(&upload), gpu(&card), gpu(&p.out));
    p.rig.run(|l| unsafe { l.CopyBufferRegion(&card, 0, &pc, 0, BIG) });

    // A heap of a million views of buffers in the card's memory.
    const VIEWS: u32 = 1_000_000;
    let views: ID3D12DescriptorHeap = unsafe {
        p.rig
            .device
            .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
                NumDescriptors: VIEWS,
                Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                NodeMask: 0,
            })
            .unwrap()
    };
    let (start, step) = unsafe {
        (views.GetCPUDescriptorHandleForHeapStart().ptr, p.rig.device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV) as usize)
    };
    let began = std::time::Instant::now();
    for i in 0..VIEWS {
        let desc = D3D12_SHADER_RESOURCE_VIEW_DESC {
            Format: DXGI_FORMAT_R32_TYPELESS,
            ViewDimension: D3D12_SRV_DIMENSION_BUFFER,
            Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
            Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                Buffer: D3D12_BUFFER_SRV {
                    // (All look at the same 64 KB: what is read through them
                    // is in the card's caches.)
                    FirstElement: u64::from(i % 1024) * 4,
                    NumElements: 4096,
                    StructureByteStride: 0,
                    Flags: D3D12_BUFFER_SRV_FLAG_RAW,
                },
            },
        };
        unsafe {
            p.rig.device.CreateShaderResourceView(&card, Some(&desc), D3D12_CPU_DESCRIPTOR_HANDLE { ptr: start + i as usize * step });
        }
    }
    println!("{VIEWS} views of {step} bytes made in {:.0} ms", began.elapsed().as_secs_f64() * 1000.0);
    let table = unsafe { views.GetGPUDescriptorHandleForHeapStart() };
    let heaps = [Some(views.clone())];

    let root = p.root.clone();
    let set = move |l: &ID3D12GraphicsCommandList, pass: &ID3D12PipelineState, src: u64, known: u64, given: &Given| unsafe {
        l.SetDescriptorHeaps(&heaps);
        l.SetComputeRootSignature(&root);
        l.SetPipelineState(pass);
        l.SetComputeRoot32BitConstants(0, 8, given.0.as_ptr().cast(), 0);
        l.SetComputeRootShaderResourceView(1, src);
        l.SetComputeRootUnorderedAccessView(2, out_at);
        l.SetComputeRootConstantBufferView(3, known);
        l.SetComputeRootDescriptorTable(4, table);
    };
    let [walk, jump, constants, picked] = ["walk", "jump", "constants", "picked"].map(|n| p.pass(n).clone());
    let mb = |bytes: u64| bytes as f64 / 1e6;

    p.phase("nothing", 0.0, |_| ());
    p.phase("64 MB copied to the card, the PC's memory read by the CPU too", mb(BIG), |l| unsafe { l.CopyBufferRegion(&card, 0, &pc, 0, BIG) });
    p.phase("64 MB copied to the card, upload memory", mb(BIG), |l| unsafe { l.CopyBufferRegion(&card, 0, &upload, 0, BIG) });
    p.phase("64 MB copied back from the card", 0.0, |l| unsafe { l.CopyBufferRegion(&pc, 0, &card, 0, BIG) });

    // 4096 groups of 64 threads, 64 loads each: every dword once.
    let groups = 4096u32;
    let all = Given::new(BIG as u32 - 1, 64, 0, groups * 64, 0);
    for (name, at, data) in [("the PC's memory", pc_at, BIG), ("upload memory", upload_at, BIG), ("the card's memory", card_at, 0)] {
        p.phase(&format!("shaders read 64 MB once, dword after dword: {name}"), mb(data), |l| {
            set(l, &walk, at, card_at, &all);
            unsafe { l.Dispatch(groups, 1, 1) };
        });
    }
    // A million dwords anywhere.
    let anywhere = Given::new(BIG as u32 - 1, 16, 0, 0, 0);
    for (name, at) in [("the PC's memory", pc_at), ("upload memory", upload_at), ("the card's memory", card_at)] {
        p.phase(&format!("shaders read a million dwords anywhere in 64 MB: {name}"), 4.2, |l| {
            set(l, &jump, at, card_at, &anywhere);
            unsafe { l.Dispatch(1024, 1, 1) };
        });
    }
    // The same 64 KB again and again: 200 dispatches, each reads each dword
    // once.
    let small = Given::new((64 << 10) - 1, 16, 0, 1024, 0);
    for (name, at) in [("the PC's memory", pc_at), ("upload memory", upload_at)] {
        for waits in [false, true] {
            let name = format!("the same 64 KB read by 200 dispatches{}: {name}", if waits { ", a wait between them" } else { "" });
            p.phase(&name, 0.065 * 200.0, |l| {
                set(l, &walk, at, card_at, &small);
                for _ in 0..200 {
                    unsafe {
                        l.Dispatch(16, 1, 1);
                        if waits {
                            l.ResourceBarrier(&[wait()]);
                        }
                    }
                }
            });
        }
    }
    // Constants: the same 64 KB; each 64 threads look at 16 others.
    for (name, at) in [("upload memory", upload_at), ("the card's memory", card_at)] {
        for waits in [false, true] {
            let name = format!("200 dispatches read 16 KB of constants{}: {name}", if waits { ", a wait between them" } else { "" });
            p.phase(&name, 0.016 * 200.0, |l| {
                set(l, &constants, card_at, at, &Given::new(0, 16, 0, 0, 16));
                for _ in 0..200 {
                    unsafe {
                        l.Dispatch(1, 1, 1);
                        if waits {
                            l.ResourceBarrier(&[wait()]);
                        }
                    }
                }
            });
        }
    }
    // Other constants each time.
    for (name, at) in [("upload memory", upload_at), ("the card's memory", card_at)] {
        p.phase(&format!("1000 dispatches, each reads 1 KB of constants of its own: {name}"), 1.0, |l| {
            set(l, &constants, card_at, at, &Given::new(0, 1, 0, 0, 1));
            for i in 0..1000u64 {
                unsafe {
                    l.SetComputeRootConstantBufferView(3, at + i * 4096);
                    l.Dispatch(1, 1, 1);
                }
            }
        });
    }
    // Buffers picked by number: a million loads out of the card's memory.
    for many in [16u32, 1024, 16_384, 262_144, VIEWS] {
        p.phase(&format!("a million loads through views picked out of {many}"), 0.0, |l| {
            set(l, &picked, card_at, card_at, &Given::new(0, 16, 0, many, 1));
            unsafe { l.Dispatch(1024, 1, 1) };
        });
    }
    for waits in [false, true] {
        let name = format!("1000 dispatches of 64 threads, 1 load each through 4096 views{}", if waits { ", a wait between them" } else { "" });
        p.phase(&name, 0.0, |l| {
            set(l, &picked, card_at, card_at, &Given::new(0, 1, 0, 4096, 1));
            for i in 0..1000u32 {
                unsafe {
                    l.SetComputeRoot32BitConstant(0, i * 64, 2);
                    l.Dispatch(1, 1, 1);
                    if waits {
                        l.ResourceBarrier(&[wait()]);
                    }
                }
            }
        });
    }
    // What the commands themselves are.
    for waits in [false, true] {
        let name = format!("10000 dispatches that read nothing, root values between{}", if waits { ", a wait between them" } else { "" });
        p.phase(&name, 0.0, |l| {
            set(l, &walk, card_at, card_at, &Given::new(0, 0, 0, 0, 0));
            for i in 0..10_000u32 {
                unsafe {
                    l.SetComputeRoot32BitConstants(0, 5, [0u32, 0, i, 0, 0].as_ptr().cast(), 0);
                    l.SetComputeRootShaderResourceView(1, card_at + u64::from(i) * 16);
                    l.SetComputeRootDescriptorTable(4, D3D12_GPU_DESCRIPTOR_HANDLE { ptr: table.ptr + u64::from(i) * 32 });
                    l.Dispatch(1, 1, 1);
                    if waits {
                        l.ResourceBarrier(&[wait()]);
                    }
                }
            }
        });
    }
}

/// Shaders of a lot of code each, all others: where the card reads their code
/// from once they do not fit its caches.
#[test]
#[ignore = "on the card: what crosses the bus"]
fn where_the_code_is() {
    let Some(mut p) = Probe::new() else {
        println!("no such card, or no counters");
        return;
    };
    const SHADERS: usize = 256;
    const LINES: usize = 700;
    let began = std::time::Instant::now();
    let next = std::sync::atomic::AtomicUsize::new(0);
    let made: Vec<ID3D12PipelineState> = std::thread::scope(|s| {
        let threads: Vec<_> = (0..10)
            .map(|_| {
                s.spawn(|| {
                    let mut made = Vec::new();
                    loop {
                        let n = next.fetch_add(1, Ordering::Relaxed);
                        if n >= SHADERS {
                            return made;
                        }
                        let mut source = String::from(
                            "#define RS \"RootConstants(num32BitConstants=8, b0), SRV(t0), UAV(u0), CBV(b1), DescriptorTable(SRV(t0, space=1, numDescriptors=1000000))\"
                             RWByteAddressBuffer to : register(u0);
[RootSignature(RS)] [numthreads(64, 1, 1)]
void main(uint3 id : SV_DispatchThreadID) {
 float4 a = id.xyzx, b = id.yzxx;
",
                        );
                        for i in 0..LINES {
                            let v = (n * LINES + i) as f32 * 0.37 + 1.5;
                            source += &format!(" a = a * b.yzwx + float4({v}, {}, {}, {}); b = b * a.wxyz + a;
", v + 0.1, v + 0.2, v + 0.3);
                        }
                        source += " if (a.x + b.y == 1.25) to.Store(0, 1);
}
";
                        let code = crate::host::compile(&source, windows::core::s!("main"), windows::core::s!("cs_5_1")).expect("a shader of much code");
                        // SAFETY: the code lives through the call.
                        let pipeline = unsafe {
                            p.rig.device.CreateComputePipelineState::<ID3D12PipelineState>(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
                                pRootSignature: std::mem::transmute_copy(&p.root),
                                CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
                                ..Default::default()
                            })
                        };
                        made.push(pipeline.unwrap());
                    }
                })
            })
            .collect();
        threads.into_iter().flat_map(|t| t.join().unwrap()).collect()
    });
    println!("{} shaders made in {:.1} s", made.len(), began.elapsed().as_secs_f64());
    let code: usize = made
        .iter()
        // SAFETY: a live pipeline.
        .map(|m| unsafe { m.GetCachedBlob().map_or(0, |b| b.GetBufferSize()) })
        .sum();
    println!("the driver's blobs of them: {:.1} MB", code as f64 / 1e6);
    let card = p.buffer(heap(D3D12_HEAP_TYPE_DEFAULT), 1 << 20);
    // SAFETY (here and below): live objects, open lists.
    let (card_at, out_at) = unsafe { (card.GetGPUVirtualAddress(), p.out.GetGPUVirtualAddress()) };
    let root = p.root.clone();
    for (many, waits) in [(1, false), (8, false), (32, false), (SHADERS, false), (1, true), (SHADERS, true)] {
        let name = format!("{SHADERS} dispatches of {many} of the shaders in turn{}", if waits { ", a wait between them" } else { "" });
        p.phase(&name, 0.0, |l| unsafe {
            l.SetComputeRootSignature(&root);
            l.SetComputeRootShaderResourceView(1, card_at);
            l.SetComputeRootUnorderedAccessView(2, out_at);
            l.SetComputeRootConstantBufferView(3, card_at);
            for i in 0..SHADERS {
                l.SetPipelineState(&made[i % many]);
                l.Dispatch(1, 1, 1);
                if waits {
                    l.ResourceBarrier(&[wait()]);
                }
            }
        });
    }
}

/// Buffers without memory of their own, which show pieces of the PC's memory or
/// of the card's: what it costs to make them, to change what they show, and to
/// read through them.
#[test]
#[ignore = "on the card: what moving a buffer's memory costs"]
fn what_moving_costs() {
    let Some(mut p) = Probe::new() else {
        println!("no such card, or no counters");
        return;
    };
    const MB: u64 = 1 << 20;
    const BIG: u64 = 64 * MB;
    const TILE: u64 = 64 << 10;
    let ms = |since: std::time::Instant| since.elapsed().as_secs_f64() * 1000.0;
    let heap_of = |properties, bytes| p.rig.heap(properties, bytes, D3D12_HEAP_FLAG_ALLOW_ONLY_BUFFERS).expect("a heap");
    let (pc_heap, card_heap) = (heap_of(back(), BIG), heap_of(heap(D3D12_HEAP_TYPE_DEFAULT), BIG));
    let (pc, card) = (p.rig.placed(&pc_heap, BIG), p.rig.placed(&card_heap, BIG));
    let (own_pc, own_card) = (p.buffer(back(), BIG), p.buffer(heap(D3D12_HEAP_TYPE_DEFAULT), BIG));
    for b in [&pc, &own_pc] {
        // SAFETY: memory the CPU maps, whole.
        unsafe {
            let mut at = std::ptr::null_mut();
            b.Map(0, None, Some(&mut at)).unwrap();
            std::slice::from_raw_parts_mut(at.cast::<u32>(), (BIG / 4) as usize).iter_mut().enumerate().for_each(|(i, w)| *w = i as u32);
        }
    }
    // SAFETY (here and below): live objects, open lists, inside the buffers.
    p.rig.run(|l| unsafe {
        l.CopyBufferRegion(&card, 0, &pc, 0, BIG);
        l.CopyBufferRegion(&own_card, 0, &pc, 0, BIG);
    });
    let reserved = |bytes: u64| {
        let mut made: Option<ID3D12Resource> = None;
        unsafe { p.rig.device.CreateReservedResource(&buffer_desc(bytes), D3D12_RESOURCE_STATE_COMMON, None, &mut made) }.unwrap();
        made.unwrap()
    };
    let (shows_pc, shows_card, shows_both) = (reserved(BIG), reserved(BIG), reserved(BIG));
    let tiles = (BIG / TILE) as u32;
    p.rig.map(&shows_pc, &[(0, tiles)], &pc_heap, &[0]);
    p.rig.map(&shows_card, &[(0, tiles)], &card_heap, &[0]);
    let odd: Vec<(u32, u32)> = (0..tiles / 2).map(|i| (2 * i + 1, 1)).collect();
    let odd_starts: Vec<u32> = odd.iter().map(|o| o.0).collect();
    p.rig.map(&shows_both, &[(0, tiles)], &pc_heap, &[0]);
    p.rig.map(&shows_both, &odd, &card_heap, &odd_starts);

    // Making small ones.
    const MANY: usize = 2000;
    let began = std::time::Instant::now();
    let small: Vec<ID3D12Resource> = (0..MANY).map(|_| reserved(256 << 10)).collect();
    println!("{MANY} buffers of 256 KB without memory: {:.1} us each", ms(began) * 1000.0 / MANY as f64);
    let began = std::time::Instant::now();
    for (i, s) in small.iter().enumerate() {
        p.rig.map(s, &[(0, 4)], &pc_heap, &[(i as u32 * 4) % tiles]);
    }
    println!("each shown 4 pieces of the PC's memory: {:.1} us each", ms(began) * 1000.0 / MANY as f64);
    let began = std::time::Instant::now();
    p.rig.run(|_| ());
    println!("until the queue has done all that: {:.2} ms", ms(began));
    let began = std::time::Instant::now();
    let placed: Vec<ID3D12Resource> = (0..MANY).map(|i| p.rig.placed_at(&pc_heap, (i as u64 * 4 * TILE) % BIG, 256 << 10)).collect();
    println!("{MANY} buffers of 256 KB placed in a heap: {:.1} us each", ms(began) * 1000.0 / MANY as f64);
    drop(placed);
    drop(small);

    // SAFETY: as above.
    let gpu = |b: &ID3D12Resource| unsafe { b.GetGPUVirtualAddress() };
    let out_at = gpu(&p.out);
    let views: ID3D12DescriptorHeap = unsafe {
        p.rig
            .device
            .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
                NumDescriptors: 1_000_000,
                Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                NodeMask: 0,
            })
            .unwrap()
    };
    let table = unsafe { views.GetGPUDescriptorHandleForHeapStart() };
    let heaps = [Some(views.clone())];
    let root = p.root.clone();
    let set = move |l: &ID3D12GraphicsCommandList, pass: &ID3D12PipelineState, src: u64, given: &Given| unsafe {
        l.SetDescriptorHeaps(&heaps);
        l.SetComputeRootSignature(&root);
        l.SetPipelineState(pass);
        l.SetComputeRoot32BitConstants(0, 8, given.0.as_ptr().cast(), 0);
        l.SetComputeRootShaderResourceView(1, src);
        l.SetComputeRootUnorderedAccessView(2, out_at);
        l.SetComputeRootConstantBufferView(3, src);
        l.SetComputeRootDescriptorTable(4, table);
    };
    let [walk, jump] = ["walk", "jump"].map(|n| p.pass(n).clone());
    let of = [
        ("the PC's memory, a buffer of its own", gpu(&own_pc)),
        ("the PC's memory, placed in a heap", gpu(&pc)),
        ("the PC's memory, shown", gpu(&shows_pc)),
        ("the card's memory, a buffer of its own", gpu(&own_card)),
        ("the card's memory, placed in a heap", gpu(&card)),
        ("the card's memory, shown", gpu(&shows_card)),
        ("every other piece from each, shown", gpu(&shows_both)),
    ];
    let all = Given::new(BIG as u32 - 1, 64, 0, 4096 * 64, 0);
    for (name, at) in of {
        p.phase(&format!("shaders read 64 MB once, dword after dword: {name}"), 67.1, |l| {
            set(l, &walk, at, &all);
            unsafe { l.Dispatch(4096, 1, 1) };
        });
    }
    let anywhere = Given::new(BIG as u32 - 1, 16, 0, 0, 0);
    for (name, at) in of {
        p.phase(&format!("shaders read a million dwords anywhere in 64 MB: {name}"), 4.2, |l| {
            set(l, &jump, at, &anywhere);
            unsafe { l.Dispatch(1024, 1, 1) };
        });
    }

    // Changes between submissions, as the queue comes to them.
    let device = p.rig.device.clone();
    let queue = p.rig.queue.clone();
    const LISTS: usize = 100;
    let lists: Vec<(ID3D12CommandAllocator, ID3D12GraphicsCommandList)> = (0..LISTS)
        .map(|_| unsafe {
            let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).unwrap();
            let l: ID3D12GraphicsCommandList = device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None).unwrap();
            // (About a quarter of a millisecond of the card's.)
            set(&l, &walk, gpu(&own_card), &Given::new(BIG as u32 - 1, 64, 0, 4096 * 64, 0));
            l.Dispatch(4096, 1, 1);
            l.Close().unwrap();
            (allocator, l)
        })
        .collect();
    let target = p.rig.device.clone();
    let others: Vec<ID3D12Resource> = (0..64)
        .map(|_| {
            let mut made: Option<ID3D12Resource> = None;
            unsafe { target.CreateReservedResource(&buffer_desc(4 * MB), D3D12_RESOURCE_STATE_COMMON, None, &mut made) }.unwrap();
            made.unwrap()
        })
        .collect();
    for changes in [0usize, 1, 4, 16, 64, 0] {
        let mut took = Vec::new();
        for round in 0..6u32 {
            use windows::core::Interface;
            let mut calls = 0.0;
            let began = std::time::Instant::now();
            for (_, l) in &lists {
                let at = std::time::Instant::now();
                for other in others.iter().take(changes) {
                    let heap = if round % 2 == 0 { &card_heap } else { &pc_heap };
                    p.rig.map(other, &[(0, 64)], heap, &[0]);
                }
                calls += ms(at);
                unsafe { queue.ExecuteCommandLists(&[Some(l.cast().unwrap())]) };
            }
            p.rig.run(|_| ());
            took.push((ms(began), calls));
        }
        took.sort_by(|a, b| a.0.total_cmp(&b.0));
        let (all, calls) = took[took.len() / 2];
        println!("{LISTS} submissions, {changes:>2} buffers of 4 MB shown other memory before each: {all:>7.2} ms, of it {calls:.2} ms in the calls");
    }
    let began = std::time::Instant::now();
    for (_, l) in &lists {
        use windows::core::Interface;
        for i in 0..4u32 {
            // Single pieces, all in one call.
            let some: Vec<(u32, u32)> = (0..64).map(|t| (t * 2 + i % 2, 1)).collect();
            let starts: Vec<u32> = some.iter().map(|s| s.0).collect();
            p.rig.map(&shows_both, &some, if i < 2 { &card_heap } else { &pc_heap }, &starts);
        }
        unsafe { queue.ExecuteCommandLists(&[Some(l.cast().unwrap())]) };
    }
    p.rig.run(|_| ());
    println!("{LISTS} submissions, 4 calls of 64 single pieces before each: {:.2} ms", ms(began));
}
