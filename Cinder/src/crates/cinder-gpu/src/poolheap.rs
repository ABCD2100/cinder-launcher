//! The title's alias pool on the host: its resources' host copies share
//! memory where the title has them share physical pages.
//!
//! The title's render targets, the other textures its passes write and its
//! pass-lifetime buffers lie in one reservation, the alias pool, whose
//! address pages show few physical pages: resources whose passes do not
//! overlap are given the same pages.
//! A drive as a Series S had 1,739 MiB of addresses over 360 MiB of pages.
//! A host copy of memory of its own for each resource holds what the
//! addresses come to, not what the pages do: 1,072 MiB for the 530
//! resources used in one run, 1,645 for all 644.
//!
//! Here the pool's resources are placed in one heap, and two of them
//! overlap in it only if the title has them share a physical page. That
//! restriction is what makes the title's own records enough: the title
//! takes a resource into use by a barrier from the undefined layout, with
//! the discard flag or a clear behind it for a texture, and at that barrier
//! puts every resource that shares a page with it back to undefined
//! (`crate::barriers` passes them unchanged), which is what D3D12 asks of
//! resources that share memory. Two resources the title does not have
//! share get no such barriers between them, however far apart their passes
//! are, so they never overlap here. The title's pages cannot be followed
//! page by page: it gives a resource pages that are not next to each
//! other, and a placed resource is one range of its heap. So the layer
//! packs them itself under the restriction, which came to 387 MiB for
//! those 530 resources and 476 for the 644.
//!
//! **The members** are the title's objects at addresses in the pool
//! ([`member`], at `crate::resource` `create_at_address`; [`gone`] at their
//! end). The title places the pool and creates every object of it before
//! any is used, at start-up and again at a frame reset, where it frees the
//! reservation and takes a new one.
//!
//! **The layout** of a reservation is made at the first host copy asked
//! for in it ([`texture`], [`buffer`]): each member's size and alignment
//! from the device, the physical pages under it from `cinder_hle`
//! (`crate::regions::pool_pages`), the members packed largest first at the
//! lowest offset where everything they would overlap shares a page with
//! them, and a heap of what that comes to. A host whose heaps hold one kind
//! of resource gets a heap for targets, one for other textures and one for
//! buffers. A member made after the layout, or whose description is not
//! the one laid out, gets memory of its own as before (counted).
//!
//! A placed resource holds its heap (private data), so a layout whose
//! reservation the title freed is dropped here and its heap goes with the
//! last resource in it.
//!
//! Sharing is for a card that has no room for a host copy each
//! (`crate::cardmem::share_pool`); with room, nothing here is used.
//! Even when sharing, the previous scene colour that water samples gets
//! memory of its own by default where the budget permits ([`AliasPolicy`]).
//!
//! The memory of a texture taken into use holds what the member before it
//! left: `crate::barriers` gives it zeros where the title's shaders may read
//! it unwritten.
//!
//! Lock order: [`STATE`] is taken under a texture's own lock
//! (`crate::resource` `hosted`); a buffer's copy asks for its place with no
//! lock of `crate::shadow`'s held. Under it only the reservations' lock
//! (`crate::regions`) is taken, and `cinder_hle`'s table of pages is
//! asked without waiting for it. A place is fixed per member and nothing
//! is reserved by asking: a copy made and let go unused (another thread's
//! was stored first) leaves nothing behind.
//! A submission takes it for its look at the replaced layouts with only its
//! own lock held, and never while it looks at or makes slots.

use std::collections::{BTreeMap, HashMap};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use windows::Win32::Graphics::Direct3D12::{
    D3D12_FEATURE_D3D12_OPTIONS, D3D12_FEATURE_DATA_D3D12_OPTIONS, D3D12_HEAP_DESC, D3D12_HEAP_FLAG_ALLOW_ONLY_BUFFERS,
    D3D12_HEAP_FLAG_ALLOW_ONLY_NON_RT_DS_TEXTURES, D3D12_HEAP_FLAG_ALLOW_ONLY_RT_DS_TEXTURES, D3D12_HEAP_FLAG_NONE,
    D3D12_HEAP_FLAGS, D3D12_HEAP_PROPERTIES, D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_DESC, D3D12_RESOURCE_DIMENSION_BUFFER,
    D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL, D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET, D3D12_RESOURCE_HEAP_TIER_2, ID3D12Heap,
    ID3D12Resource,
};

const PAGE: usize = 64 << 10;

/// A title object at an address of the pool.
struct Member {
    placement: u64,
    /// The object (several may be made at one address; the last is the
    /// member).
    object: usize,
    /// The end of its title memory.
    end: usize,
    /// Its host copy's description (a buffer's: its bytes on 64 KiB), and
    /// the formats a texture's host copy is made castable to
    /// (`crate::formatviews::casts_for`).
    desc: D3D12_RESOURCE_DESC,
    casts: Box<[u32]>,
}

/// Where a member's host copy lies.
struct Place {
    heap: usize,
    offset: u64,
    desc: D3D12_RESOURCE_DESC,
}

/// A reservation's layout.
struct Layout {
    range: (usize, usize),
    /// Which placement of the pool it is of
    /// (`crate::regions::pool_placements`).
    placement: u64,
    heaps: Vec<ID3D12Heap>,
    places: HashMap<usize, Place>,
}

/// A layout the title replaced: it placed the pool again, or freed the
/// reservation. Nothing is placed in its heaps any more.
struct Replaced {
    placement: u64,
    /// Held here so that a resource placed in one is known by it
    /// ([`heap_of`]): no other heap has its address meanwhile.
    heaps: Vec<ID3D12Heap>,
    /// The view slots that let go of a resource in them, the looks made
    /// for such slots, and when the next is due (`crate::host::now_ms`).
    slots: usize,
    looks: u64,
    due: u64,
}

/// A replaced layout's end here ([`State::ended`], [`State::looked`]).
struct Ended {
    layout: Replaced,
    /// How many resources are still placed in its heaps.
    left: usize,
}

/// The looks made for the slots of a replaced layout, the second this long
/// after the first and each later one that much longer after the one before:
/// the last is 45 seconds after the first.
const LOOKS: u64 = 10;
const LOOK_AGAIN_MS: u64 = 1000;

#[derive(Default)]
struct State {
    /// By address.
    members: BTreeMap<usize, Member>,
    // Do not dereference opaque addresses supplied by title barrier records.
    buffers: std::collections::HashSet<usize>,
    layouts: Vec<Layout>,
    replaced: Vec<Replaced>,
    /// Reservations (with their placement) no heap could be made for: not
    /// tried again.
    refused: Vec<(usize, usize, u64)>,
}
// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for State {}

impl State {
    /// The layouts of placements before `placement`, and of reservations
    /// not in `live`, are replaced.
    fn replace(&mut self, placement: u64, live: &[(usize, usize)]) {
        for l in self.layouts.extract_if(.., |l| l.placement < placement || !live.contains(&l.range)) {
            self.replaced.push(Replaced { placement: l.placement, heaps: l.heaps, slots: 0, looks: 0, due: 0 });
        }
    }

    /// Takes the replaced layouts with nothing placed in their heaps
    /// (`left`: how many resources are).
    fn ended(&mut self, left: impl Fn(&Replaced) -> usize) -> Vec<Ended> {
        self.replaced.extract_if(.., |r| left(r) == 0).map(|layout| Ended { layout, left: 0 }).collect()
    }

    /// The slots of replaced layouts were looked for at time `now`, and
    /// `slots` of them let go of resources in a layout's heaps (`None`: that
    /// layout was not looked for). Takes the ones with nothing placed in
    /// their heaps now, and those looked for [`LOOKS`] times.
    fn looked(
        &mut self,
        now: u64,
        slots: impl Fn(&Replaced) -> Option<usize>,
        left: impl Fn(&Replaced) -> usize,
    ) -> Vec<Ended> {
        for r in &mut self.replaced {
            if let Some(slots) = slots(r) {
                r.slots += slots;
                r.looks += 1;
                r.due = now.saturating_add(LOOK_AGAIN_MS.saturating_mul(r.looks));
            }
        }
        let mut ended = self.ended(&left);
        ended.extend(self.replaced.extract_if(.., |r| r.looks >= LOOKS).map(|layout| Ended { left: left(&layout), layout }));
        ended
    }

