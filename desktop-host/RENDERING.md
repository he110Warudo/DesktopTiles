# DesktopTiles · Phase 1 原生渲染

此页记录 Phase 1 构建。后续 [Phase 2 目录映射](PORTAL.md) 已把窗口失效区域管理和绘制事务提取到 [frame.rs](src/frame.rs)。若只需渲染验证程序，使用 `cargo run --release --locked --no-default-features --features renderer --bin DesktopRenderProbe`。

**本机单卡片连续静置 30 秒，新增重绘请求、Direct2D 绘制、窗口提交均为 0。** 两种优化配置得到相同的计数变化。Phase 1 沿用 [Phase 0](README.md) 的独立桌面窗口，验证透明、主题、交互和按需重绘。这个程序不枚举文件，不创建配置或托盘图标。

![浅色模式](evidence/phase1/light.png)
![深色模式下选中](evidence/phase1/dark.png)

## 运行

双击 `DesktopRenderProbe.exe`，返回桌面查看屏幕中上部的卡片。标题栏可以拖动，边缘提供缩放命中区。卡片上显示当前客户区的 DIP 尺寸、缩放比例和 DPI。右上角的显示器、太阳和月亮依次选择跟随系统、浅色和深色。单击正文切换选中，再次选择当前主题不会请求重绘。点右上角 × 或右击卡片退出。主题和选择只在本次运行中有效。

## 实测

Windows 11 x64 build 26300，主显示器 120 DPI，Rust 1.97.1，目标 `x86_64-pc-windows-msvc`。每次仅运行一个验证窗口，先执行交互和重建测试，再静置约 30 秒。两份报告均包含 EXE 的 SHA-256、时间、计数和完整检查清单。

| 指标 | [Release，opt-level = "s"](evidence/phase1/release.json) | [Speed，opt-level = 3](evidence/phase1/speed.json) |
|---|---:|---:|
| EXE | 255.5 KiB | 266.5 KiB |
| 首次显示时已提交帧数 | 1 | 1 |
| 静置时长 | 30.002 s | 30.001 s |
| 重绘请求增量 | 0 | 0 |
| WM_PAINT 增量 | 0 | 0 |
| Direct2D 绘制增量 | 0 | 0 |
| 分层窗口提交增量 | 0 | 0 |
| 进程 CPU 时间增量 | 0 ms | 0 ms |
| 结束时 Working Set | 26.20 MiB | 27.40 MiB |
| 结束时 Private Bytes | 19.14 MiB | 20.97 MiB |
| 结束时 HANDLE 数 | 172 | 181 |
| 结束时 GDI / USER 对象 | 4 / 4 | 4 / 4 |
| 结束时进程线程总数 | 23 | 25 |

两个构建均通过 27 项窗口检查。CPU 时间的增量受系统计量精度限制。各配置仅取一轮数据，保留体积较小的 Release 作为分发版本。工作集和私有字节分别采样。这里未测量 Private Working Set、Commit Size 和 GPU 活动。压力测试前后两组进程的 HANDLE 数都增加了 2，静置期间保持不变。GDI 和 USER 计数都保持在 4。短测无法排除长期资源增长，也不能代表多个真实目录的资源开销。

为追踪这 2 个 HANDLE，又在同一 Release 进程中执行了 [8 批连续压力测试](evidence/phase1/stress.json)。总计 256 次调整尺寸、256 次模拟丢失，均成功恢复。HANDLE 数从开始时的 177 上升至 179，八批结束时均为 179。GDI 和 USER 对象数始终各为 4。Working Set 从约 24.46 MiB 增至 28.09 MiB，静置 10 秒后为 27.78 MiB。仍需更长时间的连续测量。

- [普通启动检查](evidence/phase1/normal.json) 直接运行分发 EXE，未传诊断参数。检测到卡片位于当前应用下方、Progman 上方。前台窗口保持不变，窗口可见且未置顶。诊断查询和失效注入均未开启。对关闭按钮发送按下和释放消息后，进程以 0 退出。
- [系统模式首帧](evidence/phase1/system.png) 的 398 × 192 DIP 对应 498 × 240 像素。读取预乘 BGRA 数据得到左上角 alpha 为 0，背景采样为 240/255。悬停与离开产生了局部提交。模拟点击可选中和取消，连续点击当前主题 20 次没有新增重绘请求。
- 在本进程构造 96、144、192、120 DPI 的消息和建议矩形。窗口尺寸跟随变化，[192 DPI 图像](evidence/phase1/dpi192.png) 为 796 × 384 像素。未修改 Windows 缩放或用户主题。
- 每轮使用 SetWindowPos 调整窗口尺寸 32 次，再分别注入一次目标丢失，合计 64 次重建、32 次恢复。[恢复后的图像](evidence/phase1/restored.png) 与初始系统模式 PNG 的 SHA-256 一致。隐藏和最小化时模拟状态改变及 WM_PAINT 都没有产生新绘制，重新显示时提交新帧。
- 7 项 Rust 测试覆盖桌面宿主生命周期、DPI 布局与命中、透明圆角、局部重绘边界和连续目标丢失后的停止条件。像素测试使用真实的 Direct2D 内存目标。

