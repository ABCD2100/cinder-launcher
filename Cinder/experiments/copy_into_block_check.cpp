// Offline #2259 hardware verifier for RX 7900 XT (D3D12 Enhanced Barriers + Agility SDK).
// Never touches Larp/src or bin/larp.exe.

#define NOMINMAX
#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <d3d12.h>
#include <dxgi1_6.h>
#include <wrl/client.h>

#include <algorithm>
#include <array>
#include <cassert>
#include <cstdint>
#include <cstdio>
#include <cstring>
#include <filesystem>
#include <string>
#include <vector>

using Microsoft::WRL::ComPtr;

namespace {

constexpr uint32_t kLayoutUndefined = 0xFFFFFFFFu;
constexpr uint32_t kLayoutCommon = 0;
constexpr uint32_t kLayoutGenericRead = 1;
constexpr uint32_t kLayoutRenderTarget = 2;
constexpr uint32_t kLayoutUnorderedAccess = 3;
constexpr uint32_t kLayoutShaderResource = 6;
constexpr uint32_t kLayoutCopySource = 7;
constexpr uint32_t kLayoutCopyDest = 8;
constexpr uint32_t kLayoutDirectGenericRead = 19;

constexpr uint32_t kAccessCommon = 0;
constexpr uint32_t kAccessCopyDest = 0x400;
constexpr uint32_t kAccessCopySource = 0x800;
constexpr uint32_t kAccessShaderResource = 0x80;
constexpr uint32_t kAccessNoAccess = 0x80000000u;

constexpr uint32_t kSyncNone = 0;
constexpr uint32_t kSyncAll = 0x1;
constexpr uint32_t kSyncCopy = 0x200;

constexpr std::array<uint32_t, 6> kWhole = {0xFFFFFFFFu, 0, 0, 0, 0, 0};

bool holds(uint32_t layout, uint32_t access) {
    switch (access) {
        case kAccessShaderResource:
            return layout == 0 || layout == 1 || layout == 6 || layout == 18 || layout == 19 || layout == 21;
        case kAccessCopySource:
            return layout == 0 || layout == 1 || layout == 7 || layout == 18 || layout == 19 || layout == 22;
        case kAccessCopyDest:
            return layout == 0 || layout == 8 || layout == 18 || layout == 23;
        default:
            return false;
    }
}

bool subresource_in_range(std::array<uint32_t, 3> shape, std::array<uint32_t, 6> sub, uint32_t subresource) {
    uint64_t total = static_cast<uint64_t>(shape[0]) * shape[1] * shape[2];
    if (subresource >= total) return false;
    if (sub[1] == 0) {
        return sub[0] == 0xFFFFFFFFu || sub[0] == subresource;
    }
    uint32_t mips = shape[0];
    uint32_t slices = shape[1];
    uint32_t mip = subresource % mips;
    uint32_t slice = (subresource / mips) % slices;
    uint32_t plane = subresource / (mips * slices);
    return mip >= sub[0] && mip < sub[0] + sub[1]
        && slice >= sub[2] && slice < sub[2] + sub[3]
        && plane >= sub[4] && plane < sub[4] + sub[5];
}

int64_t resolve_subresource_layout(
    std::array<uint32_t, 3> shape,
    uint32_t initial,
    const std::vector<std::pair<std::array<uint32_t, 6>, uint32_t>>& entries,
    uint32_t subresource)
{
    uint64_t total = static_cast<uint64_t>(shape[0]) * shape[1] * shape[2];
    if (subresource >= total) return -1;
    uint32_t layout = initial;
    for (const auto& e : entries) {
        if (subresource_in_range(shape, e.first, subresource)) {
            layout = e.second;
        }
    }
    return static_cast<int64_t>(layout);
}

enum class CopyBracketKind { Invalid, Unbracketed, Around };
struct CopyBracket {
    CopyBracketKind kind;
    uint32_t layout;
};

CopyBracket copy_bracket(int64_t layout) {
    if (layout < 0) return {CopyBracketKind::Invalid, 0};
    uint32_t u = static_cast<uint32_t>(layout);
    if (holds(u, kAccessCopySource)) return {CopyBracketKind::Unbracketed, u};
    return {CopyBracketKind::Around, u};
}

std::array<D3D12_TEXTURE_BARRIER, 2> make_around(ID3D12Resource* res, uint32_t subresource, uint32_t layout) {
    D3D12_BARRIER_SYNC sync = (layout == kLayoutUndefined)
        ? D3D12_BARRIER_SYNC_NONE
        : D3D12_BARRIER_SYNC_ALL;
    D3D12_BARRIER_ACCESS held = (layout == kLayoutUndefined)
        ? D3D12_BARRIER_ACCESS_NO_ACCESS
        : D3D12_BARRIER_ACCESS_COMMON;

    D3D12_TEXTURE_BARRIER to{};
    to.SyncBefore = sync;
    to.SyncAfter = D3D12_BARRIER_SYNC_COPY;
    to.AccessBefore = held;
    to.AccessAfter = D3D12_BARRIER_ACCESS_COPY_SOURCE;
    to.LayoutBefore = static_cast<D3D12_BARRIER_LAYOUT>(layout);
    to.LayoutAfter = D3D12_BARRIER_LAYOUT_COPY_SOURCE;
    to.pResource = res;
    to.Subresources = {subresource, 0, 0, 0, 0, 0};
    to.Flags = D3D12_TEXTURE_BARRIER_FLAG_NONE;

    D3D12_TEXTURE_BARRIER back{};
    back.SyncBefore = D3D12_BARRIER_SYNC_COPY;
    back.SyncAfter = sync;
    back.AccessBefore = D3D12_BARRIER_ACCESS_COPY_SOURCE;
    back.AccessAfter = held;
    back.LayoutBefore = D3D12_BARRIER_LAYOUT_COPY_SOURCE;
    back.LayoutAfter = static_cast<D3D12_BARRIER_LAYOUT>(layout);
    back.pResource = res;
    back.Subresources = {subresource, 0, 0, 0, 0, 0};
    back.Flags = D3D12_TEXTURE_BARRIER_FLAG_NONE;

    return {to, back};
}

D3D12_GLOBAL_BARRIER make_copy_before() {
    D3D12_GLOBAL_BARRIER g{};
    g.SyncBefore = D3D12_BARRIER_SYNC_ALL;
    g.SyncAfter = D3D12_BARRIER_SYNC_COPY;
    g.AccessBefore = D3D12_BARRIER_ACCESS_COMMON;
    g.AccessAfter = D3D12_BARRIER_ACCESS_COMMON;
    return g;
}

D3D12_GLOBAL_BARRIER make_copy_after() {
    D3D12_GLOBAL_BARRIER g{};
    g.SyncBefore = D3D12_BARRIER_SYNC_COPY;
    g.SyncAfter = D3D12_BARRIER_SYNC_ALL;
    g.AccessBefore = D3D12_BARRIER_ACCESS_COPY_SOURCE | D3D12_BARRIER_ACCESS_COPY_DEST;
    g.AccessAfter = D3D12_BARRIER_ACCESS_COMMON;
    return g;
}

void record_texture_barrier(ID3D12GraphicsCommandList7* list, const D3D12_TEXTURE_BARRIER& b) {
    D3D12_BARRIER_GROUP g{};
    g.Type = D3D12_BARRIER_TYPE_TEXTURE;
    g.NumBarriers = 1;
    g.pTextureBarriers = &b;
    list->Barrier(1, &g);
}

void record_global_barrier(ID3D12GraphicsCommandList7* list, const D3D12_GLOBAL_BARRIER& b) {
    D3D12_BARRIER_GROUP g{};
    g.Type = D3D12_BARRIER_TYPE_GLOBAL;
    g.NumBarriers = 1;
    g.pGlobalBarriers = &b;
    list->Barrier(1, &g);
}

void check_hr(HRESULT hr, const char* what) {
    if (FAILED(hr)) {
        std::fprintf(stderr, "FATAL: %s failed with HRESULT=0x%08X\n", what, static_cast<unsigned>(hr));
        std::exit(1);
    }
}

void run_logic_tests() {
    for (uint32_t l : {kLayoutCommon, kLayoutGenericRead, kLayoutCopySource, kLayoutDirectGenericRead}) {
        assert(holds(l, kAccessCopySource));
    }
    for (uint32_t l : {kLayoutRenderTarget, kLayoutUnorderedAccess, kLayoutCopyDest, kLayoutShaderResource, kLayoutUndefined}) {
        assert(!holds(l, kAccessCopySource));
    }

    std::array<uint32_t, 3> shape = {4, 3, 1};
    uint32_t mip2_slice0 = 2;
    uint32_t mip1_slice2 = 1 + 2 * 4;
    std::vector<std::pair<std::array<uint32_t, 6>, uint32_t>> entries = {
        {kWhole, kLayoutShaderResource},
        {{mip2_slice0, 0, 0, 0, 0, 0}, kLayoutRenderTarget},
        {{1, 2, 1, 2, 0, 1}, kLayoutUnorderedAccess},
        {{0, 0, 0, 0, 0, 0}, kLayoutCopySource},
    };
    auto b_rt = copy_bracket(resolve_subresource_layout(shape, kLayoutCommon, entries, mip2_slice0));
    assert(b_rt.kind == CopyBracketKind::Around && b_rt.layout == kLayoutRenderTarget);
    auto b_uav = copy_bracket(resolve_subresource_layout(shape, kLayoutCommon, entries, mip1_slice2));
    assert(b_uav.kind == CopyBracketKind::Around && b_uav.layout == kLayoutUnorderedAccess);
    auto b_copy = copy_bracket(resolve_subresource_layout(shape, kLayoutCommon, entries, 0));
    assert(b_copy.kind == CopyBracketKind::Unbracketed);
    auto b_oob = copy_bracket(resolve_subresource_layout(shape, kLayoutCommon, entries, 12));
    assert(b_oob.kind == CopyBracketKind::Invalid);
    std::printf("[logic] copy_bracket + resolve_subresource_layout assertions passed.\n");
}

struct DebugReport {
    uint32_t errors = 0;
    uint32_t warnings = 0;
    std::vector<std::string> messages;
};

DebugReport drain_info_queue(ID3D12InfoQueue* iq) {
    DebugReport rep;
    if (!iq) return rep;
    UINT64 count = iq->GetNumStoredMessages();
    for (UINT64 i = 0; i < count; ++i) {
        SIZE_T len = 0;
        if (FAILED(iq->GetMessage(i, nullptr, &len)) || len == 0) continue;
        std::vector<uint8_t> buf(len);
        auto* msg = reinterpret_cast<D3D12_MESSAGE*>(buf.data());
        if (SUCCEEDED(iq->GetMessage(i, msg, &len))) {
            if (msg->Severity == D3D12_MESSAGE_SEVERITY_CORRUPTION || msg->Severity == D3D12_MESSAGE_SEVERITY_ERROR) {
                ++rep.errors;
            } else if (msg->Severity == D3D12_MESSAGE_SEVERITY_WARNING) {
                ++rep.warnings;
            }
            if (msg->Severity <= D3D12_MESSAGE_SEVERITY_WARNING && rep.messages.size() < 8) {
                rep.messages.emplace_back(msg->pDescription ? msg->pDescription : "(null)");
            }
        }
    }
    iq->ClearStoredMessages();
    return rep;
}

struct GpuCtx {
    ComPtr<ID3D12DeviceFactory> factory;
    ComPtr<ID3D12Device10> device;
    ComPtr<ID3D12InfoQueue> info_queue;
    ComPtr<ID3D12CommandQueue> queue;
    ComPtr<ID3D12CommandAllocator> alloc;
    ComPtr<ID3D12GraphicsCommandList7> list;
    ComPtr<ID3D12Fence> fence;
    HANDLE event = nullptr;
    uint64_t fence_val = 0;