    /// Tells [`replaced_due`] what there is to look at.
    fn publish(&self) {
        OLDEST.store(self.layouts.iter().map(|l| l.placement).min().unwrap_or(u64::MAX), Relaxed);
        DUE.store(self.replaced.iter().map(|r| r.due).min().unwrap_or(u64::MAX), Relaxed);
    }
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

/// The earliest placement a layout stands for, and when the next look for
/// the slots of a replaced one is due (`u64::MAX`: none): what
/// [`replaced_due`] goes by without the lock.
static OLDEST: AtomicU64 = AtomicU64::new(u64::MAX);
static DUE: AtomicU64 = AtomicU64::new(u64::MAX);

fn state() -> std::sync::MutexGuard<'static, Option<State>> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

// Since the start.
const LAID_OUT: usize = 0;
const PLACED_TEXTURES: usize = 1;
const PLACED_BUFFERS: usize = 2;
/// A host copy asked for at a pool address that the layout does not have
/// (made after it), and one whose description is not the one laid out.
const LATE: usize = 3;
const UNLIKE: usize = 4;
/// The pages could not be asked without waiting; a heap was refused; a
/// placement was refused (the caller then makes the copy on its own).
const BUSY: usize = 5;
const NO_HEAP: usize = 6;
const REFUSED: usize = 7;
const COUNTS: usize = 8;
static COUNT: [AtomicU64; COUNTS] = [const { AtomicU64::new(0) }; COUNTS];
/// Of the layout made last: members, the bytes of a host copy each, the
/// heaps' bytes.
static LAST: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

/// The title made `object`, of host description `desc`, at `[address,
/// end)` (a buffer's: its bytes on 64 KiB): a member, if the address is in
/// the pool.
/// `casts`: the formats a texture's host copy is made castable to.
pub(crate) fn member(object: usize, address: usize, end: usize, desc: D3D12_RESOURCE_DESC, casts: Box<[u32]>) -> Option<u64> {
    let mut guard = state();
    crate::regions::with_pool(address, |_, placement| {
        let s = guard.get_or_insert_with(State::default);
        if desc.Dimension == D3D12_RESOURCE_DIMENSION_BUFFER {
            s.buffers.insert(object);
        }
        s.members.insert(address, Member { placement, object, end, desc, casts });
        placement
    })
}

pub(crate) fn shared_buffer(object: usize) -> bool {
    object != 0 && crate::cardmem::share_pool()
        && state().as_ref().is_some_and(|s| s.buffers.contains(&object))
}

/// `object` at `address` ended.
pub(crate) fn gone(object: usize, address: usize) {
    let mut g = state();
    let Some(s) = g.as_mut() else { return };
    s.buffers.remove(&object);
    if s.members.get(&address).is_some_and(|m| m.object == object) {
        s.members.remove(&address);
    }
}

/// Where the host copy of the texture at `address`, of host description
/// `desc`, is placed: the heap and the offset. `None`: it is made with
/// memory of its own.
pub(crate) fn texture(address: usize, desc: &D3D12_RESOURCE_DESC, born: u64) -> Option<(ID3D12Heap, u64)> {
    let found = place(address, desc, Some(born));
    if found.is_some() {
        COUNT[PLACED_TEXTURES].fetch_add(1, Relaxed);
    }
    found
}

/// As [`texture`], for the host copy of the buffer at `address` of `size`
/// bytes (on 64 KiB).
pub(crate) fn buffer(address: usize, size: u64) -> Option<(ID3D12Heap, u64)> {
    let found = place(address, &buffer_desc(size), None);
    if found.is_some() {
        COUNT[PLACED_BUFFERS].fetch_add(1, Relaxed);
    }
    found
}

/// A placement the host refused: the caller made the copy on its own.
pub(crate) fn refused() {
    COUNT[REFUSED].fetch_add(1, Relaxed);
}

/// The private data under which a placed resource holds its heap ([`hold`]).
// {8E0B2F64-6C1D-4E57-9A33-51D0C7A4E2B9}
const KEY: windows::core::GUID = windows::core::GUID::from_u128(0x8e0b2f64_6c1d_4e57_9a33_51d0c7a4e2b9);

/// Whether host resource `resource` was placed in a pool's heap ([`hold`]):
/// its memory is other members' too, so what it held before the title took
/// it into use again is not what it was left with.
pub(crate) fn pooled(resource: &ID3D12Resource) -> bool {
    let mut size = 0u32;
    // SAFETY: a plain query on a live object; no data is asked for, only its size.
    let asked = unsafe { resource.GetPrivateData(&KEY, &mut size, None) };
    held(&asked, size)
}

/// The address of the heap `resource` was made to hold ([`hold`]), if any:
/// to compare with heaps held meanwhile ([`replaced_due`]).
pub(crate) fn heap_of(resource: &ID3D12Resource) -> Option<usize> {
    let mut raw: *mut std::ffi::c_void = std::ptr::null_mut();
    let mut size = size_of_val(&raw) as u32;
    // SAFETY: a plain query on a live object, into a place of the size given
    // for the one pointer `hold` keeps there.
    unsafe { resource.GetPrivateData(&KEY, &mut size, Some((&raw mut raw).cast())) }.ok()?;
    if raw.is_null() {
        return None;
    }
    // SAFETY: the host took a reference for the caller with the pointer it
    // gave; it ends here.
    drop(unsafe { <ID3D12Heap as windows::core::Interface>::from_raw(raw) });
    Some(raw as usize)
}

// A dedicated title RT has no heap identity. Stamp the COM object on the
// title's last Release only, so no live title resource can qualify. Views
// and recorded lists keep their own references until their normal drain.
const RETIRED_RT: windows::core::GUID =
    windows::core::GUID::from_u128(0x5b7ef908_8cc1_4947_b0c8_c25182429a50);
static FIRST_RETIRED: AtomicU64 = AtomicU64::new(u64::MAX);
static RETIRED: Mutex<std::collections::BTreeSet<u64>> = Mutex::new(std::collections::BTreeSet::new());

pub(crate) fn retired_target(resource: &ID3D12Resource, placement: u64) {
    // SAFETY: SetPrivateData copies the integer, never a pointer or a COM reference.
    let result = unsafe {
        resource.SetPrivateData(&RETIRED_RT, size_of::<u64>() as u32, Some((&raw const placement).cast()))
    };
    if result.is_ok() {
        let mut pending = RETIRED.lock().unwrap_or_else(|e| e.into_inner());
        pending.insert(placement);
        FIRST_RETIRED.store(*pending.first().unwrap(), std::sync::atomic::Ordering::Release);
    }
}

fn take_old(pending: &mut std::collections::BTreeSet<u64>, current: u64) -> bool {
    let before = pending.len();
    pending.retain(|&n| n >= current);
    pending.len() != before
}

pub(crate) fn retired_before() -> Option<u64> {
    let current = crate::regions::pool_placements();
    if FIRST_RETIRED.load(std::sync::atomic::Ordering::Acquire) >= current { return None; }
    let mut pending = RETIRED.lock().unwrap_or_else(|e| e.into_inner());
    let due = take_old(&mut pending, current);
    FIRST_RETIRED.store(pending.first().copied().unwrap_or(u64::MAX), std::sync::atomic::Ordering::Release);
    due.then_some(current)
}

#[test]
fn retired_targets_wait_for_replacement_and_batch_late_releases() {
    let mut pending = std::collections::BTreeSet::from([4, 5, 6]);
    assert!(!take_old(&mut pending, 4));
    assert!(take_old(&mut pending, 6));
    assert_eq!(pending.iter().copied().collect::<Vec<_>>(), [6]);
    assert!(!take_old(&mut pending, 6));
    pending.insert(4);
    assert!(take_old(&mut pending, 6));
    assert!(take_old(&mut pending, 7));
    assert!(pending.is_empty());
}

#[derive(Clone, Copy)]
pub(crate) enum Reclaim<'a> {
    Heaps(&'a [usize]),
    RetiredBefore(u64),
}

impl Reclaim<'_> {
    pub(crate) fn len(self) -> usize {
        match self { Self::Heaps(h) => h.len(), Self::RetiredBefore(_) => 1 }
    }