## 实现边界

- [窗口与消息循环](src/lib.rs) 和 [DesktopHost](src/host.rs) 由两版程序共用。渲染窗口额外设置 WS_EX_LAYERED。沿用不激活、不置顶的桌面锚定策略。没有持续绘制线程或渲染定时器。
- [绘图资源](src/renderer.rs) 在 UI 线程复用 Direct2D 工厂与 DirectWrite 文本格式。使用 [Direct2D DC 渲染目标](https://learn.microsoft.com/en-us/windows/win32/api/d2d1/nf-d2d1-id2d1factory-createdcrendertarget) 的软件路径，绑定 32 位自顶向下的预乘 BGRA 位图，文字用灰度抗锯齿。通过 [UpdateLayeredWindowIndirect 的脏矩形和混合参数](https://learn.microsoft.com/en-us/windows/win32/api/winuser/ns-winuser-updatelayeredwindowinfo) 提交逐像素透明的结果。卡片背景使用 94% 不透明度，文字单独绘制。位图占用约为宽 × 高 × 4 字节，初始位图为 478,080 字节，交互调整每边上限 4096 像素。
- [窗口消息处理](src/render_probe/main.rs) 在状态改变时合并待绘区域。实测分层窗口首次接收 WM_PAINT 时系统绘制区域可能为空，因此保留应用自己的无效区域。只有 WM_PAINT 消费待绘内容。悬停更新会裁剪 Direct2D 绘制和提交范围。此策略仍会执行场景绘图命令，未测量驱动内部复制量。
- [布局与命中](src/render_probe/layout.rs) 和 [卡片绘制](src/render_probe/card.rs) 共用 DIP 几何。处理 [WM_DPICHANGED](https://learn.microsoft.com/en-us/windows/win32/hidpi/wm-dpichanged) 前复制系统建议矩形。尺寸或 DPI 改变时重新建立对应的位图、目标和画刷。遇到 D2DERR_RECREATE_TARGET 时释放目标相关资源并完整重画一次，再次失败则报告错误、退出验证程序。Rust 的 Drop 先释放画刷与目标，再恢复内存 DC 中原有的位图并销毁自有资源。
- 唯一直接运行依赖仍是 windows 0.101.0。新增的绑定用于 Direct2D、DXGI 像素格式、DirectWrite、主题读取及鼠标消息。保留默认 panic 展开，窗口回调隔离 panic。测试脚本使用 PowerShell 和系统绘图库，EXE 可独立运行。

## 复现

在 `desktop-host` 目录使用 Windows SDK 和 MSVC 构建工具。依赖已缓存时可为 Cargo 命令增加 `--offline`。测量期间避免移动指针经过卡片或改变显示设置。

```powershell
cargo fmt --check
cargo check --locked
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo build --release --locked
cargo build --profile speed --locked --bin DesktopRenderProbe
pwsh -NoProfile -File tests/render.ps1 -Profile release -Seconds 30
pwsh -NoProfile -File tests/render.ps1 -Profile speed -Seconds 30
pwsh -NoProfile -File tests/render.ps1 -Profile release -Seconds 10 -StressBatches 8
pwsh -NoProfile -File tests/render-smoke.ps1
```

[渲染测试](tests/render.ps1) 通过 `--diagnostics` 启用计数及测试消息，向自己启动的 HWND 发送事件。输出位于独立的 `target/render-*/` 目录。PNG 来自验证程序自己的已完成位图，通过重定向标准输出导出，不包含桌面或其他窗口。图片可以验证像素内容，无法证明最终桌面合成效果。[普通启动测试](tests/render-smoke.ps1) 可通过 `-Exe` 指定分发 EXE 并输出 JSON。

## 尚待验证

真实显卡重置、混合 DPI 屏幕间拖动、实际系统主题切换、Windows 10 和其他 Windows 11 版本仍需独立测试。此轮使用窗口消息与系统尺寸调整接口，未复测物理鼠标拖动、Win+D、Alt+Tab 和全屏游戏。按用户要求保留当前 Explorer 会话。隔离窗口重建结果见 [Phase 0 报告](README.md)，真实 Explorer 重启后的行为仍待验证。
