# DesktopTiles 工程审查 · 2026-12-14

**建议作为 Windows 11 试用构建，暂不承诺低内存或跨版本正式支持。** 文件操作保护有所加强，空闲开销低。工作集随可见卡片数显著增长。Shell 的文件操作和桌面兼容性仍有边界。

审查基于 c920583 加审查开始时已存在的工作区改动。主程序来自 `desktop-host`，以下 P 指 `desktop-host/src/portal`，H 指 `desktop-host/src`。根目录 `src` 是另一套预览程序。两套程序分别构建，测试进程按 PID 隔离。没有改写 dist/phase10 的发布文件。审查前已有的监听槽位自动补位、延迟启动 shell-open、部分绘制失败恢复、预览版对话框及异步 I/O 修正均计入基线。

## 风险与改动

| 等级和状态 | 位置 | 原因、处理及验证边界 |
|---|---|---|
| P0 未确认 | 两套程序的 FFI 和文件路径 | 未复现永久误删、越界写或悬空缓冲区。静态检查、正常路径测试和故障注入不能证明不存在 UB 或第三方 Shell 扩展故障。 |
| P1 已改 | H/frame.rs:155，P/main.rs:333、663、708、766、886 | 重建目标失败后右键仍按新列表命中旧画面，拖入注册仍有效。普通呈现错误还会请求整个进程退出。现在丢弃画布，单卡每次连续故障最多追加一次绘制，停止左右键文件操作，释放捕获并撤销拖入，恢复后重新注册。注入 D2D 错误及 E_FAIL，测试按钮分类和重试上限。未模拟物理断显或正在进行的外部拖放。 |
| P1 已改 | P/main.rs:360，P/transfer.rs:162、352、380 | 菜单期间目标文件夹可被同名本地目录替换，剪切粘贴可能移错位置。打开菜单前取卷号与文件 ID，选择后和调用 paste 前各检查一次。只打开元数据，支持盘符根目录。用真目录改名并重建验证拒绝，未读取实际剪贴板。 |
| P1 已改 | src/shell.rs:245、381，src/filesystem.rs，P/shell.rs | 旧程序多选菜单没有在返回后验证每个目标，重命名缺少碰撞预检。增加检查，拒绝设备名、控制字符、已存在或无法核对的目标。两个版本限制末尾点或空格的目录段，主程序也限制双击打开的末级名称。旧版菜单粘贴做本地路径校验，仍未实现主程序相同的完整目录身份保护。 |
| P1 已改 | src/app.rs:788，src/config.rs:248，P/storage.rs | 两程序的互斥量名称不同，默认布局路径相同。预览版现在获取相同的 config.json.lock，异常退出路径也先等待保存线程。旧版遇备份访问失败停止恢复。测试验证锁互斥和释放。无法约束未更新的旧 EXE 或外部编辑器。 |
| P1 防护 | P/config.rs:265、340，src/config.rs:263、338 | 整文件无上限读入可能耗尽内存。两版限制读取为 4 MiB 加一字节，拒绝过大的输入和写入，保留原件且不进入损坏恢复。两套超限测试通过。此限值是本次工程选择，未限制小 JSON 中大量空卡片的展开成本。 |
| P2 已改 | P/storage.rs:43、76 | 无界通道按动作排队整份配置。改为一份待写快照加容量 1 的唤醒通道，锁外写入。磁盘缓慢时可同时有一份正在写入。450 ms 防抖，断开时冲刷。连续 20 次提交后检查最新布局，另有真实便携配置恢复检查。 |
| P2 已改 | Cargo.toml、Cargo.lock | 预览版非必要的 Windows 接口生成宏引入两版 syn。关闭默认特性，显式保留 std 以支持 I/O 错误转换。两版 cargo tree -d 均无重复。预览版 EXE 前后均为 711168 字节。 |
| P2 待处理 | P/watch.rs:147、287、412、518，P/index.rs | 命令通道无硬上限，慢枚举与排序会阻塞其他目录。增量发生时清除所有排序索引，大目录重复排序成本高。优先合并同一订阅连续 Refresh、Filter、Reorder，保留 Bind/Remove/Exit 顺序。用长目录与高频变更叠加测延迟，再决定是否拆出枚举线程。 |
| P2 待处理 | P/main.rs:333、868，P/transfer.rs，P/jobs.rs:100 | 拖入目标在同路径目录重建后可能继续沿用旧对象。Shell 解析、菜单扩展及身份检查仍会占用 STA。窗口过程其他未处理错误仍会退出整个进程。队列析构最多等待 250 ms，无法保证阻塞中的 Shell 扩展已退出。建议跟踪重新连接代次、重建拖入对象，在系统调用失败时按卡片隔离并记录 HRESULT。 |
| P2 待处理 | H/renderer.rs，P/state.rs，P/manager.rs:166 | 各窗口软件 DC、DIB、目标位图随卡片增长。配置快照仍克隆和排序全部卡片。先测不同 DPI、窗口尺寸、隐藏状态与缓存命中，再优化。 |
| P3 待处理 | 两套同名程序、P/main.rs | 配置与文件策略发生分叉。明确发布入口，后续将稳定的文件名、身份和配置边界测试共享。避免在这次审计整体重写。 |