    pub(crate) fn index(self, resource: &ID3D12Resource) -> Option<usize> {
        match self {
            Self::Heaps(heaps) => {
                let heap = heap_of(resource)?;
                heaps.iter().position(|&h| h == heap)
            }
            Self::RetiredBefore(current) => {
                let mut n = 0u64;
                let mut size = size_of::<u64>() as u32;
                // SAFETY: the slot pins the object, with space for the exact integer payload.
                unsafe { resource.GetPrivateData(&RETIRED_RT, &mut size, Some((&raw mut n).cast())) }.ok()?;
                (size == size_of::<u64>() as u32 && n != 0 && n < current).then_some(0)
            }
        }
    }
}

/// Marks every currently tracked replaced alias-pool layout as immediately due
/// for slot inspection during a live resize VRAM reclaim cascade.
pub(crate) fn make_replaced_due_now() {
    let mut g = state();
    let Some(s) = g.as_mut() else {
        return;
    };
    for r in &mut s.replaced {
        r.due = 0;
    }
    s.publish();
}

/// The heaps, by address, of the layouts the title has replaced whose slots
/// are to be looked for at time `now` ([`Replaced`]); `None`, at the cost of
/// three loads, while there are none. They stay until [`replaced_looked`]:
/// both are called under the submission lock alone.
pub(crate) fn replaced_due(now: u64) -> (usize, Option<Vec<usize>>) {
    // A placement of the pool is seen here before anything is placed in it:
    // the old heaps can go before the new ones are made.
    let placement = crate::regions::pool_placements();
    if OLDEST.load(Relaxed) >= placement && DUE.load(Relaxed) > now {
        return (0, None);
    }
    let (ended, heaps) = {
        let mut g = state();
        let Some(s) = g.as_mut() else { return (0, None) };
        s.replace(placement, &crate::regions::pool_ranges());
        let ended = s.ended(left);
        s.publish();
        (ended, s.replaced.iter().filter(|r| r.due <= now).flat_map(|r| r.heaps.iter().map(raw)).collect::<Vec<_>>())
    };
    let count = ended.iter().map(|e| e.layout.heaps.len()).sum();
    ended.into_iter().for_each(Ended::say);
    (count, (!heaps.is_empty()).then_some(heaps))
}

/// The slots that showed resources in `heaps` ([`replaced_due`]'s at `now`)
/// were looked for, and as many as `slots` has for each let go of them. A
/// layout's heaps are let go here with the last resource in them, or after
/// [`LOOKS`] looks: what is placed in them then holds them, as before.
pub(crate) fn replaced_looked(now: u64, heaps: &[usize], slots: &[usize]) -> usize {
    let of = |r: &Replaced| {
        let theirs = |heap: usize| r.heaps.iter().any(|own| raw(own) == heap);
        heaps.iter().zip(slots).filter(|&(&heap, _)| theirs(heap)).map(|(_, &n)| n).reduce(|a, b| a + b)
    };
    let ended = {
        let mut g = state();
        let Some(s) = g.as_mut() else { return 0 };
        let ended = s.looked(now, of, left);
        s.publish();
        ended
    };
    let count = ended.iter().filter(|e| e.left == 0).map(|e| e.layout.heaps.len()).sum();
    ended.into_iter().for_each(Ended::say);
    count
}

fn raw(heap: &ID3D12Heap) -> usize {
    windows::core::Interface::as_raw(heap) as usize
}

/// How many resources are placed in the heaps of `layout`: each holds its
/// heap once ([`hold`]), beside the reference the layout has. (A heap
/// [`place`] gave for a resource not made yet counts as one too.)
fn left(layout: &Replaced) -> usize {
    layout.heaps.iter().map(|heap| crate::host::references(heap).saturating_sub(1) as usize).sum()
}

impl Ended {
    /// Lets the layout's heaps go and says so: the line that tells whether
    /// view slots were what kept them. Retires through [`Evicting`] so
    /// `CINDER_RETIRE_HOLD_HEAPS` waits for live lists.
    fn say(self) {
        let Replaced { placement, heaps, slots, looks, .. } = self.layout;
        // SAFETY: plain queries of live heaps.
        let bytes: u64 = heaps.iter().map(|heap| unsafe { heap.GetDesc() }.SizeInBytes).sum();
        drop(Evicting(heaps));
        tracing::info!(
            "alias pool: the title replaced its placement {placement}, {} MB shared: {slots} view slots let go of what they \
             showed there in {looks} look(s), {} resources are still placed in it: {}",
            bytes >> 20,
            self.left,
            if self.left == 0 { "freed" } else { "not freed, they hold it; not looked at again" },
        );
    }
}

/// Whether a size query of private data ([`pooled`]) found some: the runtime
/// answers it with S_OK and the size; an answer of DXGI_ERROR_MORE_DATA (the
/// contract of a buffer too small) with a size is taken as found too, so the
/// answer does not hang on which of the two a runtime gives.
fn held(asked: &windows::core::Result<()>, size: u32) -> bool {
    use windows::Win32::Graphics::Dxgi::DXGI_ERROR_MORE_DATA;
    size != 0 && asked.as_ref().map_or_else(|e| e.code() == DXGI_ERROR_MORE_DATA, |()| true)
}

/// `resource`, placed in `heap`, holds it until the host destroys it.
/// `false` where it cannot be made to (said once): the caller lets the
/// resource go and makes the copy on its own.
pub(crate) fn hold(resource: &ID3D12Resource, heap: &ID3D12Heap) -> bool {
    // SAFETY: a plain call on a live object; the host takes a reference of
    // its own to the heap and releases it when it destroys the resource.
    match unsafe { resource.SetPrivateDataInterface(&KEY, heap) } {
        Ok(()) => true,
        Err(e) => {
            static SAID: std::sync::Once = std::sync::Once::new();
            SAID.call_once(|| tracing::warn!(error = %e, "alias pool: a resource placed in its heap could not be made to hold the heap: made on its own (said once)"));
            false
        }
    }
}

/// The description of a host buffer of `size` bytes, as
/// `Host::uav_buffer_from` makes it.
pub(crate) fn buffer_desc(size: u64) -> D3D12_RESOURCE_DESC {
    use windows::Win32::Graphics::Direct3D12::{D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS, D3D12_TEXTURE_LAYOUT_ROW_MAJOR};
    use windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC;
    D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Width: size.max(1),
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
        ..Default::default()
    }
}

fn same(a: &D3D12_RESOURCE_DESC, b: &D3D12_RESOURCE_DESC) -> bool {
    (a.Dimension, a.Width, a.Height, a.DepthOrArraySize, a.MipLevels, a.Format, a.SampleDesc.Count, a.SampleDesc.Quality, a.Flags)
        == (b.Dimension, b.Width, b.Height, b.DepthOrArraySize, b.MipLevels, b.Format, b.SampleDesc.Count, b.SampleDesc.Quality, b.Flags)
}

struct Evicting(Vec<ID3D12Heap>);

impl Drop for Evicting {
    fn drop(&mut self) {
        for heap in self.0.drain(..) {
            // SAFETY: a plain query of a live heap.
            let bytes = unsafe { heap.GetDesc() }.SizeInBytes;
            crate::host::retire_as(crate::host::Retiring::PlacedHeap, bytes, heap);
        }
    }
}

fn place(address: usize, desc: &D3D12_RESOURCE_DESC, born: Option<u64>) -> Option<(ID3D12Heap, u64)> {
    if !crate::cardmem::share_pool() { return None; }
    crate::regions::pool_range_of(address)?;
    let mut g = state();
    let s = g.as_mut()?;
    let (range, placement) = crate::regions::with_pool(address, |r, n| (r, n))?;
    if born.is_some_and(|n| n != placement) { return None; }
    if !s.layouts.iter().any(|l| l.range == range && l.placement == placement) {
        // Submission scans old heaps before retiring them outside this lock.
        let live = crate::regions::pool_ranges();
        s.replace(placement, &live);
        s.publish();
        s.refused.retain(|r| r.2 == placement && live.contains(&(r.0, r.1)));
        if s.refused.contains(&(range.0, range.1, placement)) {
            return None;
        }
        match lay_out(&s.members, range, placement) {
            Ok(layout) => {
                s.layouts.push(layout);
                s.publish();
            }
            Err(Why::Busy) => {
                COUNT[BUSY].fetch_add(1, Relaxed);
                return None;
            }
            Err(Why::NoHeap) => {
                COUNT[NO_HEAP].fetch_add(1, Relaxed);
                s.refused.push((range.0, range.1, placement));
                return None;
            }
        }
    }
    let layout = s.layouts.iter().find(|l| l.range == range && l.placement == placement)?;
    let Some(place) = layout.places.get(&address) else {
        COUNT[LATE].fetch_add(1, Relaxed);
        return None;
    };
    if !same(&place.desc, desc) {
        COUNT[UNLIKE].fetch_add(1, Relaxed);
        return None;
    }
    // Page enumeration and driver allocation must not hold the regions lock.
    // A concurrent reservation invalidates the result even at the same VA.
    crate::regions::with_pool(address, |r, n| {
        (r == range && n == placement).then(|| (layout.heaps[place.heap].clone(), place.offset))
    })?
}

