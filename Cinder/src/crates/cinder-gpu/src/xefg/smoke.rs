use crate::xefg;
use windows::{
    Win32::{
        Graphics::{
            Direct3D::D3D_FEATURE_LEVEL_12_0,
            Direct3D12::*,
            Dxgi::{Common::*, *},
        },
        UI::WindowsAndMessaging::*,
    },
    core::w,
};
#[test]
#[ignore = "requires a DX12 adapter and Intel runtime DLLs beside the isolated test binary"]
fn native_xess_frame_generation() {
    // SAFETY: hidden window and test device owned by this thread. Wait for the
    // direct queue before releasing any resources or resizing the proxy.
    unsafe {
        let mut debug: Option<ID3D12Debug> = None;
        if D3D12GetDebugInterface(&mut debug).is_ok() {
            debug.unwrap().EnableDebugLayer();
            println!("DX12 debug layer on");
        }
        xefg::available().unwrap();
        let factory: IDXGIFactory2 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0)).unwrap();
        let adapter = factory.EnumAdapters1(0).unwrap();
        let name = adapter.GetDesc1().unwrap().Description;
        println!(
            "GPU {}",
            String::from_utf16_lossy(&name).trim_end_matches('\0')
        );
        let mut device: Option<ID3D12Device> = None;
        D3D12CreateDevice(&adapter, D3D_FEATURE_LEVEL_12_0, &mut device).unwrap();
        let dev = device.unwrap();
        let queue: ID3D12CommandQueue = dev
            .CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC::default())
            .unwrap();
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("STATIC"),
            w!("XeFG check"),
            WS_POPUP,
            0,
            0,
            1280,
            720,
            None,
            None,
            None,
            None,
        )
        .unwrap();
        let desc = DXGI_SWAP_CHAIN_DESC1 {
            Width: 1280,
            Height: 720,
            Format: DXGI_FORMAT_R8G8B8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 3,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
            Flags: DXGI_SWAP_CHAIN_FLAG_ALLOW_TEARING.0 as _,
            ..Default::default()
        };
        let (chain, mut proxy) = xefg::Proxy::create(&dev, &factory, &queue, hwnd, &desc, crate::dlssfg::Request::stock()).unwrap();
        println!("XeFG proxy ready");
        let tex = |w: u64, h: u32, fmt, state| {
            let props = D3D12_HEAP_PROPERTIES {
                Type: D3D12_HEAP_TYPE_DEFAULT,
                ..Default::default()
            };
            let d = D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
                Width: w,
                Height: h,
                DepthOrArraySize: 1,
                MipLevels: 1,
                Format: fmt,
                SampleDesc: desc.SampleDesc,
                ..Default::default()
            };
            let mut t: Option<ID3D12Resource> = None;
            dev.CreateCommittedResource(&props, D3D12_HEAP_FLAG_NONE, &d, state, None, &mut t)
                .unwrap();
            t.unwrap()
        };
        let state = D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE;
        let depth = tex(960, 540, DXGI_FORMAT_R32_FLOAT, state);
        let mv = tex(960, 540, DXGI_FORMAT_R16G16_FLOAT, state);
        let hud = tex(1280, 720, desc.Format, D3D12_RESOURCE_STATE_COPY_DEST);
        let fence: ID3D12Fence = dev.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
        let mut total = 0;
        let eye = [
            [1., 0., 0., 0.],
            [0., 1., 0., 0.],
            [0., 0., 1., 0.],
            [0., 0., 0., 1.],
        ];
        for id in 1..=16u32 {
            crate::reflex::tick_begin();
            crate::reflex::frame_built();
            crate::reflex::tick_end();
            crate::reflex::frame_posted(0);
            crate::reflex::submit_begin();
            let token = crate::reflex::present_begin();
            let present_id = crate::reflex::xell_present_id().unwrap();
            assert_eq!(present_id, token as u32);
            let alloc: ID3D12CommandAllocator = dev
                .CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT)
                .unwrap();
            let list: ID3D12GraphicsCommandList = dev
                .CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &alloc, None)
                .unwrap();
            let data = xefg::Constants {
                view: eye,
                projection: eye,
                scale: [1., 1.],
                reset: u32::from(id == 1),
                ms: 33.33,
                ..Default::default()
            };
            let back: ID3D12Resource = chain.GetBuffer(chain.GetCurrentBackBufferIndex()).unwrap();
            proxy
                .prepare(
                    &list,
                    present_id,
                    &data,
                    &depth,
                    &mv,
                    [960, 540],
                    Some((&hud, [1280, 720], D3D12_RESOURCE_STATE_COPY_DEST)),
                )
                .unwrap();
            list.Close().unwrap();
            queue.ExecuteCommandLists(&[Some(windows::core::Interface::cast(&list).unwrap())]);
            chain.Present(0, DXGI_PRESENT_ALLOW_TEARING).ok().unwrap();
            crate::reflex::present_end(token);
            assert!(crate::reflex::xell_present_id().is_none());
            let result = proxy.presented();
            println!("frame {id} {result:?}");
            if result == Ok(true) {
                total += 1;
            }
            queue.Signal(&fence, id as u64).unwrap();
            let start = std::time::Instant::now();
            while fence.GetCompletedValue() < id as u64 {
                assert!(start.elapsed().as_secs() < 10);
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            dev.GetDeviceRemovedReason().unwrap();
            drop(back);
            if id == 8 {
                proxy.enable(false).unwrap();
                chain
                    .ResizeBuffers(
                        3,
                        1280,
                        720,
                        desc.Format,
                        DXGI_SWAP_CHAIN_FLAG_ALLOW_TEARING,
                    )
                    .unwrap();
            }
        }
        proxy.enable(false).unwrap();
        drop(chain);
        drop(proxy);
        DestroyWindow(hwnd).unwrap();
        assert!(total >= 12, "too few generated frames: {total}");
        assert!(!xefg::active());
        println!("confirmed {total} generated");
    }
}
