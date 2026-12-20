use super::*;

#[test]
fn snapshots_decode_constants_carried_words_and_missing_slots() {
    let [i, generation] = constant_words(0x2000, 65536).unwrap();
    let slots = [[VIEW_TAG, i, generation, 0, 0, 0, 0, 0], [VIEW_TAG, 3, 1, 1, 2, 3, 4, 5]];
    let handles = [slots[0].as_ptr() as u64, slots[1].as_ptr() as u64, 0, u64::MAX];
    let mut out = [MaybeUninit::uninit(); 4];
    read_records_handles_uninit(&handles, &mut out);
    // SAFETY: all four lanes, including both invalid handles, were initialized.
    let words = out.map(|lane| unsafe { lane.assume_init() });
    assert!(matches!(record_from_words(words[0]), Some(DecodedRecord::Constant(0x2000, 65536))));
    assert!(staged_record(handles[0]).is_none());
    let Some(DecodedRecord::Staged(record)) = record_from_words(words[1]) else { panic!("missing staged record") };
    assert_eq!((record.i, record.generation, record.carried), (3, 1, [1, 2, 3, 4, 5]));
    assert!(words[2..].iter().all(|&w| w == [0; 4] && record_from_words(w).is_none()));
}

#[test]
#[should_panic]
fn batch_rejects_mismatched_output_length() {
    read_records_handles(&[0, 0], &mut [[0; 4]]);
}

#[test]
fn uninit_table_batch_initializes_only_the_requested_slots() {
    #[repr(align(32))]
    struct Bytes([u8; 65 * 32 + 16]);
    let bytes = Bytes(std::array::from_fn(|i| i.wrapping_mul(17) as u8));
    for offset in [0, 1, 7, 8, 15, 16] {
        let table = bytes.0[offset..].as_ptr() as u64;
        for len in [0, 1, 7, 8, 31, 32, 33, 64, 65] {
            let entries: Vec<_> = (0..len as u32).rev().map(|i| i | 0x8000_0000).collect();
            let mut out = [MaybeUninit::uninit(); 66];
            out[len].write([u64::MAX; 4]);
            read_records_table_batch_uninit(table, &entries, 0xff, &mut out[..len]);
            for (i, words) in out[..len].iter().enumerate() {
                // SAFETY: the complete requested prefix was initialized.
                assert_eq!(unsafe { words.assume_init() }, record_words(table + (len - 1 - i) as u64 * 32));
            }
            // SAFETY: explicitly initialized sentinel beyond the prefix.
            assert_eq!(unsafe { out[len].assume_init() }, [u64::MAX; 4]);
        }
    }
    for table in [0, u64::MAX - 30, u64::MAX] {
        let mut out = [MaybeUninit::uninit(); 3];
        read_records_table_batch_uninit(table, &[0, 1, 2], u32::MAX, &mut out);
        // SAFETY: missing and overflowing handles initialize to zero.
        assert!(out.iter().all(|v| unsafe { v.assume_init() } == [0; 4]));
    }
}

#[test]
fn batch_records_match_striped_reads_for_repeats_masked_indices_and_chunk_boundaries() {
    #[repr(align(32))]
    struct Table([[u64; 4]; 65]);
    let slots = Table(std::array::from_fn(|i| std::array::from_fn(|j| (4 * i + j) as u64)));
    let table = slots.0.as_ptr() as u64;
    for indices in [vec![], vec![4; 33], (0..65).collect(), vec![64, 0, 17, 1, 17, 12, 64]] {
        let entries: Vec<_> = indices.iter().map(|i| 0x8000_0000u32 | i).collect();
        let handles: Vec<_> = indices.iter().map(|&i| table + u64::from(i) * 32).collect();
        let expected: Vec<_> = handles.iter().copied().map(record_words).collect();
        let mut out = vec![[u64::MAX; 4]; entries.len()];
        read_records_table_batch(table, &entries, 0x7fff_ffff, &mut out);
        assert_eq!(out, expected);
        out.fill([u64::MAX; 4]);
        read_records_handles(&handles, &mut out);
        assert_eq!(out, expected);
    }
    // Missing slots use the caller's zero sentinel. Invalid ranges must
    // never wrap into a low address or leave an old scratch value behind.
    let mut out = [[1; 4]; 3];
    let bytes: [u8; 64] = std::array::from_fn(|i| i as u8);
    for offset in 0..16 {
        let h = bytes[offset..].as_ptr() as u64;
        read_records_handles(&[h, h, h], &mut out);
        assert_eq!(out, [record_words(h); 3]);
        let expected = std::array::from_fn(|i| {
            let start = offset + i * 8;
            u64::from_ne_bytes(bytes[start..start + 8].try_into().unwrap())
        });
        assert_eq!(out, [expected; 3]);
    }
    read_records_handles(&[0, table, u64::MAX], &mut out);
    assert_eq!(out, [[0; 4], slots.0[0], [0; 4]]);
    read_records_table_batch(u64::MAX - 15, &[0, 1, 2], u32::MAX, &mut out);
    assert_eq!(out, [[0; 4]; 3]);
    out.fill([1; 4]);
    read_records_table_batch(0, &[0, 1, 2], u32::MAX, &mut out);
    assert_eq!(out, [[0; 4]; 3]);
}

#[test]
fn read_records_table_batch_retries_on_concurrent_writer_in_any_stripe() {
    use std::sync::Barrier;
    use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
    // Exercise the production batching and fallback protocol with atomic
    // payloads so the race itself is well-defined in Rust.
    let slots = [const { [const { AtomicU64::new(0) }; 4] }; 64];
    let table = slots.as_ptr() as u64;
    let entries: [usize; 64] = std::array::from_fn(|i| i);
    let handle = |&i: &usize| table + i as u64 * 32;
    let store = |i, v| {
        let _writing = writing(handle(&i));
        for word in &slots[i] {
            word.store(v, Relaxed);
        }
    };
    let mut out = [[0u64; 4]; 64];
    let overlap = Barrier::new(2);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            overlap.wait();
            store(43, 1);
            overlap.wait();
        });
        let mut reads = 0;
        read_records_batch(&entries, &mut out, handle, |h| {
            let i = ((h - table) / 32) as usize;
            if i == 43 {
                reads += 1;
            }
            std::array::from_fn(|j| {
                if i == 43 && reads == 1 && j == 2 {
                    overlap.wait();
                    overlap.wait();
                }
                slots[i][j].load(Relaxed)
            })
        }, std::convert::identity);
        assert!(reads >= 2);
        assert_eq!(out[43], [1u64; 4]);
    });
    std::thread::scope(|scope| {
        for parity in 0..2 {
            let store = &store;
            scope.spawn(move || {
                for v in 2..100_002u64 {
                    store((v as usize * 34 + parity) % 64, v);
                }
            });
        }
        for _ in 0..100_000 {
            read_records_batch(&entries, &mut out, handle, |h| {
                let slot = &slots[((h - table) / 32) as usize];
                std::array::from_fn(|j| slot[j].load(Relaxed))
            }, std::convert::identity);
            for words in &out {
                let value = words[0];
                assert_eq!(*words, [value; 4]);
            }
        }
    });
}