enum Why {
    Busy,
    NoHeap,
}

/// Which heap a resource of `desc` goes in on a host whose heaps hold one
/// kind: targets, other textures, buffers.
fn kind(desc: &D3D12_RESOURCE_DESC) -> usize {
    if desc.Dimension == D3D12_RESOURCE_DIMENSION_BUFFER {
        2
    } else if (desc.Flags & (D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET | D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL)).0 != 0 {
        0
    } else {
        1
    }
}

/// Which members keep memory of their own even where the title has them
/// share a page. Even a whole-page overlap can destroy the previous frame's
/// R11G11B10_FLOAT scene colour that water samples (blue and cyan
/// artifacts), so that format is kept apart by default without turning
/// sharing off for the rest.
///
/// `CINDER_ALIAS_OWN`: DXGI format numbers kept apart (default `26`; empty
/// turns just this rule off), `CINDER_ALIAS_WHOLE`: formats that share only
/// where they overlap on every page, `CINDER_ALIAS_SHARE_MIN`: the least
/// fraction of the smaller member's pages two members must share (default
/// 0).
#[derive(Clone, Debug)]
struct AliasPolicy {
    own: Vec<i32>,
    whole: Vec<i32>,
    min: f64,
    /// The default rule: kept only where the card has room for it.
    automatic: bool,
}

impl AliasPolicy {
    fn new(own: Option<&str>, whole: Option<&str>, min: Option<&str>) -> Self {
        let formats = |text: &str| {
            text.split(|c: char| c == ',' || c.is_whitespace()).filter_map(|v| v.parse::<i32>().ok()).collect()
        };
        Self {
            own: own.map_or_else(|| vec![windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_R11G11B10_FLOAT.0], formats),
            whole: whole.map_or_else(Vec::new, formats),
            // Members already get memory of their own on roomy cards; the
            // overlap threshold is not raised on tight budgets.
            min: min.and_then(|v| v.trim().parse::<f64>().ok()).filter(|v| v.is_finite()).unwrap_or(0.0).clamp(0.0, 1.0),
            automatic: own.is_none(),
        }
    }

    fn current() -> &'static Self {
        static POLICY: std::sync::LazyLock<AliasPolicy> = std::sync::LazyLock::new(|| {
            AliasPolicy::new(
                std::env::var("CINDER_ALIAS_OWN").ok().as_deref(),
                std::env::var("CINDER_ALIAS_WHOLE").ok().as_deref(),
                std::env::var("CINDER_ALIAS_SHARE_MIN").ok().as_deref(),
            )
        });
        &POLICY
    }

    /// Which members may share memory: counted in distinct shared title
    /// pages against the smaller member's own page count. The tile packer
    /// also goes by the pages directly, so a member kept apart there loses
    /// its pages too (`pages` cleared) or the matrix alone would not keep it
    /// apart.
    fn sharing(
        &self,
        formats: &[i32],
        pages: &mut [Vec<[usize; 2]>],
        by_page: &HashMap<[usize; 2], Vec<usize>>,
        tiled: bool,
    ) -> Vec<Vec<bool>> {
        let n = pages.len();
        let mut shares = vec![vec![false; n]; n];
        let own: Vec<_> = formats.iter().map(|f| self.own.contains(f)).collect();
        if self.min == 0.0 && self.whole.is_empty() {
            // The usual walk over the pages, with no fractions to count.
            for there in by_page.values() {
                for &i in there {
                    if own[i] {
                        if tiled {
                            pages[i].clear();
                        }
                    } else {
                        for &j in there {
                            shares[i][j] = i != j && !own[j];
                        }
                    }
                }
            }
            return shares;
        }
        let whole: Vec<_> = formats.iter().map(|f| self.whole.contains(f)).collect();
        let mut detach = own.clone();
        let mut counts = vec![0usize; n];
        for i in 0..n {
            if own[i] {
                continue;
            }
            counts.fill(0);
            for page in &pages[i] {
                for &j in &by_page[page] {
                    counts[j] += 1;
                }
            }
            for j in i + 1..n {
                if own[j] || counts[j] == 0 {
                    continue;
                }
                let smaller = if pages[i].len() <= pages[j].len() { i } else { j };
                let fraction = counts[j] as f64 / pages[smaller].len() as f64;
                let min = if whole[i] || whole[j] { 1.0 } else { self.min };
                if fraction >= min {
                    shares[i][j] = true;
                    shares[j][i] = true;
                } else {
                    detach[smaller] = true;
                }
            }
        }
        if tiled {
            for (indices, detach) in pages.iter_mut().zip(detach) {
                if detach {
                    indices.clear();
                }
            }
        }
        shares
    }

    /// The bytes the rule adds: only the members kept apart can add to the
    /// heaps, which a layout without the rule has to make as well. (Charging
    /// the whole pool here refused the rule on most cards under 10 GiB.)
    fn protected_bytes(&self, members: impl Iterator<Item = (i32, u64)>) -> u64 {
        members.filter_map(|(format, size)| self.own.contains(&format).then_some(size)).sum()
    }

    /// Whether the card has room for `bytes` more with the streamed
    /// textures' reserve kept; always for a rule the player set.
    fn fits(&self, memory: Option<crate::cardmem::Figures>, bytes: u64) -> bool {
        !self.automatic
            || memory.is_some_and(|f| bytes <= f.target().saturating_sub(f.used).saturating_sub(f.reserve()))
    }
}

/// Default upper bound for each placed alias-pool heap (512 MiB). Prevents
/// monolithic multi-GiB `CreateHeap` calls from silently spilling into system
/// RAM under WDDM physical VRAM fragmentation (vodka-rdna #441, GPL-3.0-or-later).
const DEFAULT_PLACED_HEAP_MAX_BYTES: u64 = 512 << 20;

fn parse_heap_max_bytes(raw: Option<&str>) -> u64 {
    match raw {
        None => DEFAULT_PLACED_HEAP_MAX_BYTES,
        Some(s) => {
            let s = s.trim();
            if s.is_empty() || s == "0" || s.eq_ignore_ascii_case("off") || s.eq_ignore_ascii_case("none") {
                0
            } else if let Ok(mb) = s.parse::<u64>() {
                mb.saturating_mul(1 << 20)
            } else {
                DEFAULT_PLACED_HEAP_MAX_BYTES
            }
        }
    }
}

fn alias_heap_max_bytes() -> u64 {
    static MAX: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *MAX.get_or_init(|| {
        let raw = std::env::var("CINDER_ALIAS_HEAP_MAX_MB")
            .or_else(|_| std::env::var("LARP_ALIAS_HEAP_MAX_MB"))
            .ok();
        parse_heap_max_bytes(raw.as_deref())
    })
}

const DEFAULT_TILED_OVERLAP_LIMIT: usize = 4;
const MAX_TILED_OVERLAP_LIMIT: usize = 64;

fn tiled_amd_enabled_for(
    raw: Option<&str>,
    is_amd: bool,
    amd_gen: crate::host::AmdGeneration,
    tier2_plus: bool,
    small_vram: bool,
) -> bool {
    if !is_amd || !tier2_plus || matches!(amd_gen, crate::host::AmdGeneration::Rdna4 | crate::host::AmdGeneration::Unknown) {
        return false;
    }
    let Some(raw) = raw else {
        return false;
    };
    let clean = raw.trim().trim_matches('"').trim().to_ascii_lowercase();
    match clean.as_str() {
        "" | "0" | "off" | "false" | "no" => false,
        "1" | "on" | "true" | "yes" => true,
        "auto" => small_vram,
        _ => false,
    }
}

