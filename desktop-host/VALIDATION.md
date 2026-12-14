# Phase 10 · Windows x64 性能和兼容性报告

测试平台为 Windows 11 x64 10.0.26300，32 个逻辑处理器。测量对象是 desktop-host 包的 DesktopTiles.exe。根目录旧预览版单独运行，采集时按进程 ID 和窗口所有者隔离。除明确标记的历史对照外，以下原生交互测试使用同一个 Release 文件。

| 构建 | 字节 | SHA-256 |
|---|---:|---|
| Release，opt-level = "s" | 856064 | `8BBDB66B48DEC5B47F251426B4EBBA9123B492D5F379CBA0D9E5DDE6E5EEB527` |
| speed，opt-level = 3 | 1027072 | `2A7E010378693AAAE4828E853A0517E324D6FB17BCBDAB3224C1BDE0218C293A` |

两者均启用 LTO、单代码生成单元、strip 和静态 CRT，保留 panic 展开与回调捕获。按文件大小选择 Release，未由此推断速度。工具链、复编校验值及字节差异位置见[构建记录](evidence/phase10/build.json)。增补仅供测试的 COM 用例后同路径重建，两份文件同长，27 个差异字节位于 PE 时间戳和 CodeView 标识内。显式 x86_64-pc-windows-msvc 目标也构建成功。[导入表](evidence/phase10/imports.txt) 显示 x64 GUI 子系统及系统 DLL。应用直接依赖 windows、serde 和 serde_json，未使用 WebView 或异步运行时。

## 基准数据

[规模测试](evidence/phase10/scale.json) 每个场景都启动新的 Release 进程。每张卡片绑定不同本地目录，含一个文件夹和六个文件。启用诊断计数器，关闭缩略图，无固定渲染循环。等待 2 秒后采样 10 秒，表中为区间末值，内存以 MiB 表示。

| 卡片 | 工作集 | 私有工作集 | 私有字节 | 私有提交 | HANDLE | GDI | USER | 总线程 | CPU 增量 ms | GPU 末次采样 % |
|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 1 | 37.95 | 9.12 | 18.31 | 18.31 | 344 | 47 | 12 | 22 | 0 | 0 |
| 3 | 45.66 | 12.31 | 24.95 | 24.95 | 358 | 55 | 14 | 25 | 0 | 0 |
| 5 | 53.29 | 15.42 | 27.82 | 27.82 | 372 | 63 | 16 | 25 | 0 | 0 |