    void flush_and_reset() {
        check_hr(list->Close(), "Close command list");
        ID3D12CommandList* lists[] = {list.Get()};
        queue->ExecuteCommandLists(1, lists);
        ++fence_val;
        check_hr(queue->Signal(fence.Get(), fence_val), "Signal");
        if (fence->GetCompletedValue() < fence_val) {
            check_hr(fence->SetEventOnCompletion(fence_val, event), "SetEventOnCompletion");
            DWORD wait = WaitForSingleObject(event, 10000);
            if (wait != WAIT_OBJECT_0) {
                std::fprintf(stderr, "FATAL: GPU fence wait timed out\n");
                std::exit(1);
            }
        }
        HRESULT removed = device->GetDeviceRemovedReason();
        if (FAILED(removed)) {
            std::fprintf(stderr, "FATAL: Device removed 0x%08X\n", static_cast<unsigned>(removed));
            std::exit(1);
        }
        check_hr(alloc->Reset(), "Reset allocator");
        check_hr(list->Reset(alloc.Get(), nullptr), "Reset command list");
    }
};

std::string find_agility_dir() {
    wchar_t exe_path[MAX_PATH]{};
    GetModuleFileNameW(nullptr, exe_path, MAX_PATH);
    std::filesystem::path p = std::filesystem::path(exe_path).parent_path();
    std::string rel;
    for (int i = 0; i < 4; ++i) {
        auto cand = p / "bin" / "D3D12";
        if (std::filesystem::exists(cand / "D3D12Core.dll")) {
            return rel + "bin\\D3D12";
        }
        if (std::filesystem::exists(p / "D3D12" / "D3D12Core.dll")) {
            return rel.empty() ? std::string(".\\D3D12") : (rel + "D3D12");
        }
        p = p.parent_path();
        rel += "..\\";
    }
    return {};
}

GpuCtx init_gpu() {
    GpuCtx ctx;
    std::string agility = find_agility_dir();
    if (agility.empty()) {
        std::fprintf(stderr, "FATAL: could not locate bin/D3D12/D3D12Core.dll\n");
        std::exit(1);
    }
    std::printf("[env] Agility SDK path: %s\n", agility.c_str());

    ComPtr<ID3D12SDKConfiguration> cfg;
    check_hr(D3D12GetInterface(CLSID_D3D12SDKConfiguration, IID_PPV_ARGS(&cfg)), "D3D12GetInterface(SDKConfig)");
    ComPtr<ID3D12SDKConfiguration1> cfg1;
    check_hr(cfg.As(&cfg1), "QI ID3D12SDKConfiguration1");
    check_hr(cfg1->CreateDeviceFactory(620, agility.c_str(), IID_PPV_ARGS(&ctx.factory)), "CreateDeviceFactory(620)");

    ComPtr<ID3D12Debug> debug;
    HRESULT hr_dbg = ctx.factory->GetConfigurationInterface(CLSID_D3D12Debug, IID_PPV_ARGS(&debug));
    bool debug_on = false;
    if (SUCCEEDED(hr_dbg) && debug) {
        debug->EnableDebugLayer();
        debug_on = true;
        std::printf("[env] D3D12 Debug Layer enabled via Agility SDK factory\n");
    } else {
        std::printf("[env] D3D12 Debug Layer unavailable (HRESULT=0x%08X)\n", static_cast<unsigned>(hr_dbg));
    }

    ComPtr<IDXGIFactory6> dxgi;
    check_hr(CreateDXGIFactory1(IID_PPV_ARGS(&dxgi)), "CreateDXGIFactory1");
    ComPtr<IDXGIAdapter1> adapter;
    DXGI_ADAPTER_DESC1 desc{};
    for (UINT i = 0; dxgi->EnumAdapterByGpuPreference(i, DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE, IID_PPV_ARGS(&adapter)) != DXGI_ERROR_NOT_FOUND; ++i) {
        adapter->GetDesc1(&desc);
        if (desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE) {
            adapter.Reset();
            continue;
        }
        break;
    }
    if (!adapter) {
        std::fprintf(stderr, "FATAL: no hardware DXGI adapter found\n");
        std::exit(1);
    }
    std::printf("[env] Adapter: %ls (Vendor=0x%04X, Device=0x%04X)\n", desc.Description, desc.VendorId, desc.DeviceId);

    check_hr(ctx.factory->CreateDevice(adapter.Get(), D3D_FEATURE_LEVEL_12_0, IID_PPV_ARGS(&ctx.device)), "CreateDevice");
    if (debug_on && SUCCEEDED(ctx.device.As(&ctx.info_queue)) && ctx.info_queue) {
        ctx.info_queue->ClearStoredMessages();
    }

    D3D12_COMMAND_QUEUE_DESC qd{};
    qd.Type = D3D12_COMMAND_LIST_TYPE_DIRECT;
    check_hr(ctx.device->CreateCommandQueue(&qd, IID_PPV_ARGS(&ctx.queue)), "CreateCommandQueue");
    check_hr(ctx.device->CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT, IID_PPV_ARGS(&ctx.alloc)), "CreateCommandAllocator");
    check_hr(ctx.device->CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, ctx.alloc.Get(), nullptr, IID_PPV_ARGS(&ctx.list)), "CreateCommandList");
    check_hr(ctx.device->CreateFence(0, D3D12_FENCE_FLAG_NONE, IID_PPV_ARGS(&ctx.fence)), "CreateFence");
    ctx.event = CreateEventW(nullptr, FALSE, FALSE, nullptr);
    assert(ctx.event != nullptr);
    return ctx;
}