fn tiled_amd_enabled(tier2_plus: bool) -> bool {
    let Some(host) = crate::host::host_if_initialized() else {
        return false;
    };
    let raw = std::env::var("CINDER_ALIAS_TILED_AMD").ok();
    let is_amd = host.is_amd();
    let amd_gen = host.amd_generation_kind();
    let small_vram = crate::cardmem::is_small_vram_card();
    if amd_gen == crate::host::AmdGeneration::Rdna4
        && raw.as_deref().is_some_and(|v| {
            let c = v.trim();
            !c.is_empty() && c != "0" && !c.eq_ignore_ascii_case("off")
        })
    {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| {
            tracing::info!("alias pool: CINDER_ALIAS_TILED_AMD disabled on RDNA 4");
        });
    }
    tiled_amd_enabled_for(raw.as_deref(), is_amd, amd_gen, tier2_plus, small_vram)
}

fn parse_overlap_limit(raw: Option<&str>, tiled_amd: bool) -> Option<usize> {
    let Some(raw) = raw else {
        return tiled_amd.then_some(DEFAULT_TILED_OVERLAP_LIMIT);
    };
    let clean = raw.trim().trim_matches('"').trim().to_ascii_lowercase();
    if clean.is_empty() {
        return tiled_amd.then_some(DEFAULT_TILED_OVERLAP_LIMIT);
    }
    if clean == "0" || clean == "off" || clean == "none" {
        return None;
    }
    clean
        .parse::<usize>()
        .ok()
        .map(|n| n.clamp(1, MAX_TILED_OVERLAP_LIMIT))
        .or_else(|| tiled_amd.then_some(DEFAULT_TILED_OVERLAP_LIMIT))
}

fn alias_overlap_limit(tiled_amd: bool) -> Option<usize> {
    if crate::host::host_if_initialized().is_none_or(|h| {
        matches!(h.amd_generation_kind(), crate::host::AmdGeneration::Unknown | crate::host::AmdGeneration::Rdna4)
    }) {
        return None;
    }
    parse_overlap_limit(
        std::env::var("CINDER_ALIAS_OVERLAP_LIMIT").ok().as_deref(),
        tiled_amd,
    )
}

fn shared_tile_bytes(a: &[[usize; 2]], b: &[[usize; 2]]) -> u64 {
    let mut shared = 0u64;
    for p in a {
        if b.contains(p) {
            shared += PAGE as u64;
        }
    }
    shared
}

/// Checks whether adding `[at, end_at)` keeps concurrent overlap count at every
/// byte position within `limit` (so `limit == 1` disallows any overlap).
fn within_overlap_limit(existing: &[(u64, u64, usize)], at: u64, end_at: u64, limit: Option<usize>) -> bool {
    let Some(limit) = limit else {
        return true;
    };
    let mut events: Vec<(u64, i32)> = Vec::new();
    for &(from, to, _) in existing {
        let lo = from.max(at);
        let hi = to.min(end_at);
        if lo < hi {
            events.push((lo, 1));
            events.push((hi, -1));
        }
    }
    if events.is_empty() {
        return limit >= 1;
    }
    events.sort_unstable_by_key(|&(pos, delta)| (pos, delta));
    let mut active = 0i32;
    for (_, delta) in events {
        active += delta;
        if active as usize >= limit {
            return false;
        }
    }
    true
}

/// A member as [`pack_placed`] lays it out.
struct PlacedItem {
    size: u64,
    alignment: u64,
    kind: usize,
    address: usize,
}

/// Packs placed members into one or more heaps per kind, capping each heap's
/// aligned size to `max_heap_bytes` when non-zero (unless a single member itself
/// exceeds `max_heap_bytes`, in which case it gets a heap of its own that still
/// accepts zero-growth aliasing partners).
/// Returns `(offsets, heap_of, placed, heap_kinds)`.
fn pack_placed<F>(
    items: &[PlacedItem],
    kinds_n: usize,
    max_heap_bytes: u64,
    overlap_limit: Option<usize>,
    can_overlap: F,
) -> (Vec<u64>, Vec<usize>, Vec<Vec<(u64, u64, usize)>>, Vec<usize>)
where
    F: Fn(usize, usize, u64) -> bool,
{
    let mut order: Vec<usize> = (0..items.len()).filter(|&i| items[i].size > 0).collect();
    order.sort_by_key(|&i| (std::cmp::Reverse(items[i].size), items[i].address));
    let mut offsets = vec![0u64; items.len()];
    let mut heap_of = vec![0usize; items.len()];

    if max_heap_bytes == 0 {
        let mut placed: Vec<Vec<(u64, u64, usize)>> = vec![Vec::new(); kinds_n];
        let mut ends: Vec<Vec<u64>> = vec![vec![0]; kinds_n];
        let heap_kinds: Vec<usize> = (0..kinds_n).collect();
        for (i, item) in items.iter().enumerate() {
            heap_of[i] = item.kind;
        }
        for &i in &order {
            let item = &items[i];
            let align = item.alignment.max(1);
            let h = item.kind;
            let there = &mut placed[h];
            let at = ends[h]
                .iter()
                .map(|&end| end.next_multiple_of(align))
                .find(|&at| {
                    let end_at = at + item.size;
                    there.iter().all(|&(from, to, j)| {
                        to <= at || from >= end_at || can_overlap(i, j, to.min(end_at) - from.max(at))
                    }) && within_overlap_limit(there, at, end_at, overlap_limit)
                })
                .unwrap_or(0);
            offsets[i] = at;
            heap_of[i] = h;
            let end_at = at + item.size;
            there.push((at, end_at, i));
            let ends = &mut ends[h];
            if let Err(spot) = ends.binary_search(&end_at) {
                ends.insert(spot, end_at);
            }
        }
        return (offsets, heap_of, placed, heap_kinds);
    }

    let mut placed: Vec<Vec<(u64, u64, usize)>> = Vec::new();
    let mut ends: Vec<Vec<u64>> = Vec::new();
    let mut heap_kinds: Vec<usize> = Vec::new();
    let mut heap_tops: Vec<u64> = Vec::new();
    let mut heap_aligns: Vec<u64> = Vec::new();

    for &i in &order {
        let item = &items[i];
        let align = item.alignment.max(1);
        let mut best: Option<(u64, usize, u64)> = None;
        for h in 0..placed.len() {
            if heap_kinds[h] != item.kind {
                continue;
            }
            for &end in &ends[h] {
                let at = end.next_multiple_of(align);
                let end_at = at + item.size;
                let new_top = heap_tops[h].max(end_at);
                let new_align = heap_aligns[h].max(align);
                let within_cap = new_top.next_multiple_of(new_align) <= max_heap_bytes
                    || (end_at <= heap_tops[h] && new_align <= heap_aligns[h]);
                if !within_cap {
                    break;
                }
                let ok = placed[h].iter().all(|&(from, to, j)| {
                    to <= at || from >= end_at || can_overlap(i, j, to.min(end_at) - from.max(at))
                }) && within_overlap_limit(&placed[h], at, end_at, overlap_limit);
                if ok {
                    let growth = new_top.saturating_sub(heap_tops[h]);
                    if best.is_none_or(|(bg, _, _)| growth < bg) {
                        best = Some((growth, h, at));
                    }
                    break;
                }
            }
            if matches!(best, Some((0, _, _))) {
                break;
            }
        }
        let (h, at) = if let Some((_, h, at)) = best {
            (h, at)
        } else {
            let h = placed.len();
            placed.push(Vec::new());
            ends.push(vec![0]);
            heap_kinds.push(item.kind);
            heap_tops.push(0);
            heap_aligns.push(PAGE as u64);
            (h, 0)
        };
        offsets[i] = at;
        heap_of[i] = h;
        let end_at = at + item.size;
        placed[h].push((at, end_at, i));
        heap_tops[h] = heap_tops[h].max(end_at);
        heap_aligns[h] = heap_aligns[h].max(align);
        let ends = &mut ends[h];
        if let Err(spot) = ends.binary_search(&end_at) {
            ends.insert(spot, end_at);
        }
    }
    (offsets, heap_of, placed, heap_kinds)
}

#[cfg(test)]
struct Packed {
    size: u64,
    alignment: u64,
    heap: usize,
    address: usize,
}

