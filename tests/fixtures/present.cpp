// Opt-in x64 compatibility probe. No mode switches unless requested.
// A bounded D3D11 game loop belongs only to the test process.
#define NOMINMAX
#include <windows.h>
#include <d3d11_1.h>
#include <dxgi1_2.h>
#include <wrl/client.h>
#include <cstdio>
#include <chrono>
#include <algorithm>
#include <cmath>
using Microsoft::WRL::ComPtr;
using Clock = std::chrono::steady_clock;
#pragma comment(lib,"d3d11.lib")
#pragma comment(lib,"user32.lib")

struct Output {
    HWND h{};
    ComPtr<IDXGISwapChain> swap;
    ~Output(){
        if (swap) { swap->SetFullscreenState(FALSE,nullptr); swap.Reset(); }
        if (h) DestroyWindow(h);
    }
};
static bool above(HWND front, HWND card){
    for (HWND w=GetWindow(front,GW_HWNDNEXT);w;w=GetWindow(w,GW_HWNDNEXT))
        if (w==card) return true;
    return false;
}
static HRESULT exercise(HWND card, DWORD pid, bool show, bool exclusive){
    MONITORINFO mi{};
    mi.cbSize=sizeof(mi);
    if (!GetMonitorInfoW(MonitorFromWindow(card,MONITOR_DEFAULTTONEAREST),&mi)) return E_FAIL;
    RECT r=mi.rcMonitor;
    const int width=show?r.right-r.left:320, height=show?r.bottom-r.top:200;
    auto front=GetForegroundWindow();
    Output out;
    out.h=CreateWindowExW(WS_EX_TOOLWINDOW,L"STATIC",L"DesktopTiles D3D test",WS_POPUP,
        r.left,r.top,width,height,nullptr,nullptr,nullptr,nullptr);
    if (!out.h) return E_FAIL;
    DXGI_SWAP_CHAIN_DESC desc{};
    desc.BufferCount=2;
    desc.BufferDesc.Width=width;
    desc.BufferDesc.Height=height;
    desc.BufferDesc.Format=DXGI_FORMAT_R8G8B8A8_UNORM;
    desc.SampleDesc.Count=1;
    desc.BufferUsage=DXGI_USAGE_RENDER_TARGET_OUTPUT;
    desc.OutputWindow=out.h;
    desc.Windowed=TRUE;
    desc.SwapEffect=DXGI_SWAP_EFFECT_FLIP_DISCARD;
    ComPtr<ID3D11Device> device;
    ComPtr<ID3D11DeviceContext> immediate;
    ComPtr<ID3D11DeviceContext1> context;
    D3D_FEATURE_LEVEL feature{};
#define CHECK(x) do { const auto hr=(x); if(FAILED(hr)) return hr; } while(0)
    CHECK(D3D11CreateDeviceAndSwapChain(nullptr,D3D_DRIVER_TYPE_HARDWARE,nullptr,
        0,nullptr,0,D3D11_SDK_VERSION,&desc,&out.swap,&device,&feature,&immediate));
    CHECK(immediate.As(&context));
    ComPtr<IDXGIFactory> factory;
    CHECK(out.swap->GetParent(IID_PPV_ARGS(&factory)));
    CHECK(factory->MakeWindowAssociation(out.h,DXGI_MWA_NO_ALT_ENTER));
    if(show){
        if(front!=GetForegroundWindow()) return E_ABORT;
        ShowWindow(out.h,SW_SHOW);
        if(GetForegroundWindow()!=out.h) SetForegroundWindow(out.h);
        if(GetForegroundWindow()!=out.h) return E_ACCESSDENIED;
    }
    HRESULT mode=S_OK;
    if(exclusive){
        // Keep the desktop dimensions, never call ResizeTarget or allow a mode change.
        mode=out.swap->SetFullscreenState(TRUE,nullptr);
        if(SUCCEEDED(mode)) CHECK(out.swap->ResizeBuffers(2,width,height,DXGI_FORMAT_UNKNOWN,0));
    }
    BOOL full=FALSE;
    CHECK(out.swap->GetFullscreenState(&full,nullptr));
    ComPtr<ID3D11Texture2D> buffer;
    ComPtr<ID3D11RenderTargetView> target;
    CHECK(out.swap->GetBuffer(0,IID_PPV_ARGS(&buffer)));
    CHECK(device->CreateRenderTargetView(buffer.Get(),nullptr,&target));
    constexpr float bg[]={0.03f,0.085f,0.145f,1.f}, ink[]={0.20f,0.79f,0.71f,1.f};
    int frames=0, occluded=0, lost=0;
    float x=width*0.32f,y=height*0.2f, vx=310,vy=0;
    const auto start=Clock::now();
    auto last=start;
    do {
        MSG msg{};
        while(PeekMessageW(&msg,nullptr,0,0,PM_REMOVE)){
            if(msg.message==WM_CLOSE||msg.message==WM_QUIT) return E_ABORT;
            TranslateMessage(&msg); DispatchMessageW(&msg);
        }
        if(GetAsyncKeyState(VK_ESCAPE)<0) return E_ABORT;
        DWORD owner=0;
        GetWindowThreadProcessId(card,&owner);
        if(owner!=pid||!IsWindowVisible(card)||IsIconic(card)) return E_FAIL;
        if(show && (GetForegroundWindow()!=out.h || !above(out.h,card))) { ++lost;break; }
        auto now=Clock::now();
        const float dt=std::min(0.05f,std::chrono::duration<float>(now-last).count());
        last=now;
        x+=vx*dt; vy+=1100*dt; y+=vy*dt;
        if(y>height-32){y=float(height-32);vy=-std::abs(vy)*0.92f;}
        if(x<0||x>width-32){x=std::clamp(x,0.f,float(width-32));vx=-vx;}
        context->ClearRenderTargetView(target.Get(),bg);
        D3D11_RECT box{LONG(x),LONG(y),LONG(x)+32,LONG(y)+32};
        context->ClearView(target.Get(),ink,&box,1);
        HRESULT status=out.swap->Present(1,0);
        if(FAILED(status)) return status;
        if(status==DXGI_STATUS_OCCLUDED) ++occluded; else ++frames;
        if(!show) break;
    }while(Clock::now()-start<std::chrono::milliseconds(1900));
    BOOL end=FALSE;
    CHECK(out.swap->GetFullscreenState(&end,nullptr));
    MONITORINFO after{}; after.cbSize=sizeof(after);
    bool same=GetMonitorInfoW(MonitorFromWindow(out.h,MONITOR_DEFAULTTONEAREST),&after)
        && EqualRect(&r,&after.rcMonitor);
    printf("{\"width\":%d,\"height\":%d,\"featureLevel\":%u,\"exclusiveRequested\":%d,"
        "\"modeResult\":\"%08lX\",\"fullscreenStart\":%d,\"fullscreenEnd\":%d,"
        "\"presented\":%d,\"occluded\":%d,\"focusOrOrderLoss\":%d,\"sameBounds\":%d}\n",
        width,height,unsigned(feature),exclusive,(unsigned long)mode,full,end,frames,occluded,lost,same);
    if(show && (lost||frames<2||!same)) return E_FAIL;
    return S_OK;
}
int wmain(int argc,wchar_t** argv){
    if(argc!=4 || !SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)) return 1;
    HWND card=reinterpret_cast<HWND>(_wcstoui64(argv[1],nullptr,10));
    DWORD pid=wcstoul(argv[2],nullptr,10),actual=0;
    GetWindowThreadProcessId(card,&actual);
    if(!pid||pid!=actual) return 2;
    int mode=_wtoi(argv[3]);
    if(mode<0||mode>2) return 3;
    HRESULT hr=exercise(card,pid,mode!=0,mode==2);
    if(FAILED(hr)) fprintf(stderr,"D3D probe failed %08lX\n",(unsigned long)hr);
    return FAILED(hr)?4:0;
}