## 资源和 FFI

[逐处索引](unsafe.csv)按源文件、行、所属函数和源码安全注释记录 290 个 unsafe 块（主工程含探针和测试 183，根预览 107）、15 个 FFI 回调定义以及 1 个 unsafe 构造函数。索引由源码提取，用于复核定位。未使用 Miri、Application Verifier 或形式化验证。未发现手写 unsafe impl Send/Sync。重点复核如下。

- **窗口和回调**。H/lib.rs 的 Window 管理 HWND，Manager 以 Rc 持有各 App，线程局部 CURRENT 为 Weak。App 的 target 位于 _window 前。系统光标和旧版 IDI_APPLICATION 是借用资源，新托盘 HICON 属于进程。主回调使用 system ABI 和 catch_unwind，探针测试转发函数只调用 DefWindowProcW。EnumWindows 和 EnumDisplayMonitors 同步借用栈变量，不跨异步边界保存。MINMAXINFO、WINDOWPOS、DPI RECT 依赖系统同步消息提供有效对齐指针，非空判断自身不能证明有效性。对话框模板使用 u32 对齐，文本缓冲区限长。菜单、COM、SetWindowPos 会重入，后续应覆盖嵌套模态与消息延迟。
- **图形**。检查 H/renderer.rs、frame.rs 和旧版 renderer.rs、icons.rs。BeginPaint/EndPaint、BeginDraw/EndDraw 配对，主程序 DC 先恢复旧 GDI 对象，释放目标后回收 DIB 与 DC。32 位 DIB 限制 16777216 像素，诊断切片先 GdiFlush，图标 WIC 解码限定 128 × 128 并校验步幅。成功获取的 HICON、旧版缩略图 HBITMAP 分别 DestroyIcon、DeleteObject。系统图像列表不自行销毁。共享工厂与字体，目标相关位图分开缓存，主程序隐藏时释放画布。旧版绘制的异常路径缺少同等 RAII 保护。
- **I/O 与调度**。P/watch_io.rs:118 和 src/filesystem.rs 使用 DWORD 对齐固定分配，UnsafeCell 在挂起期间只供系统访问，读完检查长度再解析，Drop 请求取消并等待完成。依据 [CancelIoEx 文档](https://learn.microsoft.com/en-us/windows/win32/api/ioapiset/nf-ioapiset-cancelioex)取消返回不等于请求已完成。OwnedHandle 管理文件、事件、互斥量，查找句柄使用 FindClose。若驱动迟迟不完成，退出 join 可能阻塞。31 个活跃目录各最多两个等待槽，另有一个命令事件，超出转手动刷新，槽位释放自动提升。真实溢出、连续取消、突发合并与撤销订阅有测试。
- **COM/OLE**。UI 用 OleInitialize 建 STA，RegisterDragDrop 后由 Target 析构注销，PIDL 和目录字符串用 CoTaskMemFree。64 次注册和重复撤销测试通过。图标线程 MTA 内 WIC 与列表先于 apartment 释放，打开文件线程单独初始化。跨线程发送路径、数据和无指针唤醒，未见 COM 指针跨线程。PostMessageW 和部分释放返回值仍被忽略，队列满时可能丢失通知。
- **CPU 与内存**。主程序单进程、单 UI 线程、共享监听与图标线程，打开线程按需创建，启用存储时另有保存线程。没有每卡线程、Tokio、持续帧循环、定时扫描或主动清空工作集。系统线程计数包含 COM、Shell 等运行库。消息泵与后台队列阻塞等待，90 ms 文件静默窗口最长 350 ms，批次超过 4096 名称转重扫。桌面、托盘重试有界，系统事件延后 400 ms 合并。目录项和同排序视图可共享，过滤产生额外索引。共享像素、每卡图片和每目标位图各有 128 项容量，主程序未预生成高清缩略图。没有测得锁等待时间分布。

## Windows 11 实测

系统 Windows 11 x64 10.0.26300，AMD Ryzen 9 7945HX，16 核 32 线程，系统报告内存 16844877824 字节，RTX 4060 Laptop GPU 驱动 32.0.16.1771，另有 GameViewer 虚拟显示适配器。屏幕工作区分别为 2560 × 1380 和 2560 × 1528，120 与 144 DPI。Rust 1.97.1，LLVM 22.1.6，x86_64-pc-windows-msvc，静态 CRT，Release s、LTO、单代码生成单元、strip。未执行主动工作集清理。

主程序修改前 [before.json](before.json)，修改后 [scale.json](scale.json)、[empty.json](empty.json)。诊断模式不读写用户布局。各进程启动后等约 2 秒，多卡检查所有窗口与监听后采样 45 秒。普通目录含 6 个文本文件和 1 个子目录。卡片计数器取一个样本窗口，进程指标覆盖全部卡片。0 卡使用新增的 `--diagnostics --empty` 单独测量控制器与共享线程池，不改变最后一张正常卡片关闭即退出行为。

| 场景 | 工作集 MiB | 私有工作集 MiB | Private Bytes MiB | 私有提交 MiB | HANDLE | GDI | USER | 线程 | CPU 增量 ms |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 0 卡 | 13.04 | 1.49 | 2.07 | 2.07 | 167 | 3 | 5 | 3 | 0 |
| 1 空目录 | 34.61 | 7.67 | 13.76 | 13.76 | 318 | 7 | 8 | 18 | 0 |
| 5 普通目录，改前 | 54.02 | 15.16 | 28.55 | 28.55 | 375 | 63 | 16 | 25 | 0 |
| 5 普通目录，改后 | 52.89 | 15.00 | 26.84 | 26.84 | 374 | 63 | 16 | 25 | 0 |
| 20 普通目录 | 112.54 | 37.22 | 49.76 | 49.76 | 506 | 124 | 31 | 32 | 0 |
| 单卡 1000 文件 | 38.49 | 9.75 | 21.36 | 21.36 | 346 | 47 | 12 | 22 | 0 |
| 单卡 10000 文件 | 41.58 | 12.84 | 24.25 | 24.25 | 346 | 47 | 12 | 23 | 0 |

表中为末次采样。Private Bytes 取 Process.PrivateMemorySize64，私有提交取 K32GetProcessMemoryInfo 的 PrivateUsage，数值重合，不能相加。私有工作集取 CIM WorkingSetPrivate。除无卡场景未采 GPU 外，规模测试结束时 GPU 引擎利用率总和为 0。进程累计 CPU 时间分辨率有限，0 表示未测得增加。测试在日常会话中进行，期间另有构建活动。改前后各一轮，5 卡工作集低了 1.13 MiB，不能据此推断稳定节省。两次都超出 10～30 MiB 预算。可确认的优化是待写配置从无界排队变为单槽。规模测试没有启用保存线程，无法用它量化此优化。

- **驻留**。[第一轮](idle.json) 使用独立便携配置、5 张锁定卡片、2 次隐藏恢复。每 20 秒采样约 181.19 秒，累计 CPU 增加 218.75 ms，按 32 线程折算整机 0.00377%。末段一张卡片帧数从 4 到 18，其他四张不变，触发原因未记录。全部卡片扫描各 1 次，服务唤醒计数维持 5，写入增量为 0，GPU 引擎采样均为 0。GDI 63 不变，HANDLE 389 到 383，线程 30 到 15。[第二轮](idle-repeat.json) 不先隐藏，每 15 秒采样，共 120.46 秒，CPU 时间增量、写入、重绘、扫描及额外监听唤醒均为 0，HANDLE 413 到 406，GDI 64 不变。测试不能代替连续多日运行。之前的[一小时记录](../../desktop-host/evidence/phase10/hour.json)来自不同二进制，仅供参考。
- **变化与生命周期**。[stress.json](stress.json) 使用同哈希 target/release 程序。500 次创建并删除，再写终态文件。377 ms 后观察到预期数量，磁盘剩 1 文件。1502 条通知、一次批处理、一次增量补丁、含初始枚举总扫描 1 次。服务唤醒累计 1504，合并发布没有消除内核唤醒。每约 10 ms 发送一次 SetWindowPos，共 200 次，帧数从 2 到 3，期间缓存从 0 到 1，无法独立归因于位移。该测试模拟连续移动，未接管鼠标进行真实拖动。预热 5 次，之后创建销毁 100 次，各 25 次检查点 HANDLE 378、GDI 50、USER 13，线程从预热 27 增至 30，25 秒后为 29。短测无句柄线性增长证据，不能排除慢泄漏。
- **显示与布局**。[双屏测试](displays.json) 21 项和[持久化测试](persist.json) 13 项通过。实际将测试 HWND 跨屏移动并检查 DPI 与尺寸，模拟拓扑变化、WTS、挂起恢复和 TaskbarCreated。独立测试窗口验证父窗口消失和重新定位。未重启 Explorer、热拔显示器、真正锁屏或睡眠。主题处理依赖 WM_SETTINGCHANGE、WM_THEMECHANGED 和 AppsUseLightTheme，读取失败使用浅色，未更改用户系统主题。
- **桌面层级**。H/host.rs 通过 GetShellWindow、进程身份及 Progman、WorkerW、SHELLDLL_DefView 类名寻找定位提示。后面三者是经验规则，可能随 Explorer 版本变化。失败时退到 HWND_BOTTOM，定次重试。前台切换钩子限定桌面状态边沿。主程序未嵌入 Explorer 或发送私有命令。上次发布版的 [Win+D](../../desktop-host/evidence/phase10/show-desktop.json)、[虚拟桌面](../../desktop-host/evidence/phase10/virtual.json)、[最大化窗口与任务栏](../../desktop-host/evidence/phase10/maximized.json)、[全屏](../../desktop-host/evidence/phase10/d3d-fullscreen.json)结果仅作历史证据。卡片跨虚拟桌面共享，不能依赖它们隔离内容。上次[切换器](../../desktop-host/evidence/phase10/shell.json)未识别对照窗口，Alt+Tab 排除仍未验证。本次未操作 Win+D、Win+M 或切换虚拟桌面。Windows 10、ARM64 和具体游戏未验证。

## 文件边界

- P/transfer.rs 的单卡菜单当前只传一个文件。SHDoDragDrop 协商复制、移动、链接，原生目录 IDropTarget 接收拖入。临时目录测试实际完成复制、移动、创建快捷方式、Unicode 重命名、拒绝占用名称。测试不触碰用户剪贴板和回收站。多选路径保护还需在主程序扩展多选时逐项执行。
- P/transfer.rs:457 的删除默认选择取消，经确认重新验证身份，使用 [Shell 回收和永久删除警告标志](https://learn.microsoft.com/en-us/windows/win32/api/shobjidl_core/nf-shobjidl_core-ifileoperation-setoperationflags)。警告不能证明操作一定可回收。PerformOperations 成功后仍检查 GetAnyOperationsAborted，部分完成不回滚。未知动词、第三方菜单、拖入与粘贴交由 Shell 处理。无法保证外部扩展遵循相同的二次确认。建议隔离虚拟机验证回收站禁用、满盘、冲突取消和跨卷剪切，必要时增加 IFileOperationProgressSink 逐项记录。
- 检查路径到实际 Shell 执行之间仍有替换时间窗。打开、读取元数据、后续路径调用不是一个原子事务。目录逐段拒绝网络盘、UNC、设备路径、重解析点和云占位属性，主程序避免为受限文件取真实路径图标。普通用户主动调用外部 Shell 动词仍可能引发下载或网络访问。未用真实 OneDrive、权限变更、断网卷、超长路径和各类联接点完成端到端验证。路径使用 OsString 与 UTF-16，显示使用有损转换，部分非标准名称拒绝改名。
- 移除卡片只改内存注册表和配置，不调用删除文件接口。最后一张关闭时先保存并退出，下次可能重新出现。配置通过独占锁、同目录新建临时文件、sync_all、改名及备份恢复。不能保证突然断电后的目录项持久化。配置仍以明文保存目录，便携模式应放在用户可控的本地目录。

## 构建和依赖

[检查日志](checks.txt)中主工程 10 + 1 + 38 项，旧版 12 项，共 61 项通过。两个工程依次执行 cargo fmt --check、cargo check --locked --offline、cargo clippy --locked --offline --all-targets -- -D warnings、cargo test --locked --offline -- --test-threads=1、cargo build --release --offline --locked、cargo tree -d。两处 nothing to print 是无重复依赖的输出。主程序 EXE 从 859648 降至 849408 字节。静态 CRT，[导入清单](imports.txt)只见系统 DLL，不代表第三方 Shell 扩展不会动态加载。Cargo.lock 固定依赖，未固定全部 Windows SDK、链接器和 PE 时间信息，未证明逐字节可复现。

- windows 0.101.0 绑定窗口、图形、COM、Shell、WTS、注册表、异步 I/O。windows-core、windows-result、windows-strings、windows-link 提供接口、HRESULT、字符串和系统链接。windows-collections、windows-future、windows-numerics、windows-reference、windows-time 为绑定的传递支持，旧版 std 还依赖 windows-threading。没有独立异步运行时。未逐项裁剪全部 Win32 特性。
- serde、serde_core、serde_derive 负责布局结构序列化和派生，serde_json 负责 JSON 及 Value 迁移。itoa、zmij、memchr 支持数值格式化和字节搜索。proc-macro2、quote、syn、unicode-ident 为构建期派生工具。两版合并去重 22 种锁定外部包版本。
- 本机无 cargo-audit。下载 [RustSec 数据库](https://github.com/RustSec/advisory-db) 快照并按锁文件中 crate 名逐个匹配，手工对照命中项的 patched 范围，详见[版本与公告](rustsec.json)。windows 0.101.0 超过 2022-0008 修复版本，serde_json 1.0.157 覆盖 2026-0649、[2026-0650](https://rustsec.org/advisories/RUSTSEC-2026-0650.html)、2026-0659。未找到适用的已知公告，不能排除新披露问题。建议 CI 增加正式 cargo audit 及依赖来源校验。

## 复测与下一步

在 desktop-host 下构建后依次运行以下命令。测试会创建隔离文件和真实窗口，请在测试会话中运行，避免同时启动同名实例。测试夹具不随主程序驻留。

```powershell
cargo build --locked --offline --release --bin DesktopTiles
pwsh -NoProfile -File tests/empty.ps1 -Seconds 45
pwsh -NoProfile -File tests/audit.ps1 -Seconds 45
pwsh -NoProfile -File tests/audit-stress.ps1 -Seconds 25
pwsh -NoProfile -File tests/displays.ps1
pwsh -NoProfile -File tests/persistence.ps1
pwsh -NoProfile -File tests/residency.ps1 -Count 5 -Cycles 2 -Seconds 180 -Interval 20 -LockLayout
pwsh -NoProfile -File tests/residency.ps1 -Count 5 -Cycles 0 -Seconds 120 -Interval 15 -LockLayout
```

下一轮优先给诊断模式增加按原因分类的失效计数，复核末段 14 帧。随后用 WPR/WPA 区分 DIB、Direct2D、Shell 模块及线程池内存，测试 24 小时运行、重复更换目录及阻塞磁盘。避免根据一次工作集差异更换渲染框架或频繁裁剪工作集。