#[cfg(test)]
fn pack(ones: &[Packed], shares: &[Vec<bool>], heaps_n: usize) -> (Vec<u64>, Vec<Vec<(u64, u64, usize)>>) {
    let items: Vec<PlacedItem> = ones
        .iter()
        .map(|o| PlacedItem { size: o.size, alignment: o.alignment, kind: o.heap, address: o.address })
        .collect();
    let (offsets, _, placed, _) = pack_placed(&items, heaps_n, 0, None, |i, j, _| shares[i][j]);
    (offsets, placed)
}

/// The layout of reservation `range`, the pool's `placement`th, for
/// `members` (module comment): with the members of [`AliasPolicy`] kept
/// apart, or, where the default rule finds no room or heap, without.
fn lay_out(members: &BTreeMap<usize, Member>, range: (usize, usize), placement: u64) -> Result<Layout, Why> {
    let policy = AliasPolicy::current();
    match try_layout(members, range, placement, policy) {
        Err(Why::NoHeap)
            if policy.automatic
                && members.range(range.0..range.1).any(|(_, m)| policy.own.contains(&m.desc.Format.0)) =>
        {
            // Retry before any place is published: never every member in
            // memory of its own on a small card for the sake of the rule.
            tracing::warn!("alias pool: retrying without automatic R11G11B10 isolation");
            let fallback = AliasPolicy { own: Vec::new(), automatic: false, ..policy.clone() };
            try_layout(members, range, placement, &fallback)
        }
        result => result,
    }
}

fn try_layout(
    members: &BTreeMap<usize, Member>,
    range: (usize, usize),
    placement: u64,
    policy: &AliasPolicy,
) -> Result<Layout, Why> {
    let host = crate::host::host().ok_or(Why::NoHeap)?;
    let pages = crate::regions::pool_pages(range.0, range.1).ok_or(Why::Busy)?;
    // (The pages come in address order.)
    let under = |from: usize, to: usize| {
        let first = pages.partition_point(|p| p.0 < from & !(PAGE - 1));
        pages[first..].iter().take_while(move |p| p.0 < to).map(|p| p.1)
    };
    struct One {
        address: usize,
        desc: D3D12_RESOURCE_DESC,
        size: u64,
        alignment: u64,
        heap: usize,
    }
    let mut options = D3D12_FEATURE_DATA_D3D12_OPTIONS::default();
    // SAFETY: a plain query into a structure of the size given.
    let one_heap = unsafe {
        host.device.CheckFeatureSupport(
            D3D12_FEATURE_D3D12_OPTIONS,
            (&raw mut options).cast(),
            size_of::<D3D12_FEATURE_DATA_D3D12_OPTIONS>() as u32,
        )
    }
    .is_ok()
        && options.ResourceHeapTier.0 >= D3D12_RESOURCE_HEAP_TIER_2.0;
    let mut ones: Vec<One> = Vec::new();
    let mut pages_of: Vec<Vec<[usize; 2]>> = Vec::new();
    let mut by_page: HashMap<[usize; 2], Vec<usize>> = HashMap::new();
    for (&address, m) in members.range(range.0..range.1) {
        if m.placement != placement { continue; }
        // One the title gave no pages has no memory of the pool's.
        let mut its: Vec<[usize; 2]> = Vec::new();
        for page in under(address, m.end) {
            if !its.contains(&page) {
                its.push(page);
            }
        }
        if its.is_empty() {
            continue;
        }
        let (size, alignment) = if m.desc.Dimension == D3D12_RESOURCE_DIMENSION_BUFFER {
            (m.desc.Width.next_multiple_of(PAGE as u64), PAGE as u64)
        } else {
            // SAFETY: a plain query on a live device.
            let info = unsafe { host.device.GetResourceAllocationInfo(0, &[m.desc]) };
            if info.SizeInBytes == u64::MAX || info.Alignment == 0 {
                continue;
            }
            // What it takes made castable, where the host says: no less
            // than that.
            let castable = castable_info(host, &m.desc, &m.casts);
            (
                info.SizeInBytes.max(castable.map_or(0, |c| c.0)),
                info.Alignment.max(castable.map_or(0, |c| c.1)).max(PAGE as u64),
            )
        };
        for &page in &its {
            by_page.entry(page).or_default().push(ones.len());
        }
        pages_of.push(its);
        ones.push(One { address, desc: m.desc, size, alignment, heap: if one_heap { 0 } else { kind(&m.desc) } });
    }
    let formats: Vec<_> = ones.iter().map(|o| o.desc.Format.0).collect();
    let tiled_amd = tiled_amd_enabled(one_heap);
    let overlap_limit = alias_overlap_limit(tiled_amd);
    let shares = policy.sharing(&formats, &mut pages_of, &by_page, tiled_amd);
    let heaps_n = if one_heap { 1 } else { 3 };
    let items: Vec<PlacedItem> = ones
        .iter()
        .map(|o| PlacedItem { size: o.size, alignment: o.alignment, kind: o.heap, address: o.address })
        .collect();
    let (offsets, heap_of, placed, heap_kinds) =
        pack_placed(&items, heaps_n, alias_heap_max_bytes(), overlap_limit, |i, j, overlap_bytes| {
            if !shares[i][j] {
                return false;
            }
            if tiled_amd {
                overlap_bytes <= shared_tile_bytes(&pages_of[i], &pages_of[j])
            } else {
                true
            }
        });
    let heap_flag = |k: usize| -> D3D12_HEAP_FLAGS {
        if one_heap {
            D3D12_HEAP_FLAG_NONE
        } else {
            match k {
                0 => D3D12_HEAP_FLAG_ALLOW_ONLY_RT_DS_TEXTURES,
                1 => D3D12_HEAP_FLAG_ALLOW_ONLY_NON_RT_DS_TEXTURES,
                _ => D3D12_HEAP_FLAG_ALLOW_ONLY_BUFFERS,
            }
        }
    };
    let protected_bytes = policy.protected_bytes(ones.iter().map(|o| (o.desc.Format.0, o.size)));
    if protected_bytes != 0 && policy.automatic {
        let memory = crate::cardmem::figures();
        if !policy.fits(memory, protected_bytes) {
            tracing::info!(protected_bytes, ?memory, "alias pool: isolated layout cannot confirm streaming headroom");
            return Err(Why::NoHeap);
        }
    }
    let mut heaps: Vec<ID3D12Heap> = Vec::new();
    let mut held = 0u64;
    for (n, there) in placed.iter().enumerate() {
        let top = there.iter().map(|p| p.1).max().unwrap_or(0).max(PAGE as u64).next_multiple_of(PAGE as u64);
        let alignment = there.iter().map(|p| ones[p.2].alignment).max().unwrap_or(PAGE as u64);
        let desc = D3D12_HEAP_DESC {
            SizeInBytes: top.next_multiple_of(alignment),
            Properties: D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() },
            Alignment: alignment,
            Flags: heap_flag(heap_kinds[n]),
        };
        let mut heap: Option<ID3D12Heap> = None;
        // SAFETY: plain creation.
        let made = unsafe { host.device.CreateHeap(&desc, &mut heap) };
        let Some(heap) = made.as_ref().ok().and(heap) else {
            tracing::warn!(
                error = ?made.err(),
                bytes = desc.SizeInBytes,
                "alias pool: no heap for its host copies: each gets memory of its own"
            );
            return Err(Why::NoHeap);
        };
        crate::hostmem::heap(crate::hostmem::Pool::AliasPool, &heap);
        // The pool's members are the title's render targets and depth
        // buffers; with a host copy each they are committed and tagged by
        // `crate::resource` (`residency::for_texture_flags`), placed here
        // they take their heap's priority, which is theirs (high) unless
        // turned off (`residency::alias_pool`, CINDER_RESIDENCY_ALIAS_POOL=0).
        if crate::residency::alias_pool() {
            crate::residency::set_heap(&host.device, &heap, crate::residency::Priority::Critical);
        }
        crate::host::name(&heap, || format!("the alias pool {:#x}+{:#x}, heap {n}", range.0, range.1 - range.0));
        held += desc.SizeInBytes;
        heaps.push(heap);
    }
    let own: u64 = ones.iter().map(|o| o.size).sum();
    COUNT[LAID_OUT].fetch_add(1, Relaxed);
    LAST[0].store(ones.len() as u64, Relaxed);
    LAST[1].store(own, Relaxed);
    LAST[2].store(held, Relaxed);
    tracing::debug!(
        own_formats = ?policy.own, whole_formats = ?policy.whole, minimum = policy.min, protected_bytes,
        "alias pool: {:#x}+{:#x} laid out on the host: {} members of {} with pages under them, {} MB with memory of its \
         own each, {} MB in {} heap(s), members overlapping only where the title has them share a page",
        range.0,
        range.1 - range.0,
        ones.len(),
        members.range(range.0..range.1).count(),
        own >> 20,
        held >> 20,
        heaps.len(),
    );
    let places = ones
        .iter()
        .enumerate()
        .map(|(i, o)| (o.address, Place { heap: heap_of[i], offset: offsets[i], desc: o.desc }))
        .collect();
    Ok(Layout { range, placement, heaps, places })
}