ComPtr<ID3D12Resource> make_buffer(ID3D12Device* dev, uint64_t bytes, D3D12_HEAP_TYPE heap_type, D3D12_RESOURCE_STATES initial) {
    D3D12_HEAP_PROPERTIES hp{};
    hp.Type = heap_type;
    D3D12_RESOURCE_DESC rd{};
    rd.Dimension = D3D12_RESOURCE_DIMENSION_BUFFER;
    rd.Width = bytes;
    rd.Height = 1;
    rd.DepthOrArraySize = 1;
    rd.MipLevels = 1;
    rd.Format = DXGI_FORMAT_UNKNOWN;
    rd.SampleDesc = {1, 0};
    rd.Layout = D3D12_TEXTURE_LAYOUT_ROW_MAJOR;
    ComPtr<ID3D12Resource> buf;
    check_hr(dev->CreateCommittedResource(&hp, D3D12_HEAP_FLAG_NONE, &rd, initial, nullptr, IID_PPV_ARGS(&buf)), "CreateBuffer");
    return buf;
}

ComPtr<ID3D12Resource> make_texture(
    ID3D12Device10* dev, uint32_t w, uint32_t h, uint16_t mips, uint16_t slices,
    D3D12_RESOURCE_FLAGS flags, D3D12_BARRIER_LAYOUT initial)
{
    D3D12_HEAP_PROPERTIES hp{};
    hp.Type = D3D12_HEAP_TYPE_DEFAULT;
    D3D12_RESOURCE_DESC1 rd{};
    rd.Dimension = D3D12_RESOURCE_DIMENSION_TEXTURE2D;
    rd.Width = w;
    rd.Height = h;
    rd.DepthOrArraySize = slices;
    rd.MipLevels = mips;
    rd.Format = DXGI_FORMAT_R8G8B8A8_UNORM;
    rd.SampleDesc = {1, 0};
    rd.Flags = flags;
    ComPtr<ID3D12Resource> tex;
    check_hr(dev->CreateCommittedResource3(&hp, D3D12_HEAP_FLAG_NONE, &rd, initial, nullptr, nullptr, 0, nullptr, IID_PPV_ARGS(&tex)),
             "CreateCommittedResource3");
    return tex;
}