**三张和五张卡片的总工作集都超过 30 MiB。** 不应使用私有工作集代替总工作集判定达标。工作集与私有字节来自 .NET 进程观测接口，私有工作集读取 Windows 的 PerfProc 计数器，私有提交取 [PROCESS_MEMORY_COUNTERS_EX.PrivateUsage](https://learn.microsoft.com/en-us/windows/win32/api/psapi/ns-psapi-process_memory_counters_ex)。私有提交与私有字节在这些样本中数值相同，不相加。GDI 和 USER 通过 [GetGuiResources](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-getguiresources) 读取。线程数含 Windows 与 Shell 创建的线程。短窗口 CPU 时间增量为零仅表示没有测到增长。GPU 为该 PID 的引擎计数器快照，无法覆盖 DWM 合成或采样间峰值。

## 隐藏窗口优化

[上阶段对照](evidence/phase10/hide-phase9.json) 中，隐藏五张卡片前后私有工作集均为 17199104 字节，GDI 均为 63。原先隐藏只清空待绘区域。现在隐藏或最小化时释放卡片专属内存 DC、DIB、Direct2D 目标及相关位图，保留文件模型和共享资源。恢复后的首次绘制覆盖整张卡片，代价是重新建立渲染目标。未调用工作集清理接口。

[本阶段实测](evidence/phase10/hide.json) 同一进程、五张 472 × 400 DIP 卡片，首次隐藏约 400 ms 后私有工作集从 16965632 降至 10944512 字节，减少约 5.74 MiB，GDI 从 63 降至 53。十轮隐藏与显示后五张卡片都已重绘，GDI 回到 63，私有工作集为 19128320 字节。该优化只针对隐藏期间，不能解决全部可见时的预算差距。

## 驻留与写入

[第一轮部分记录](evidence/phase10/partial.json) 持续约 425 秒后中断，没有完整退出结果。第 5 分钟出现布局和配置时间变化，两张卡片重绘，进程累计写入量增加 39657 字节。该段包含交互，未计入纯空闲数据。写入量取 [GetProcessIoCounters](https://learn.microsoft.com/en-us/windows/win32/api/ioapiset/nf-ioapiset-getprocessiocounters)，涵盖进程 I/O，不能直接换算成物理磁盘写入。配置文件另查最后写入时间。监测脚本在应用外写报告。

[完整一小时记录](evidence/phase10/hour.json) 从北京时间 12:26:39 至 13:26:40。程序使用独立便携配置，五张卡片分别绑定本地样例目录，锁定位置，保持可见。监测脚本在 3600.44 秒内采集 61 个样本。全程每张卡片的绘制计数、扫描计数、图标缓存和订阅状态均未变化，进程共享的监听唤醒计数维持 5。每张卡片初始扫描 1 次。累计进程写操作维持 2 次、7372 字节，观测区间新增写入为 0，配置时间不变。程序正常退出。

| 观测项 | 一小时结果 |
|---|---|
| 进程 CPU 时间 | 增加 31.25 ms，按 32 个逻辑处理器折算约占整机 0.000027%，约占单核 0.00087% |
| GPU | 每次返回 33 个引擎计数器，61 次采样利用率之和各为 0% |
| HANDLE / GDI / USER | 句柄 379～389，GDI 恒为 63，USER 16～18 |
| 线程 | 28 个起始，最低 6 个，结束 7 个 |
| 私有字节 / 私有提交 | 各在 27.56～28.33 MiB 之间 |
| 工作集 | 初始 55.72 MiB，最低 0.92 MiB，结束 7.47 MiB |
| 私有工作集 | 初始 16.33 MiB，最低 0.38 MiB，结束 0.92 MiB |

首次间隔内工作集大幅下降，私有提交仍在约 28 MiB，原因未确定。应用没有主动裁减工作集。低位样本不能代表内存需求，因此预算评估使用上方短时规模测试的值。采样请求本身也会向测试进程投递诊断消息。一小时数据不能推断多日运行或任意第三方 Shell 扩展的表现。

## 压力与生命周期

- [20,000 个文件](evidence/phase10/endurance.json) 与一个单文件目录并行加载，启动到两份列表可查询约 218 ms，含脚本轮询延迟。首屏仅请求可见项。连续滚动到最后一行，目录仅扫描 1 次，累计请求 328 次、解码 216 次、卡片图标缓存 128 项。该计数不代表全部图形资源，后台共享像素缓存和各渲染目标也分别有 128 项上限。
- 同一测试进程关闭大目录后，预热再执行 100 次目录移出和移回，逐轮检查 OLE 注册消失和恢复。六个采样点均为 383 个句柄、48 个 GDI 对象和 13 个 USER 对象。再预热 10 次，执行 500 次新建和关闭空卡片，句柄 384 → 378，GDI 50 → 50，USER 13 → 12，线程 39 → 38，私有字节 30834688 → 30842880。未观察到随次数持续增长。有限次数不能排除所有泄漏。
- [目录回归](evidence/phase10/portal.json) 中，1800 次创建、1800 次重命名、600 次删除最终收敛至 1200 项，7800 条记录合并成 5 次增量更新。突发期间监听线程唤醒 5694 次，更新合并不等于减少了所有底层通知。另一个 4097 文件用例在解码 160 个图标后缓存为 128。
- [42 项 Rust 测试](evidence/phase10/tests.txt) 通过。包含同一隐藏 HWND 连续 64 次注册拖放目标、拒绝重复注册和验证解绑，嵌套 OLE 初始化与 STA 退出、WIC 解码器 MTA 退出，真实小缓冲区溢出恢复、取消监听、布局、配置、缓存、绘图目标恢复和本地 Shell 样本操作。未进行第三方 COM 扩展的引用计数追踪。

## 交互和兼容性

| 场景 | 证据与范围 |
|---|---|
| 独立 EXE | [28 项便携与默认模式检查](evidence/phase10/portable.json) 通过。在空目录只复制 EXE，每个模式分别启动两次，未启用诊断。默认模式仅为子进程设置独立 LOCALAPPDATA。验证配置位置、重启后卡片 ID、可见性和正常退出。四次快照均未观察到该 PID 的 TCP 或 UDP 端点，未进行持续网络抓包。 |
| 普通启动 | [首轮](evidence/phase10/startup-initial.json) 前台窗口发生变化，原因未确定。保留原断言并增加 50 ms 间隔的进程采样，[复测一](evidence/phase10/startup-repeat1.json)、[复测二](evidence/phase10/startup-repeat2.json) 均通过。两次都未采到应用获得前台，不能排除采样间的瞬时变化。 |
| 目录、布局、筛选 | [50 项目录回归](evidence/phase10/portal.json)、[35 项多卡片检查](evidence/phase10/multi.json)、[13 项保存恢复](evidence/phase10/persistence.json)、[22 项搜索和排列](evidence/phase10/search.json) 通过。检查了配置去抖、未来版本保护、目录失效、可见区加载、真实测试程序启动及独立筛选。 |
| 系统托盘 | [25 项检查](evidence/phase10/tray.json) 通过。使用隔离测试图标和控制窗口模拟任务栏重建，未重启 Explorer。登录启动只测试独立注册表键，没有更改用户登录项。 |
| 多显示器 | [21 项检查](evidence/phase10/displays.json) 通过。双屏 120 与 144 DPI，卡片实测 590 × 500 与 708 × 600 像素。确认当前虚拟桌面归属和无边框覆盖窗口层级。显示拓扑、锁屏和挂起采用模拟消息。 |
| Windows Shell | [本地 COM 用例](evidence/phase10/tests.txt) 验证复制、移动、快捷方式、冲突和重命名。没有改动用户剪贴板或回收站。跨进程实际鼠标拖放、跨卷冲突和第三方菜单扩展仍需人工验证。 |

## 发布包实机补测

以下记录与上面的 Release 文件 SHA-256 相同。测试使用隔离便携配置。所有测试窗口均已退出，用户原来的 Explorer 会话保留。

- [Win+D 和双屏复测](evidence/phase10/show-desktop.json) 通过 22 项检查，显示桌面后确认桌面在前台，卡片可见且位置未变。
- [虚拟桌面切换](evidence/phase10/virtual.json) 在当前 Windows 11 上表现为**跨桌面共享**。通过两个临时标记窗口确认桌面 ID 发生变化。初次测试假设切换后卡片会被系统隐藏，该断言失败。复测使用 [IVirtualDesktopManager](https://learn.microsoft.com/en-us/windows/win32/api/shobjidl_core/nf-shobjidl_core-ivirtualdesktopmanager-iswindowoncurrentvirtualdesktop)、DWM 遮蔽状态及屏幕坐标命中交叉检查。原标记窗口不在新桌面，卡片仍属于当前桌面、未被遮蔽，命中结果为原卡片 HWND。它没有变成前台或置顶窗口。确认新桌面没有其他应用窗口后关闭，返回原桌面，原前台、卡片位置和桌面层级均恢复，测试点击成功。不能依赖虚拟桌面隔离卡片名称或内容。
- [隐藏窗口预检](evidence/phase10/d3d-hidden.json) 通过后，在 2560 × 1440 显示器上运行自建的 D3D11 硬件游戏循环。每次约 1.9 秒，使用双缓冲翻转模型、重力和碰撞更新以及垂直同步。[无边框全屏](evidence/phase10/d3d-windowed.json) 成功呈现 315 帧，[DXGI 全屏](evidence/phase10/d3d-fullscreen.json) 成功呈现 311 帧。[SetFullscreenState](https://learn.microsoft.com/en-us/windows/win32/api/dxgi/nf-dxgi-idxgiswapchain-setfullscreenstate) 返回 S_OK，开始和结束时 GetFullscreenState 均为 TRUE。两次测试都未检测到前台丢失、卡片越过测试窗口或呈现被遮挡。卡片帧计数保持 1。屏幕尺寸和原前台均恢复。持续绘制仅在测试程序内发生。该结果不能证明特定游戏、反作弊组件或驱动的独占扫描输出路径兼容。

- [任务栏和最大化窗口](evidence/phase10/maximized.json) 在原有 6 个任务栏按钮的会话中启动独立测试卡片，按钮仍为 6 个。加入普通最大化窗口后增至 7 个，关闭对照窗口后恢复为 6 个。普通窗口处于非置顶层且位于卡片上方。卡片具有 TOOLWINDOW 样式，无 APPWINDOW 和 TOPMOST 样式。
- **任务切换器列表未验证**。[Ctrl+Alt+Tab](evidence/phase10/shell.json) 打开固定切换器后，UI Automation 未找到普通对照窗口，无法据此判断卡片是否缺席。另一次[临时离线 OCR 检查](evidence/phase10/shell-ocr.json)也没有匹配到对照标题。只保存计数，复测脚本仅使用 UI Automation。退出切换器后原前台和卡片层级恢复，测试进程正常退出。没有验证按住 Alt 连续切换。

本次按约定跳过 Win+M。Windows 10 未验证。任务栏显示桌面按钮、实际 Explorer 重启、锁屏、睡眠、物理热插拔及分辨率切换仍待实机测试。未通过注入或未公开的 Shell 消息强制维持层级。

## 复测

按[构建说明](RELEASE.md) 在 desktop-host 目录运行。使用 PowerShell 7.4 或更高版本，退出同版本实例，保持交互桌面可用。逐条执行，遇到失败先检查输出。所有测试使用专用临时目录，可能在 target 保留样本和报告。多卡片、托盘和搜索测试会打开测试对话框。双屏测试会短暂显示无边框覆盖窗口。驻留期间不要操作测试卡片或调整显示器。

```powershell
cargo build --locked --release
cargo build --locked --profile speed --bin DesktopTiles
pwsh -NoProfile -File tests/render-smoke.ps1 -Portal -Exe ./target/release/DesktopTiles.exe -Seconds 10
pwsh -NoProfile -File tests/portable.ps1
pwsh -NoProfile -File tests/persistence.ps1
pwsh -NoProfile -File tests/multi.ps1 -Seconds 2
pwsh -NoProfile -File tests/portal.ps1 -Seconds 2
pwsh -NoProfile -File tests/tray.ps1
pwsh -NoProfile -File tests/displays.ps1
pwsh -NoProfile -File tests/search.ps1
pwsh -NoProfile -File tests/scale.ps1 -Seconds 10
pwsh -NoProfile -File tests/endurance.ps1
pwsh -NoProfile -File tests/residency.ps1 -Seconds 10
pwsh -NoProfile -File tests/residency.ps1 -Seconds 3600 -Interval 60 -Cycles 0 -LockLayout
```

### 可选的前台兼容性检查

以下检查会临时切换桌面或覆盖屏幕。请先保存工作，使用空闲测试会话，关闭其他版本的卡片。虚拟桌面脚本使用 Win+Ctrl+D 创建临时桌面，只在通过身份及空桌面检查后发送关闭快捷键。如果检测到干扰，可能会保留新桌面。全屏程序支持 Esc 退出。C++、C# 和 PowerShell 仅用于测试。请在 Visual Studio x64 开发者 PowerShell 下运行，先按上文编译应用。

```powershell
cl.exe /nologo /W4 /WX /std:c++17 /EHsc /O2 /MT /Fetarget\present.exe /Fotarget\present.obj tests\fixtures\present.cpp
pwsh -NoProfile -File tests/presentation.ps1
pwsh -NoProfile -File tests/presentation.ps1 -Show
pwsh -NoProfile -File tests/presentation.ps1 -Show -Exclusive
pwsh -NoProfile -File tests/virtual.ps1 -CreateTemporaryDesktop
pwsh -NoProfile -File tests/displays.ps1 -WinD
# 仅检查任务栏和最大化窗口时省略 -ShellLists。缺少对照窗口会返回失败。
pwsh -NoProfile -File tests/release-shell.ps1 -ShellLists
```
