//! Independent synthetic experiments. Not linked into larp or used to select settings.
use std::sync::{Arc, Barrier, Weak, Mutex};
use std::sync::atomic::{AtomicUsize,Ordering};

#[repr(align(32))]
struct Page([u8;8192]);

// Ordinary RAM to check indexing and lifetime only. This is not a latency
// model for WC memory. Returning an Arc also pins the allocation's bytes
// against reuse, unlike a handle that merely pins the arena object.
#[derive(Clone)]
struct Upload {
    page: Arc<Page>,
    offset: usize,
    pitch: usize,
    width: usize,
    rows: usize,
    layers: usize,
}
impl Upload {
    fn read(&self,vector:bool) -> (Vec<u8>,bool) {
        assert!(self.width<=self.pitch);
        let rows=self.rows*self.layers;
        let mut result=vec![0u8;rows*self.width];
        let aligned=(self.page.0.as_ptr() as usize+self.offset)%32==0 && self.pitch%32==0;
        let simd=vector && aligned && self.width>=32 && std::is_x86_feature_detected!("avx2");
        for r in 0..rows {
            let at=self.offset+r*self.pitch;
            let row=&self.page.0[at..at+self.width];
            let out=&mut result[r*self.width..(r+1)*self.width];
            if simd {
                // SAFETY: the feature and start of every row are checked above.
                unsafe { row_avx2(row,out) }
            } else {
                out.copy_from_slice(row);
            }
        }
        (result,simd)
    }
}

#[target_feature(enable="avx2")]
unsafe fn row_avx2(src:&[u8],dst:&mut [u8]) {
    use std::arch::x86_64::*;
    assert_eq!(src.len(),dst.len());
    let end=src.len()/32*32;
    // SAFETY: aligned reads stay within src, stores may be unaligned,
    // the two slices are disjoint. The tail never reads padding.
    unsafe {
        _mm_mfence();
        for i in (0..end).step_by(32) {
            let v=_mm256_stream_load_si256(src.as_ptr().add(i).cast());
            _mm256_storeu_si256(dst.as_mut_ptr().add(i).cast(),v);
        }
    }
    dst[end..].copy_from_slice(&src[end..]);
}

#[test]
fn u01_aligned_unaligned_pitch_tail_slices_and_scalar_fallback() {
    let page=Arc::new(Page(std::array::from_fn(|i| (i*19+i/512) as u8)));
    let mut paths=[0;2];
    for width in [1,31,32,49,64,81] {
        for offset in [0,1,31,32,512] {
            for pitch in [96,97,112,128,256] {
                let u=Upload { page:page.clone(),offset,pitch,width,rows:4,layers:3 };
                let expected:Vec<_>=(0..12).flat_map(|i| &page.0[offset+i*pitch..offset+i*pitch+width]).copied().collect();
                let (simd,used)=u.read(true);
                paths[usize::from(used)]+=1;
                assert_eq!(u.read(false).0,expected);
                assert_eq!(simd,expected);
                assert_eq!(used,offset%32==0 && pitch%32==0 && width>=32 && std::is_x86_feature_detected!("avx2"));
            }
        }
    }
    println!("150 layouts: scalar {}, AVX2 {}",paths[0],paths[1]);
    assert!(paths[0]>0 && paths[1]>0);
}

#[test]
fn u01_release_race_pinned_slice_vs_reusing_storage() {
    let mut original=Arc::new(Page([83;8192]));
    let plan=Upload{page:original.clone(),offset:64,pitch:256,width:81,rows:5,layers:2};
    let handle=Mutex::new(Some(plan));
    let gate=Barrier::new(7);
    let readers=AtomicUsize::new(0);
    std::thread::scope(|s| {
        for _ in 0..6 {
            s.spawn(|| {
                let u=handle.lock().unwrap().as_ref().unwrap().clone();
                gate.wait();
                gate.wait();
                for _ in 0..1000 {
                    let (data,_)=u.read(true);
                    assert_eq!(data,[83u8;810]);
                }
                readers.fetch_add(1,Ordering::Relaxed);
                gate.wait();
            });
        }
        gate.wait();
        *handle.lock().unwrap()=None;
        assert!(Arc::get_mut(&mut original).is_none());
        gate.wait();
        gate.wait();
    });
    assert_eq!(readers.load(Ordering::Relaxed),6);
    Arc::get_mut(&mut original).unwrap().0.fill(99);
    // Counterexample: an allocation reference alone need not pin its contents.
    let reusable=Arc::new(Mutex::new([83u8;32]));
    let unpinned=reusable.clone();
    reusable.lock().unwrap().fill(99);
    assert_ne!(*unpinned.lock().unwrap(),[83u8;32]);
}