/// The size and alignment of a texture of `desc` made castable to `casts`,
/// where there are any and the host has the call that says.
fn castable_info(host: &crate::host::Host, desc: &D3D12_RESOURCE_DESC, casts: &[u32]) -> Option<(u64, u64)> {
    use windows::Win32::Graphics::Direct3D12::{D3D12_MIP_REGION, D3D12_RESOURCE_DESC1, ID3D12Device12};
    use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT;
    use windows::core::Interface;
    if casts.is_empty() {
        return None;
    }
    let device: ID3D12Device12 = host.device.cast().ok()?;
    let desc1 = D3D12_RESOURCE_DESC1 {
        Dimension: desc.Dimension,
        Alignment: desc.Alignment,
        Width: desc.Width,
        Height: desc.Height,
        DepthOrArraySize: desc.DepthOrArraySize,
        MipLevels: desc.MipLevels,
        Format: desc.Format,
        SampleDesc: desc.SampleDesc,
        Layout: desc.Layout,
        Flags: desc.Flags,
        SamplerFeedbackMipRegion: D3D12_MIP_REGION::default(),
    };
    let formats: Vec<DXGI_FORMAT> = casts.iter().map(|&f| DXGI_FORMAT(f as i32)).collect();
    let (count, list) = (formats.len() as u32, formats.as_ptr());
    // SAFETY: one description, its one list of `count` formats.
    let info = unsafe { device.GetResourceAllocationInfo3(0, 1, &desc1, Some(&count), Some(&list), None) };
    (info.SizeInBytes != u64::MAX && info.Alignment != 0).then_some((info.SizeInBytes, info.Alignment))
}

/// The diagnostics report's line.
#[cfg(feature = "diagnostics")]
pub(crate) fn report() {
    let c: [u64; COUNTS] = std::array::from_fn(|i| COUNT[i].load(Relaxed));
    let members = state().as_ref().map_or(0, |s| s.members.len());
    tracing::debug!(
        "memory of the alias pool, shared on the host (on: {}): {members} title objects in it now; layouts made {}, the last \
         of {} members, {} MB with memory of its own each, {} MB in its heaps; host copies placed in a heap since the start: \
         {} textures, {} buffers; made with memory of their own: {} not in the layout (made after it), {} of another \
         description than laid out, {} whose placement the host refused (each expected 0); layouts put off because the \
         pages' table was busy {}, heaps refused {}",
        u8::from(crate::cardmem::share_pool()),
        c[LAID_OUT],
        LAST[0].load(Relaxed),
        LAST[1].load(Relaxed) >> 20,
        LAST[2].load(Relaxed) >> 20,
        c[PLACED_TEXTURES],
        c[PLACED_BUFFERS],
        c[LATE],
        c[UNLIKE],
        c[REFUSED],
        c[BUSY],
        c[NO_HEAP],
    );
}

#[cfg(test)]
mod held_tests {
    use super::held;
    use windows::Win32::Graphics::Dxgi::{DXGI_ERROR_MORE_DATA, DXGI_ERROR_NOT_FOUND};

    /// A size query that found data says so by either answer, with a size; none
    /// found (DXGI_ERROR_NOT_FOUND, or no size) is not held.
    #[test]
    fn found_by_either_answer_with_a_size() {
        assert!(held(&Ok(()), 8));
        assert!(held(&Err(DXGI_ERROR_MORE_DATA.into()), 8));
        assert!(!held(&Ok(()), 0));
        assert!(!held(&Err(DXGI_ERROR_MORE_DATA.into()), 0));
        assert!(!held(&Err(DXGI_ERROR_NOT_FOUND.into()), 0));
        assert!(!held(&Err(DXGI_ERROR_NOT_FOUND.into()), 8));
    }
}

#[cfg(test)]
mod replaced_tests {
    use super::*;

    const POOL: (usize, usize) = (0x1000_0000, 0x2000_0000);
    const ELSEWHERE: (usize, usize) = (0x5000_0000, 0x6000_0000);

    /// A state with a layout per (range, placement); no heaps.
    fn laid_out(layouts: &[((usize, usize), u64)]) -> State {
        let layout = |&(range, placement): &_| Layout { range, placement, heaps: Vec::new(), places: HashMap::new() };
        State { layouts: layouts.iter().map(layout).collect(), ..Default::default() }
    }

    fn placements(s: &State) -> (Vec<u64>, Vec<u64>) {
        (s.layouts.iter().map(|l| l.placement).collect(), s.replaced.iter().map(|r| r.placement).collect())
    }

    /// The same range placed again replaces the layout it had; a thread
    /// that comes late with the placement before does not replace the new one.
    #[test]
    fn a_placement_of_the_same_range_replaces_the_layout_before_it() {
        let mut s = laid_out(&[(POOL, 1)]);
        s.replace(1, &[POOL]);
        assert_eq!(placements(&s), (vec![1], vec![]));
        s.replace(2, &[POOL]);
        assert_eq!(placements(&s), (vec![], vec![1]));

        let mut s = laid_out(&[(POOL, 2)]);
        s.replace(1, &[POOL]);
        assert_eq!(placements(&s), (vec![2], vec![]));
        // A reservation the title freed.
        s.replace(2, &[ELSEWHERE]);
        assert_eq!(placements(&s), (vec![], vec![2]));
    }

    /// A replaced layout stays until nothing is placed in its heaps,
    /// whatever becomes of another.
    #[test]
    fn a_replaced_layout_stays_until_nothing_is_placed_in_it() {
        let mut s = laid_out(&[(POOL, 1), (POOL, 2)]);
        s.replace(3, &[POOL]);
        let held = |r: &Replaced| if r.placement == 1 { 3 } else { 0 };
        let ended = s.ended(held);
        assert_eq!(ended.iter().map(|e| (e.layout.placement, e.left)).collect::<Vec<_>>(), [(2, 0)]);
        assert_eq!(placements(&s).1, [1]);

        // Its slots let go of two resources; the third is still there.
        assert!(s.looked(500, |_| Some(2), |_| 1).is_empty());
        assert_eq!((s.replaced[0].slots, s.replaced[0].looks, s.replaced[0].due), (2, 1, 500 + LOOK_AGAIN_MS));
        let ended = s.looked(1500, |_| Some(1), |_| 0);
        assert_eq!(ended.iter().map(|e| (e.left, e.layout.slots, e.layout.looks)).collect::<Vec<_>>(), [(0, 3, 2)]);
        assert_eq!(placements(&s).1, []);
    }

    /// What goes on holding a heap is looked for a number of times, ever
    /// further apart, and the layout is then let go with it; a look for
    /// another layout's slots does not count.
    #[test]
    fn looks_for_a_layout_still_in_use_end() {
        let mut s = laid_out(&[(POOL, 1), (POOL, 2)]);
        s.replace(3, &[POOL]);
        let of_first = |r: &Replaced| (r.placement == 1).then_some(0);
        let mut now = 0;
        for look in 1..LOOKS {
            assert!(s.looked(now, of_first, |_| 1).is_empty(), "look {look}");
            assert_eq!(s.replaced[0].due, now + look * LOOK_AGAIN_MS);
            now = s.replaced[0].due;
        }
        assert_eq!(now, 45_000);
        let ended = s.looked(now, of_first, |_| 1);
        assert_eq!(ended.iter().map(|e| (e.layout.placement, e.layout.looks, e.left)).collect::<Vec<_>>(), [(1, LOOKS, 1)]);
        assert_eq!(placements(&s).1, [2]);
        assert_eq!((s.replaced[0].looks, s.replaced[0].due), (0, 0));
    }
}