std::vector<uint8_t> read_back_subresource(
    GpuCtx& ctx, ID3D12Resource* tex, uint32_t subresource,
    bool do_bracket, uint32_t expected_layout,
    uint32_t& out_w, uint32_t& out_h, uint32_t& out_pitch)
{
    D3D12_RESOURCE_DESC1 d = {};
    D3D12_RESOURCE_DESC d0 = tex->GetDesc();
    D3D12_PLACED_SUBRESOURCE_FOOTPRINT fp{};
    UINT rows = 0;
    UINT64 total_bytes = 0;
    ctx.device->GetCopyableFootprints(&d0, subresource, 1, 0, &fp, &rows, nullptr, &total_bytes);
    out_w = fp.Footprint.Width;
    out_h = rows;
    out_pitch = fp.Footprint.RowPitch;

    auto rb = make_buffer(ctx.device.Get(), total_bytes, D3D12_HEAP_TYPE_READBACK, D3D12_RESOURCE_STATE_COPY_DEST);

    D3D12_TEXTURE_COPY_LOCATION to{};
    to.pResource = rb.Get();
    to.Type = D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT;
    to.PlacedFootprint = fp;

    D3D12_TEXTURE_COPY_LOCATION from{};
    from.pResource = tex;
    from.Type = D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX;
    from.SubresourceIndex = subresource;

    std::array<D3D12_TEXTURE_BARRIER, 2> barriers{};
    if (do_bracket) {
        barriers = make_around(tex, subresource, expected_layout);
        record_texture_barrier(ctx.list.Get(), barriers[0]);
    } else {
        record_global_barrier(ctx.list.Get(), make_copy_before());
    }
    ctx.list->CopyTextureRegion(&to, 0, 0, 0, &from, nullptr);
    if (do_bracket) {
        record_texture_barrier(ctx.list.Get(), barriers[1]);
    } else {
        record_global_barrier(ctx.list.Get(), make_copy_after());
    }
    ctx.flush_and_reset();

    void* ptr = nullptr;
    check_hr(rb->Map(0, nullptr, &ptr), "Map readback");
    std::vector<uint8_t> out(static_cast<size_t>(out_w) * out_h * 4);
    for (uint32_t y = 0; y < out_h; ++y) {
        std::memcpy(out.data() + y * out_w * 4, static_cast<const uint8_t*>(ptr) + y * out_pitch, out_w * 4);
    }
    D3D12_RANGE empty{0, 0};
    rb->Unmap(0, &empty);
    return out;
}

