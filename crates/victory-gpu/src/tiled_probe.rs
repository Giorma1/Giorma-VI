//! A look at what the card and the driver allow (a test run by hand): whether
//! a buffer without memory of its own can show pieces of the PC's memory and
//! pieces of the card's at once, and what it costs to change which.

use windows::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
use windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_12_0;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC;
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIAdapter1, IDXGIFactory1};
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
use windows::core::Interface;

const TILE: u64 = 64 << 10;
const TILES: u64 = 256;

pub(crate) fn buffer_desc(bytes: u64) -> D3D12_RESOURCE_DESC {
    D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Width: bytes,
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
        ..Default::default()
    }
}

pub(crate) struct Rig {
    pub(crate) device: ID3D12Device,
    queue: ID3D12CommandQueue,
    allocator: ID3D12CommandAllocator,
    list: ID3D12GraphicsCommandList,
    fence: ID3D12Fence,
    at: u64,
    stamps: ID3D12QueryHeap,
    stamps_back: ID3D12Resource,
    stamps_at: *const u64,
    frequency: u64,
}

impl Rig {
    pub(crate) fn new() -> Option<Rig> {
        // SAFETY: plain creation calls, out pointers of our own.
        unsafe {
            let factory: IDXGIFactory1 = CreateDXGIFactory1().ok()?;
            let adapter: IDXGIAdapter1 = (0..8).map_while(|i| factory.EnumAdapters1(i).ok()).find(|a| a.GetDesc1().is_ok_and(|d| d.VendorId == 0x10de))?;
            let mut device: Option<ID3D12Device> = None;
            D3D12CreateDevice(&adapter, D3D_FEATURE_LEVEL_12_0, &mut device).ok()?;
            let device = device?;
            let mut o = D3D12_FEATURE_DATA_D3D12_OPTIONS::default();
            device.CheckFeatureSupport(D3D12_FEATURE_D3D12_OPTIONS, (&raw mut o).cast(), size_of_val(&o) as u32).ok()?;
            println!("tiled resources tier {}, resource heap tier {}", o.TiledResourcesTier.0, o.ResourceHeapTier.0);
            let queue: ID3D12CommandQueue =
                device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_DIRECT, ..Default::default() }).ok()?;
            let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).ok()?;
            let list: ID3D12GraphicsCommandList = device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None).ok()?;
            let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).ok()?;
            let mut stamps: Option<ID3D12QueryHeap> = None;
            device
                .CreateQueryHeap(&D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: 2, NodeMask: 0 }, &mut stamps)
                .ok()?;
            let mut back: Option<ID3D12Resource> = None;
            let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_READBACK, ..Default::default() };
            let desc = D3D12_RESOURCE_DESC { Flags: D3D12_RESOURCE_FLAG_NONE, ..buffer_desc(256) };
            device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_COPY_DEST, None, &mut back).ok()?;
            let back = back?;
            let mut at = std::ptr::null_mut();
            back.Map(0, None, Some(&mut at)).ok()?;
            let frequency = queue.GetTimestampFrequency().ok()?;
            Some(Rig { device, queue, allocator, list, fence, at: 0, stamps: stamps?, stamps_back: back, stamps_at: at.cast(), frequency })
        }
    }

    /// Runs what `record` records and waits: the card's milliseconds.
    pub(crate) fn run(&mut self, record: impl FnOnce(&ID3D12GraphicsCommandList)) -> f64 {
        // SAFETY: our own objects; the allocator is reset once the card is done.
        unsafe {
            self.list.EndQuery(&self.stamps, D3D12_QUERY_TYPE_TIMESTAMP, 0);
            record(&self.list);
            self.list.EndQuery(&self.stamps, D3D12_QUERY_TYPE_TIMESTAMP, 1);
            self.list.ResolveQueryData(&self.stamps, D3D12_QUERY_TYPE_TIMESTAMP, 0, 2, &self.stamps_back, 0);
            self.list.Close().unwrap();
            self.queue.ExecuteCommandLists(&[Some(self.list.cast().unwrap())]);
            self.at += 1;
            self.queue.Signal(&self.fence, self.at).unwrap();
            let event = CreateEventW(None, false, false, None).unwrap();
            self.fence.SetEventOnCompletion(self.at, event).unwrap();
            let waited = WaitForSingleObject(event, 1500);
            let _ = CloseHandle(event);
            self.device.GetDeviceRemovedReason().expect("the device is there");
            assert!(waited == WAIT_OBJECT_0, "the card did not finish");
            self.allocator.Reset().unwrap();
            self.list.Reset(&self.allocator, None).unwrap();
            (*self.stamps_at.add(1) - *self.stamps_at) as f64 * 1000.0 / self.frequency as f64
        }
    }

    fn heap(&self, properties: D3D12_HEAP_PROPERTIES, bytes: u64, flags: D3D12_HEAP_FLAGS) -> windows::core::Result<ID3D12Heap> {
        let desc = D3D12_HEAP_DESC { SizeInBytes: bytes, Properties: properties, Alignment: 0, Flags: flags };
        let mut made: Option<ID3D12Heap> = None;
        // SAFETY: plain creation.
        unsafe { self.device.CreateHeap(&raw const desc, &raw mut made) }?;
        made.ok_or_else(windows::core::Error::empty)
    }

    fn placed(&self, heap: &ID3D12Heap, bytes: u64) -> ID3D12Resource {
        let mut made: Option<ID3D12Resource> = None;
        // SAFETY: plain creation inside the heap.
        unsafe { self.device.CreatePlacedResource(heap, 0, &buffer_desc(bytes), D3D12_RESOURCE_STATE_COMMON, None, &mut made) }.unwrap();
        made.unwrap()
    }

    fn map(&self, of: &ID3D12Resource, at: &[(u32, u32)], heap: &ID3D12Heap, starts: &[u32]) -> f64 {
        let began = std::time::Instant::now();
        let coordinates: Vec<_> =
            at.iter().map(|&(x, _)| D3D12_TILED_RESOURCE_COORDINATE { X: x, Y: 0, Z: 0, Subresource: 0 }).collect();
        let sizes: Vec<_> = at.iter().map(|&(_, n)| D3D12_TILE_REGION_SIZE { NumTiles: n, ..Default::default() }).collect();
        let counts: Vec<u32> = at.iter().map(|&(_, n)| n).collect();
        let flags = vec![D3D12_TILE_RANGE_FLAG_NONE; starts.len()];
        // SAFETY: arrays of the lengths named.
        unsafe {
            self.queue.UpdateTileMappings(
                of,
                at.len() as u32,
                Some(coordinates.as_ptr()),
                Some(sizes.as_ptr()),
                heap,
                starts.len() as u32,
                Some(flags.as_ptr()),
                Some(starts.as_ptr()),
                Some(counts.as_ptr()),
                D3D12_TILE_MAPPING_FLAG_NONE,
            );
        }
        began.elapsed().as_secs_f64() * 1000.0
    }
}