#[test]
fn direct_heap_dirty_unit_must_exclude_owned_bytes_and_inflight_reads() {
    let mut gpu=[2u8;512];
    let mut title=[2u8;512];
    title[251..265].fill(3);
    gpu[256..260].fill(9);
    let mut expected=gpu;
    expected[251..256].fill(3);
    expected[260..265].fill(3);
    // A coarse 256-byte dirty range would overwrite the GPU-only subrange.
    let naive=title;
    assert_ne!(naive,expected);
    let reader=gpu;
    let mut pending=Vec::new();
    for region in [251..256,260..265] {
        pending.push((region.clone(),title[region].to_vec()));
    }
    assert_eq!(gpu,reader);
    // A later CPU update before the first batch has landed.
    title[262..265].fill(7);
    pending.push((262..265,title[262..265].to_vec()));
    for (region,data) in pending { gpu[region].copy_from_slice(&data); }
    expected[262..265].fill(7);
    assert_eq!(gpu,expected);
    let mixed_fence=|ordinary:usize,heap:usize| ordinary!=0 || heap!=0;
    assert!(mixed_fence(1,0));
    assert!(!mixed_fence(0,0));
}

#[test]
fn u02_weak_queue_failure_is_retryable_and_old_generations_do_not_publish() {
    let mut queue:Vec<(u64,Weak<Mutex<Option<Vec<u8>>>>)>=Vec::new();
    let obsolete=Arc::new(Mutex::new(None));
    queue.push((1,Arc::downgrade(&obsolete)));
    drop(obsolete);
    let live=Arc::new(Mutex::new(None));
    queue.push((2,Arc::downgrade(&live)));
    for (generation,entry) in queue {
        if let Some(slot)=entry.upgrade() {
            assert_eq!(generation,2);
            // Failure must not become a final cached None.
            let allocation:Option<Vec<u8>>=None;
            if let Some(resource)=allocation { *slot.lock().unwrap()=Some(resource); }
        }
    }
    assert!(live.lock().unwrap().is_none());
    let creates=AtomicUsize::new(0);
    std::thread::scope(|s| {
        for _ in 0..8 {
            s.spawn(|| {
                let mut slot=live.lock().unwrap();
                slot.get_or_insert_with(|| {
                    creates.fetch_add(1,Ordering::Relaxed);
                    vec![42;256]
                });
            });
        }
    });
    assert_eq!(creates.load(Ordering::Relaxed),1);
    assert_eq!(live.lock().unwrap().as_ref().unwrap().len(),256);
}

#[test]
fn geometry_budget_and_rt_identity_are_independent_conditions() {
    let big=256u64<<20;
    let used=64u64<<20;
    let delta=big.checked_sub(used).unwrap();
    assert_eq!(delta,192<<20);
    let can_afford=|buffers:u64,room:u64| delta.checked_mul(buffers).is_some_and(|x| x<=room);
    assert!(can_afford(6,1247<<20));
    assert!(!can_afford(7,1247<<20));
    assert!(!can_afford(u64::MAX,1247<<20));
    // A shape-only key would treat all three as the same geometry.
    let a=(53,6,0,97,false);
    for b in [(53,6,0,98,false),(53,6,0,97,true),(53,6,1,97,false)] {
        assert_eq!((a.0,a.1),(b.0,b.1));
        assert_ne!(a,b);
    }
}