bool all_pixels_match(const std::vector<uint8_t>& data, std::array<uint8_t, 4> rgba) {
    if (data.empty() || data.size() % 4 != 0) return false;
    for (size_t i = 0; i < data.size(); i += 4) {
        if (data[i] != rgba[0] || data[i + 1] != rgba[1] || data[i + 2] != rgba[2] || data[i + 3] != rgba[3]) {
            return false;
        }
    }
    return true;
}

void upload_pattern(GpuCtx& ctx, ID3D12Resource* tex, uint32_t subresource, std::array<uint8_t, 4> rgba) {
    D3D12_RESOURCE_DESC d0 = tex->GetDesc();
    D3D12_PLACED_SUBRESOURCE_FOOTPRINT fp{};
    UINT rows = 0;
    UINT64 total_bytes = 0;
    ctx.device->GetCopyableFootprints(&d0, subresource, 1, 0, &fp, &rows, nullptr, &total_bytes);
    auto up = make_buffer(ctx.device.Get(), total_bytes, D3D12_HEAP_TYPE_UPLOAD, D3D12_RESOURCE_STATE_GENERIC_READ);
    void* ptr = nullptr;
    check_hr(up->Map(0, nullptr, &ptr), "Map upload");
    for (uint32_t y = 0; y < rows; ++y) {
        uint8_t* row = static_cast<uint8_t*>(ptr) + y * fp.Footprint.RowPitch;
        for (uint32_t x = 0; x < fp.Footprint.Width; ++x) {
            std::memcpy(row + x * 4, rgba.data(), 4);
        }
    }
    up->Unmap(0, nullptr);
    D3D12_TEXTURE_COPY_LOCATION dst{tex, D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX, {subresource}};
    D3D12_TEXTURE_COPY_LOCATION src{up.Get(), D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT, {fp}};
    ctx.list->CopyTextureRegion(&dst, 0, 0, 0, &src, nullptr);
    ctx.flush_and_reset();
}

}  // namespace

