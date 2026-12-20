//! The staging queue is process-global. Only the isolated child creates a host.
use super::{kernel_write_begins, kernel_wrote, our_write, writing};
use crate::heapfeed::{self, Queued};
use windows::Win32::Graphics::Direct3D12::D3D12_RANGE;

fn uploads(number: u64) -> Vec<(usize, Vec<u8>)> {
    let Some((sent, gpu)) = heapfeed::take_for_send(number) else { return Vec::new() };
    fn read(q: &Queued) -> (usize, Vec<u8>) {
        let begin = q.offset as usize;
        let range = D3D12_RANGE { Begin: begin, End: begin + q.len as usize };
        let mut data = std::ptr::null_mut();
        // SAFETY: the queued range is live for this call; unmap writes nothing.
        unsafe {
            q.buffer.Map(0, Some(&range), Some(&mut data)).expect("map staging");
            let bytes = std::slice::from_raw_parts(data.cast::<u8>().add(begin), q.len as usize).to_vec();
            q.buffer.Unmap(0, Some(&D3D12_RANGE { Begin: 0, End: 0 }));
            (q.at as usize, bytes)
        }
    }
    let values: Vec<_> = sent.iter().map(read).collect();
    if std::env::var_os("NEXT_TEST_READBACK").is_some() {
        check_gpu(&sent, &gpu, &values);
    }
    values
}

#[test]
#[ignore = "requires a D3D12 adapter and a fresh process for the fed heap"]
fn completed_writes_reach_the_upload_queue() {
    const FLAG: &str = "NEXT_TEST_FED_CHILD";
    if std::env::var_os(FLAG).is_none() {
        let name = "watch::fed_tests::completed_writes_reach_the_upload_queue";
        let child = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", name, "--nocapture"]).env(FLAG, "1").arg("--ignored").output().unwrap();
        let output = String::from_utf8_lossy(&child.stdout);
        println!("{output}\n{}", String::from_utf8_lossy(&child.stderr));
        assert!(child.status.success() && output.contains("1 passed") && output.contains("staging verified"));
        return;
    }
    const N: usize = 128 << 10;
    let memory = vec![0u8; N+64].leak();
    let ptr = memory.as_mut_ptr() as usize + 32;
    heapfeed::hooked();
    assert!(heapfeed::fill(&crate::shadow::Shadow::test_fed(ptr, N)));
    assert_eq!(uploads(1), vec![(0, vec![0; N])]);
    // Negative control: writing the bytes and opening the watch is insufficient.
    kernel_write_begins(ptr+20, 8);
    memory[52..60].fill(0x12);
    assert!(uploads(2).is_empty());
    kernel_wrote(ptr+20, 8);
    assert_eq!(uploads(3), vec![(20,vec![0x12;8])]);
    for (a,len) in [(ptr-32,32),(ptr+N,32),(ptr,0),(usize::MAX-16,32)] {
        kernel_wrote(a,len);
        drop(writing(a,len.min(16)));
    }
    assert!(uploads(4).is_empty());
    {
        let _write = writing(ptr+65530, 32);
        memory[32+65530..32+65562].fill(0xa5);
        assert!(uploads(5).is_empty());
    }
    assert_eq!(uploads(6),vec![(65530,vec![0xa5;32])]);
    kernel_wrote(ptr-8, 10);
    kernel_wrote(ptr+N-2, 4);
    assert_eq!(uploads(7),vec![(0,vec![0;2]),(N-2,vec![0;2])]);
    heapfeed::cards_own(&[(ptr+105,ptr+110)]);
    kernel_wrote(ptr+100, 15);
    assert_eq!(uploads(8),vec![(100,vec![0;5]),(110,vec![0;5])]);
    heapfeed::cards_own(&[]);
    our_write(ptr+8, 4, || memory[40..44].fill(42));
    assert_eq!(uploads(9),vec![(8,vec![42;4])]);
    // Concurrent notifications of overlapping completed writes. Do not race
    // ordinary Rust writes against the reader. Last publication must win.
    memory[32+200..32+240].fill(7);
    std::thread::scope(|scope| {
        for a in [200,208,216,224] {
            scope.spawn(move || kernel_wrote(ptr+a,16));
        }
    });
    let copies = uploads(10);
    assert_eq!(copies.iter().map(|(_,v)| v.len()).sum::<usize>(),64);
    assert!(copies.iter().all(|(_,v)| v.iter().all(|&b| b==7)));
    {
        let _write = writing(ptr+210,12);
        memory[32+210..32+222].fill(9);
    }
    assert_eq!(uploads(11),vec![(210,vec![9;12])]);
    assert!(uploads(12).is_empty());
    println!("staging verified");
}

// Test-only COPY queue. Separate Execute calls let the buffer decay to
// COMMON between upload and readback. No changes to the runtime's queues.
fn check_gpu(sent: &[Queued], gpu: &windows::Win32::Graphics::Direct3D12::ID3D12Resource, expected: &[(usize,Vec<u8>)]) {
    use windows::Win32::Graphics::Direct3D12::*;
    use windows::core::Interface;
    let host = crate::host::host().unwrap();
    let size = 128 << 10;
    let readback = host.read_back_buffer(crate::hostmem::Pool::ReadBack, size).unwrap();
    // SAFETY: isolated test, fresh allocator per list, all ranges fit the
    // dedicated buffer and its staging slices. Keep everything to fence 1.
    unsafe {
        let kind = D3D12_COMMAND_LIST_TYPE_COPY;
        let queue: ID3D12CommandQueue = host.device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC {
            Type: kind, ..Default::default()
        }).unwrap();
        let make = || {
            let a: ID3D12CommandAllocator = host.device.CreateCommandAllocator(kind).unwrap();
            let l: ID3D12GraphicsCommandList = host.device.CreateCommandList(0,kind,&a,None).unwrap();
            (a,l)
        };
        let (_a,upload) = make();
        let (_b,copy) = make();
        for q in sent {
            assert!(q.at+q.len<=size);
            upload.CopyBufferRegion(gpu,q.at,&q.buffer,q.offset,q.len);
        }
        upload.Close().unwrap();
        copy.CopyBufferRegion(&readback,0,gpu,0,size);
        copy.Close().unwrap();
        let fence: ID3D12Fence = host.device.CreateFence(0,D3D12_FENCE_FLAG_NONE).unwrap();
        for list in [&upload,&copy] {
            queue.ExecuteCommandLists(&[Some(list.cast::<ID3D12CommandList>().unwrap())]);
        }
        queue.Signal(&fence,1).unwrap();
        let start = std::time::Instant::now();
        while fence.GetCompletedValue()==0 {
            assert!(start.elapsed().as_secs()<10,"GPU readback timeout");
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert_eq!(fence.GetCompletedValue(),1);
        let mut ptr = std::ptr::null_mut();
        readback.Map(0,None,Some(&mut ptr)).unwrap();
        let data=std::slice::from_raw_parts(ptr.cast::<u8>(),size as usize);
        for (at,bytes) in expected {
            assert_eq!(&data[*at..*at+bytes.len()],bytes.as_slice());
        }
        readback.Unmap(0,Some(&D3D12_RANGE { Begin:0,End:0 }));
        println!("GPU COPY readback passed: {} ranges",expected.len());
    }
}