#[cfg(test)]
mod alias_policy_tests {
    use super::*;
    use crate::cardmem::Figures;

    fn fixture(policy: AliasPolicy, tiled: bool) -> (Vec<Vec<[usize; 2]>>, Vec<Vec<bool>>) {
        // The first two share all their pages. The third shares only
        // one, and the last is disjoint from all the others.
        let mut pages = vec![vec![[0, 1], [0, 2]], vec![[0, 1], [0, 2]], vec![[0, 2], [0, 3]], vec![[1, 2]]];
        let mut by_page = HashMap::new();
        for (i, here) in pages.iter().enumerate() {
            for &page in here {
                by_page.entry(page).or_insert_with(Vec::new).push(i);
            }
        }
        let shares = policy.sharing(&[26, 10, 28, 28], &mut pages, &by_page, tiled);
        (pages, shares)
    }

    #[test]
    fn water_copy_is_disjoint_in_placed_and_tiled_matrix() {
        let policy = AliasPolicy::new(None, None, None);
        assert_eq!(policy.own, [26]);
        assert!(policy.automatic);
        let p = PAGE as u64;
        let (_, placed) = fixture(policy.clone(), false);
        assert!(placed[0].iter().all(|&v| !v));
        assert!(placed.iter().all(|row| !row[0]));
        assert!(placed[1][2] && placed[2][1]);
        let sizes = [(2 * p, p), (2 * p, p), (2 * p, p), (p, p)];
        let packed: Vec<_> = sizes
            .iter()
            .enumerate()
            .map(|(address, &(size, alignment))| Packed { size, alignment, heap: 0, address })
            .collect();
        let (offsets, _) = pack(&packed, &placed, 1);
        assert_eq!(offsets, [0, 2 * p, 2 * p, 4 * p]);
        let (pages, tiled) = fixture(policy, true);
        assert_eq!(tiled, placed);
        assert!(pages[0].is_empty(), "tiled mode clears detached member's pages");
        assert!(!pages[1].is_empty() && !pages[2].is_empty() && !pages[3].is_empty());
    }

    #[test]
    fn empty_own_restores_sharing_and_explicit_lists_override_the_default() {
        let (pages, baseline) = fixture(AliasPolicy::new(Some(""), None, None), true);
        assert!(pages.iter().all(|p| !p.is_empty()));
        assert!(baseline[0][1] && baseline[0][2] && baseline[1][2]);
        assert!(baseline[3].iter().all(|&v| !v));
        let policy = AliasPolicy::new(Some("10, 28  invalid"), Some("26"), None);
        assert_eq!(policy.own, [10, 28]);
        let (_, shares) = fixture(policy, true);
        assert!(shares.iter().flatten().all(|&v| !v));
        let (_, forced) = fixture(AliasPolicy::new(Some("26"), Some("26"), Some("0")), true);
        assert!(!forced[0][1] && forced[1][2]);
    }

    #[test]
    fn whole_and_fraction_thresholds_use_the_original_guest_page_counts() {
        let (pages, shares) = fixture(AliasPolicy::new(Some(""), Some("26"), None), true);
        assert!(shares[0][1] && !shares[0][2] && shares[1][2]);
        assert!(pages[0].is_empty() || pages[2].is_empty());
        for (setting, partial) in [("0.5", true), ("0.51", false), ("2", false), ("-1", true), ("NaN", true)] {
            let (_, shares) = fixture(AliasPolicy::new(Some(""), None, Some(setting)), true);
            assert!(shares[0][1]);
            assert_eq!(shares[0][2], partial);
            assert_eq!(shares[1][2], partial);
            assert!(shares[3].iter().all(|&v| !v));
        }
    }

    #[test]
    fn automatic_isolation_keeps_streaming_reserve_on_an_eight_gib_card() {
        let auto = AliasPolicy::new(None, None, None);
        let memory = Figures { system: 8 << 30, budget: 7 << 30, used: 5 << 30, physical: 8 << 30 };
        let room = memory.target() - memory.used - memory.reserve();
        // Only the isolated members are charged, never the whole pool.
        let members = [(28, 2 << 30), (26, 32 << 20), (10, 1 << 30), (26, 16 << 20)];
        let protected = auto.protected_bytes(members.into_iter());
        assert_eq!(protected, 48 << 20);
        assert!(auto.fits(Some(memory), protected));
        assert!(!auto.fits(Some(memory), members.iter().map(|m| m.1).sum()));
        assert!(!auto.fits(Some(Figures { used: memory.used + room - protected + 1, ..memory }), protected));
        assert!(auto.fits(Some(memory), room));
        assert!(!auto.fits(Some(memory), room + 1));
        assert!(!auto.fits(Some(Figures { used: 8 << 30, ..memory }), 1));
        assert!(!auto.fits(None, 1));
        let forced = AliasPolicy::new(Some("26"), None, None);
        assert!(forced.fits(None, 1));
    }

    #[test]
    fn tiled_amd_disables_rdna4_and_enforces_overlap_limit_and_tile_bytes() {
        use crate::host::AmdGeneration;
        assert!(!tiled_amd_enabled_for(None, true, AmdGeneration::Rdna3, true, true));
        assert!(!tiled_amd_enabled_for(Some("1"), true, AmdGeneration::Rdna4, true, true));
        assert!(!tiled_amd_enabled_for(Some("auto"), true, AmdGeneration::Rdna4, true, true));
        assert!(!tiled_amd_enabled_for(Some("1"), true, AmdGeneration::Rdna3, false, true));
        assert!(!tiled_amd_enabled_for(Some("1"), false, AmdGeneration::Other, true, true));
        assert!(tiled_amd_enabled_for(Some("auto"), true, AmdGeneration::Rdna3, true, true));
        assert!(!tiled_amd_enabled_for(Some("auto"), true, AmdGeneration::Rdna3, true, false));
        assert!(tiled_amd_enabled_for(Some("1"), true, AmdGeneration::Rdna2, true, false));

        assert_eq!(parse_overlap_limit(None, false), None);
        assert_eq!(parse_overlap_limit(None, true), Some(DEFAULT_TILED_OVERLAP_LIMIT));
        assert_eq!(parse_overlap_limit(Some("0"), true), None);
        assert_eq!(parse_overlap_limit(Some("2"), true), Some(2));

        let p = PAGE as u64;
        assert_eq!(shared_tile_bytes(&[[0, 1], [0, 2]], &[[0, 2], [0, 3]]), p);
        let items = [
            PlacedItem { size: 2 * p, alignment: p, kind: 0, address: 1 },
            PlacedItem { size: 2 * p, alignment: p, kind: 0, address: 2 },
            PlacedItem { size: 2 * p, alignment: p, kind: 0, address: 3 },
        ];
        // Limit 2: third member cannot stack at offset 0 on top of the first two.
        let (offsets, _, _, _) = pack_placed(&items, 1, 0, Some(2), |_, _, _| true);
        assert_eq!(offsets, [0, 0, 2 * p]);
        // Exact 64 KiB shared tile bytes limit: 2*p overlap at offset 0 is rejected.
        // `pack_placed` only probes existing ends (`0` and `2*p`), so item 1 lands at `2*p`.
        let (tile_offsets, _, _, _) = pack_placed(&items[..2], 1, 0, Some(4), |_, _, overlap| overlap <= p);
        assert_eq!(tile_offsets, [0, 2 * p]);
        // When `ends` contains `2*p` inside item 0's `[0, 3*p)` span, a 1-page overlap (== p) is accepted while 2*p is rejected.
        let staged = [
            PlacedItem { size: 3 * p, alignment: p, kind: 0, address: 1 },
            PlacedItem { size: 2 * p, alignment: p, kind: 0, address: 2 },
            PlacedItem { size: 2 * p, alignment: p, kind: 0, address: 3 },
        ];
        let (staged_offsets, _, _, _) = pack_placed(&staged, 1, 0, Some(4), |a, b, overlap| {
            if a == 2 && b == 0 { overlap <= p } else { true }
        });
        assert_eq!(staged_offsets, [0, 0, 2 * p]);
    }
}