#[test]
#[ignore = "on the card: what the driver allows"]
fn a_buffer_of_pieces_of_both_memories() {
    let Some(mut rig) = Rig::new() else {
        println!("no such card");
        return;
    };
    let bytes = TILES * TILE;
    let back = D3D12_HEAP_PROPERTIES {
        Type: D3D12_HEAP_TYPE_CUSTOM,
        CPUPageProperty: D3D12_CPU_PAGE_PROPERTY_WRITE_BACK,
        MemoryPoolPreference: D3D12_MEMORY_POOL_L0,
        ..Default::default()
    };
    let card = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
    let pc_heap = rig.heap(back, bytes, D3D12_HEAP_FLAG_ALLOW_ONLY_BUFFERS).expect("a heap in the PC's memory");
    let card_heap = rig.heap(card, bytes, D3D12_HEAP_FLAG_ALLOW_ONLY_BUFFERS).expect("a heap on the card");
    let textures = rig.heap(card, bytes, D3D12_HEAP_FLAG_ALLOW_ONLY_NON_RT_DS_TEXTURES);
    println!("a heap for textures: {}", textures.is_ok());
    let pc = rig.placed(&pc_heap, bytes);
    let on_card = rig.placed(&card_heap, bytes);
    let read_back = {
        let mut made: Option<ID3D12Resource> = None;
        let desc = D3D12_RESOURCE_DESC { Flags: D3D12_RESOURCE_FLAG_NONE, ..buffer_desc(bytes) };
        // SAFETY: plain creation.
        unsafe {
            rig.device
                .CreateCommittedResource(
                    &D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_READBACK, ..Default::default() },
                    D3D12_HEAP_FLAG_NONE,
                    &desc,
                    D3D12_RESOURCE_STATE_COPY_DEST,
                    None,
                    &mut made,
                )
                .unwrap();
        }
        made.unwrap()
    };
    let (mut cpu, mut seen) = (std::ptr::null_mut(), std::ptr::null_mut());
    // SAFETY: buffers the CPU may map.
    unsafe {
        pc.Map(0, None, Some(&mut cpu)).unwrap();
        read_back.Map(0, None, Some(&mut seen)).unwrap();
    }
    let (cpu, seen) = (cpu.cast::<u32>(), seen.cast::<u32>());
    let words = (TILE / 4) as usize;
    // SAFETY (here and below): inside the mappings, the card idle.
    let put = |tile: usize, value: u32| unsafe {
        for i in 0..words {
            cpu.add(tile * words + i).write_volatile(value + i as u32);
        }
    };
    (0..TILES as usize).for_each(|t| put(t, t as u32 * 1_000_000));
    let mut made: Option<ID3D12Resource> = None;
    // SAFETY: plain creation.
    let asked = unsafe { rig.device.CreateReservedResource(&buffer_desc(bytes), D3D12_RESOURCE_STATE_COMMON, None, &mut made) };
    println!("a buffer without memory: {asked:?}");
    let tiled = made.expect("a reserved buffer");
    let took = rig.map(&tiled, &[(0, TILES as u32)], &pc_heap, &[0]);
    println!("all {TILES} tiles shown from the PC's memory: {took:.3} ms of the CPU; the device: {:?}", unsafe { rig.device.GetDeviceRemovedReason() });
    let read = |rig: &mut Rig| {
        // SAFETY: live buffers of that size.
        let ms = rig.run(|l| unsafe { l.CopyBufferRegion(&read_back, 0, &tiled, 0, bytes) });
        (0..TILES as usize)
            // SAFETY: inside the mapping; the card has finished.
            .map(|t| unsafe { (seen.add(t * words).read_volatile(), seen.add(t * words + words - 1).read_volatile(), ms) })
            .collect::<Vec<_>>()
    };
    let first = read(&mut rig);
    let right = |t: usize, value: u32, (a, b, _): (u32, u32, f64)| {
        assert_eq!((a, b), (value, value + words as u32 - 1), "tile {t}");
    };
    (0..TILES as usize).for_each(|t| right(t, t as u32 * 1_000_000, first[t]));
    println!("read through it out of the PC's memory: right, {:.2} ms for {} MB", first[0].2, bytes >> 20);
    // The CPU writes, the card reads the new bytes with nothing said.
    put(3, 5_000);
    right(3, 5_000, read(&mut rig)[3]);
    // Every other tile from the card's memory.
    // SAFETY: live buffers of that size.
    rig.run(|l| unsafe { l.CopyBufferRegion(&on_card, 0, &pc, 0, bytes) });
    let odd: Vec<(u32, u32)> = (0..TILES as u32 / 2).map(|i| (2 * i + 1, 1)).collect();
    // (In the card's heap they lie anywhere.)
    let starts: Vec<u32> = odd.iter().map(|o| o.0).collect();
    let took = rig.map(&tiled, &odd, &card_heap, &starts);
    println!("{} single tiles changed to the card's memory: {took:.3} ms of the CPU", odd.len());
    put(5, 77_000);
    put(6, 88_000);
    let mixed = read(&mut rig);
    right(5, 5_000_000, mixed[5]);
    right(6, 88_000, mixed[6]);
    right(3, 5_000, mixed[3]);
    println!("half from each: right, {:.2} ms", mixed[0].2);
    // What the card writes into it through it goes to the memory shown.
    // SAFETY: live buffers of that size.
    rig.run(|l| unsafe { l.CopyBufferRegion(&tiled, 5 * TILE, &pc, 5 * TILE, TILE) });
    right(5, 77_000, read(&mut rig)[5]);
    let all: Vec<(u32, u32)> = (0..TILES as u32).map(|i| (i, 1)).collect();
    let starts: Vec<u32> = (0..TILES as u32).collect();
    let took = rig.map(&tiled, &all, &card_heap, &starts);
    let whole = read(&mut rig);
    println!("all {TILES} from the card's memory: {took:.3} ms of the CPU to change; {:.2} ms to copy out", whole[0].2);
    let took = rig.map(&tiled, &all, &pc_heap, &starts);
    right(6, 88_000, read(&mut rig)[6]);
    println!("and back: {took:.3} ms of the CPU");
    // Pieces of a heap made for textures, behind a buffer.
    if let Ok(textures) = textures {
        let took = rig.map(&tiled, &all, &textures, &starts);
        // SAFETY: live buffers of that size.
        rig.run(|l| unsafe { l.CopyBufferRegion(&tiled, 0, &pc, 0, bytes) });
        put(6, 99_000);
        right(6, 88_000, read(&mut rig)[6]);
        println!("and from a heap made for textures: right ({took:.3} ms)");
    }
}