int main() {
    run_logic_tests();
    GpuCtx ctx = init_gpu();

    D3D12_DESCRIPTOR_HEAP_DESC rtv_hd{};
    rtv_hd.NumDescriptors = 4;
    rtv_hd.Type = D3D12_DESCRIPTOR_HEAP_TYPE_RTV;
    ComPtr<ID3D12DescriptorHeap> rtv_heap;
    check_hr(ctx.device->CreateDescriptorHeap(&rtv_hd, IID_PPV_ARGS(&rtv_heap)), "CreateRTVHeap");
    UINT rtv_inc = ctx.device->GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_RTV);

    D3D12_DESCRIPTOR_HEAP_DESC uav_cpu_hd{};
    uav_cpu_hd.NumDescriptors = 4;
    uav_cpu_hd.Type = D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV;
    ComPtr<ID3D12DescriptorHeap> uav_cpu_heap;
    check_hr(ctx.device->CreateDescriptorHeap(&uav_cpu_hd, IID_PPV_ARGS(&uav_cpu_heap)), "CreateUAVCpuHeap");

    D3D12_DESCRIPTOR_HEAP_DESC uav_gpu_hd = uav_cpu_hd;
    uav_gpu_hd.Flags = D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE;
    ComPtr<ID3D12DescriptorHeap> uav_gpu_heap;
    check_hr(ctx.device->CreateDescriptorHeap(&uav_gpu_hd, IID_PPV_ARGS(&uav_gpu_heap)), "CreateUAVGpuHeap");

    // 1. Counterexample: current unbracketed copy_into_block on LAYOUT_RENDER_TARGET
    {
        auto tex = make_texture(ctx.device.Get(), 256, 256, 1, 1,
            D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET, D3D12_BARRIER_LAYOUT_RENDER_TARGET);
        D3D12_CPU_DESCRIPTOR_HANDLE rtv = rtv_heap->GetCPUDescriptorHandleForHeapStart();
        ctx.device->CreateRenderTargetView(tex.Get(), nullptr, rtv);
        const float color[4] = {0x40 / 255.0f, 0x80 / 255.0f, 0xBF / 255.0f, 1.0f};
        ctx.list->ClearRenderTargetView(rtv, color, 0, nullptr);

        D3D12_RESOURCE_DESC d0 = tex->GetDesc();
        D3D12_PLACED_SUBRESOURCE_FOOTPRINT fp{};
        UINT rows = 0;
        UINT64 total_bytes = 0;
        ctx.device->GetCopyableFootprints(&d0, 0, 1, 0, &fp, &rows, nullptr, &total_bytes);
        auto rb = make_buffer(ctx.device.Get(), total_bytes, D3D12_HEAP_TYPE_READBACK, D3D12_RESOURCE_STATE_COPY_DEST);
        D3D12_TEXTURE_COPY_LOCATION to{rb.Get(), D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT, {fp}};
        D3D12_TEXTURE_COPY_LOCATION from{tex.Get(), D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX, {0}};
        // Deliberately NO barrier (mirrors unfixed list::copy_into_block)
        ctx.list->CopyTextureRegion(&to, 0, 0, 0, &from, nullptr);
        ctx.flush_and_reset();

        void* ptr = nullptr;
        check_hr(rb->Map(0, nullptr, &ptr), "Map counterexample");
        auto* px = static_cast<const uint8_t*>(ptr);
        std::vector<uint8_t> full_data(static_cast<size_t>(fp.Footprint.Width) * rows * 4);
        size_t nonzero = 0;
        size_t matched_pixels = 0;
        const size_t total_pixels = static_cast<size_t>(fp.Footprint.Width) * rows;
        for (uint32_t y = 0; y < rows; ++y) {
            const uint8_t* row = px + y * fp.Footprint.RowPitch;
            uint8_t* dst = full_data.data() + y * fp.Footprint.Width * 4;
            std::memcpy(dst, row, fp.Footprint.Width * 4);
            for (uint32_t x = 0; x < fp.Footprint.Width; ++x) {
                const uint8_t* p = row + x * 4;
                for (int c = 0; c < 4; ++c) {
                    if (p[c] != 0) ++nonzero;
                }
                if (p[0] == 0x40 && p[1] == 0x80 && p[2] == 0xBF && p[3] == 0xFF) {
                    ++matched_pixels;
                }
            }
        }
        DebugReport dbg = drain_info_queue(ctx.info_queue.Get());
        std::printf("[case 1 counterexample] unbracketed RT->CopyTextureRegion: first_pixel=(%u,%u,%u,%u) matched_pixels=%zu/%zu nonzero_bytes=%zu/%zu debug_errors=%u debug_warnings=%u\n",
            px[0], px[1], px[2], px[3], matched_pixels, total_pixels, nonzero, full_data.size(),
            dbg.errors, dbg.warnings);
        for (const auto& m : dbg.messages) {
            std::printf("  [d3d12] %s\n", m.c_str());
        }
        rb->Unmap(0, nullptr);
        assert(dbg.errors > 0 || !all_pixels_match(full_data, {0x40, 0x80, 0xBF, 0xFF}));
    }

    // 2. Fixed single-mip LAYOUT_RENDER_TARGET: bracket + restore original layout across two distinct patterns
    {
        auto tex = make_texture(ctx.device.Get(), 256, 256, 1, 1,
            D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET, D3D12_BARRIER_LAYOUT_RENDER_TARGET);
        D3D12_CPU_DESCRIPTOR_HANDLE rtv = rtv_heap->GetCPUDescriptorHandleForHeapStart();
        ctx.device->CreateRenderTargetView(tex.Get(), nullptr, rtv);

        const float c1[4] = {0x40 / 255.0f, 0x80 / 255.0f, 0xBF / 255.0f, 1.0f};
        ctx.list->ClearRenderTargetView(rtv, c1, 0, nullptr);
        uint32_t w = 0, h = 0, pitch = 0;
        auto out1 = read_back_subresource(ctx, tex.Get(), 0, true, kLayoutRenderTarget, w, h, pitch);
        DebugReport dbg1 = drain_info_queue(ctx.info_queue.Get());
        assert(dbg1.errors == 0 && dbg1.warnings == 0);
        assert(all_pixels_match(out1, {0x40, 0x80, 0xBF, 0xFF}));

        // Reuse texture directly in restored LAYOUT_RENDER_TARGET without any extra barrier.
        const float c2[4] = {0x12 / 255.0f, 0x34 / 255.0f, 0x56 / 255.0f, 1.0f};
        ctx.list->ClearRenderTargetView(rtv, c2, 0, nullptr);
        auto out2 = read_back_subresource(ctx, tex.Get(), 0, true, kLayoutRenderTarget, w, h, pitch);
        DebugReport dbg2 = drain_info_queue(ctx.info_queue.Get());
        assert(dbg2.errors == 0 && dbg2.warnings == 0);
        assert(all_pixels_match(out2, {0x12, 0x34, 0x56, 0xFF}));
        std::printf("[case 2 single-mip RT] 256x256 two consecutive clears + bracketed readbacks + restore verified: 0 debug errors, 0 warnings\n");
    }

    // 3. Multi-mip, multi-slice (3 mips x 3 slices = 9 subresources):
    //    sub 0 (mip 0, slice 0) = GENERIC_READ (compatible)
    //    sub 7 (mip 1, slice 2) = RENDER_TARGET (bracketed)
    //    sub 2 (mip 2, slice 0) = UNORDERED_ACCESS (bracketed)
    {
        auto tex = make_texture(ctx.device.Get(), 256, 256, 3, 3,
            D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET | D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
            D3D12_BARRIER_LAYOUT_COPY_DEST);
        upload_pattern(ctx, tex.Get(), 0, {0x21, 0x43, 0x65, 0xFF});

        // Transition whole texture COPY_DEST -> GENERIC_READ
        D3D12_TEXTURE_BARRIER b_all{};
        b_all.SyncBefore = D3D12_BARRIER_SYNC_COPY;
        b_all.SyncAfter = D3D12_BARRIER_SYNC_ALL;
        b_all.AccessBefore = D3D12_BARRIER_ACCESS_COPY_DEST;
        b_all.AccessAfter = D3D12_BARRIER_ACCESS_COMMON;
        b_all.LayoutBefore = D3D12_BARRIER_LAYOUT_COPY_DEST;
        b_all.LayoutAfter = D3D12_BARRIER_LAYOUT_GENERIC_READ;
        b_all.pResource = tex.Get();
        b_all.Subresources = {0xFFFFFFFFu, 0, 0, 0, 0, 0};
        record_texture_barrier(ctx.list.Get(), b_all);

        // Transition sub 7 (mip=1, slice=2) to RENDER_TARGET and clear
        D3D12_TEXTURE_BARRIER b_sub7{};
        b_sub7.SyncBefore = D3D12_BARRIER_SYNC_ALL;
        b_sub7.SyncAfter = D3D12_BARRIER_SYNC_RENDER_TARGET;
        b_sub7.AccessBefore = D3D12_BARRIER_ACCESS_COMMON;
        b_sub7.AccessAfter = D3D12_BARRIER_ACCESS_RENDER_TARGET;
        b_sub7.LayoutBefore = D3D12_BARRIER_LAYOUT_GENERIC_READ;
        b_sub7.LayoutAfter = D3D12_BARRIER_LAYOUT_RENDER_TARGET;
        b_sub7.pResource = tex.Get();
        b_sub7.Subresources = {7, 0, 0, 0, 0, 0};
        record_texture_barrier(ctx.list.Get(), b_sub7);

        D3D12_RENDER_TARGET_VIEW_DESC rtv_desc{};
        rtv_desc.Format = DXGI_FORMAT_R8G8B8A8_UNORM;
        rtv_desc.ViewDimension = D3D12_RTV_DIMENSION_TEXTURE2DARRAY;
        rtv_desc.Texture2DArray = {1, 2, 1, 0};
        D3D12_CPU_DESCRIPTOR_HANDLE rtv{rtv_heap->GetCPUDescriptorHandleForHeapStart().ptr + rtv_inc};
        ctx.device->CreateRenderTargetView(tex.Get(), &rtv_desc, rtv);
        const float rt_col[4] = {0x77 / 255.0f, 0x88 / 255.0f, 0x99 / 255.0f, 1.0f};
        ctx.list->ClearRenderTargetView(rtv, rt_col, 0, nullptr);

        // Transition sub 2 (mip=2, slice=0) to UNORDERED_ACCESS and clear
        D3D12_TEXTURE_BARRIER b_sub2{};
        b_sub2.SyncBefore = D3D12_BARRIER_SYNC_ALL;
        b_sub2.SyncAfter = D3D12_BARRIER_SYNC_CLEAR_UNORDERED_ACCESS_VIEW;
        b_sub2.AccessBefore = D3D12_BARRIER_ACCESS_COMMON;
        b_sub2.AccessAfter = D3D12_BARRIER_ACCESS_UNORDERED_ACCESS;
        b_sub2.LayoutBefore = D3D12_BARRIER_LAYOUT_GENERIC_READ;
        b_sub2.LayoutAfter = D3D12_BARRIER_LAYOUT_UNORDERED_ACCESS;
        b_sub2.pResource = tex.Get();
        b_sub2.Subresources = {2, 0, 0, 0, 0, 0};
        record_texture_barrier(ctx.list.Get(), b_sub2);

        D3D12_UNORDERED_ACCESS_VIEW_DESC uav_desc{};
        uav_desc.Format = DXGI_FORMAT_R8G8B8A8_UINT;
        // Wait: R8G8B8A8_UNORM texture without typeless cannot create R8G8B8A8_UINT UAV,
        // use ClearUnorderedAccessViewFloat on R8G8B8A8_UNORM UAV.
        uav_desc.Format = DXGI_FORMAT_R8G8B8A8_UNORM;
        uav_desc.ViewDimension = D3D12_UAV_DIMENSION_TEXTURE2DARRAY;
        uav_desc.Texture2DArray = {2, 0, 1, 0};
        D3D12_CPU_DESCRIPTOR_HANDLE uav_cpu = uav_cpu_heap->GetCPUDescriptorHandleForHeapStart();
        D3D12_CPU_DESCRIPTOR_HANDLE uav_gpu_init = uav_gpu_heap->GetCPUDescriptorHandleForHeapStart();
        D3D12_GPU_DESCRIPTOR_HANDLE uav_gpu = uav_gpu_heap->GetGPUDescriptorHandleForHeapStart();
        ctx.device->CreateUnorderedAccessView(tex.Get(), nullptr, &uav_desc, uav_cpu);
        ctx.device->CreateUnorderedAccessView(tex.Get(), nullptr, &uav_desc, uav_gpu_init);
        ID3D12DescriptorHeap* heaps[] = {uav_gpu_heap.Get()};
        ctx.list->SetDescriptorHeaps(1, heaps);
        const float uav_col[4] = {0xAA / 255.0f, 0xBB / 255.0f, 0xCC / 255.0f, 1.0f};
        ctx.list->ClearUnorderedAccessViewFloat(uav_gpu, uav_cpu, tex.Get(), uav_col, 0, nullptr);
        ctx.flush_and_reset();

        std::vector<std::pair<std::array<uint32_t, 6>, uint32_t>> entries = {
            {kWhole, kLayoutGenericRead},
            {{7, 0, 0, 0, 0, 0}, kLayoutRenderTarget},
            {{2, 0, 0, 0, 0, 0}, kLayoutUnorderedAccess},
        };
        auto c0 = copy_bracket(resolve_subresource_layout({3, 3, 1}, kLayoutCopyDest, entries, 0));
        auto c7 = copy_bracket(resolve_subresource_layout({3, 3, 1}, kLayoutCopyDest, entries, 7));
        auto c2 = copy_bracket(resolve_subresource_layout({3, 3, 1}, kLayoutCopyDest, entries, 2));
        assert(c0.kind == CopyBracketKind::Unbracketed);
        assert(c7.kind == CopyBracketKind::Around && c7.layout == kLayoutRenderTarget);
        assert(c2.kind == CopyBracketKind::Around && c2.layout == kLayoutUnorderedAccess);

        uint32_t w = 0, h = 0, pitch = 0;
        auto out0 = read_back_subresource(ctx, tex.Get(), 0, false, c0.layout, w, h, pitch);
        assert(w == 256 && h == 256 && all_pixels_match(out0, {0x21, 0x43, 0x65, 0xFF}));

        auto out7 = read_back_subresource(ctx, tex.Get(), 7, true, c7.layout, w, h, pitch);
        assert(w == 128 && h == 128 && all_pixels_match(out7, {0x77, 0x88, 0x99, 0xFF}));

        auto out2 = read_back_subresource(ctx, tex.Get(), 2, true, c2.layout, w, h, pitch);
        assert(w == 64 && h == 64 && all_pixels_match(out2, {0xAA, 0xBB, 0xCC, 0xFF}));

        // Verify original subresource layouts (7=RENDER_TARGET, 2=UNORDERED_ACCESS) remain valid for subsequent writes.
        const float rt_col2[4] = {0x31 / 255.0f, 0x32 / 255.0f, 0x33 / 255.0f, 1.0f};
        ctx.list->ClearRenderTargetView(rtv, rt_col2, 0, nullptr);
        ctx.list->SetDescriptorHeaps(1, heaps);
        const float uav_col2[4] = {0x41 / 255.0f, 0x42 / 255.0f, 0x43 / 255.0f, 1.0f};
        ctx.list->ClearUnorderedAccessViewFloat(uav_gpu, uav_cpu, tex.Get(), uav_col2, 0, nullptr);
        ctx.flush_and_reset();

        DebugReport dbg = drain_info_queue(ctx.info_queue.Get());
        assert(dbg.errors == 0 && dbg.warnings == 0);
        std::printf("[case 3 multi-subresource] 3mips x 3slices (sub0 GENERIC_READ unbracketed, sub7 mip1/slice2 RT bracketed, sub2 mip2/slice0 UAV bracketed) + restore reuse verified: 0 debug errors, 0 warnings\n");
    }

    // 4. Already-compatible LAYOUT_COMMON (CopyBefore + CopyTextureRegion + CopyAfter, no layout transition)
    {
        auto tex = make_texture(ctx.device.Get(), 64, 64, 1, 1,
            D3D12_RESOURCE_FLAG_NONE, D3D12_BARRIER_LAYOUT_COMMON);
        upload_pattern(ctx, tex.Get(), 0, {0xDE, 0xAD, 0xBE, 0xEF});
        uint32_t w = 0, h = 0, pitch = 0;
        auto out = read_back_subresource(ctx, tex.Get(), 0, false, kLayoutCommon, w, h, pitch);
        DebugReport dbg = drain_info_queue(ctx.info_queue.Get());
        assert(dbg.errors == 0 && dbg.warnings == 0);
        assert(all_pixels_match(out, {0xDE, 0xAD, 0xBE, 0xEF}));
        std::printf("[case 4 compatible COMMON] 64x64 unbracketed Wait::CopyBefore/After verified: 0 debug errors, 0 warnings\n");
    }

    CloseHandle(ctx.event);
    std::printf("ALL #2259 HARDWARE CHECKS PASSED\n");
    return 0;
}
