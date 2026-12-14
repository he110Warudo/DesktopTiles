# DesktopTiles 工程审查 · 2026-12-13

主评对象为 desktop-host 的 Phase 4，以下 P/ 指 desktop-host/src/portal/，H/ 指 desktop-host/src/，src/ 指根目录旧预览版。两者独立构建、同名输出。目录没有 Git 元数据，未覆盖 dist 或结束用户实例。当前适合继续受控试用。五卡片工作集超预算，尚不能据此认证长期稳定性或跨版本兼容。

## 最终复核

当前构建通过两个包的格式、检查、严格 Clippy、测试和两种优化构建。Phase 4 包 31 项、旧版 11 项，共 42 项。Release / speed 体积分别为 563200 / 642048 字节、705024 / 871424 字节。后文的全矩阵和 120 秒观测属于第一轮，最终版本复测如下。

- [五卡片 60 秒](final5.json) 使用 audit.ps1 -DailyOnly -Seconds 60。工作集 55.1 MiB，私有工作集 16.4 MiB，私有字节与提交量各 26.3 MiB。进程 CPU 时间差 0 ms，末次 GPU 采样 0，抽样卡片帧数与扫描数不变，服务唤醒计数维持 5。线程 29→25、句柄 346→339、GDI 61、USER 15→14。五卡总工作集比原始基线高约 5.7 MiB。两次采样时长不同，不能将变化完全归因于代码。
- [压力复测](final-stress.json) 使用 audit-stress.ps1 -Seconds 5，500 次创建与删除加最终标记文件，374 ms 达到预期数量，1502 条记录、1 批、1 次增量、0 溢出，磁盘最终状态断言通过。100 次增删空卡后 GDI 47、USER 11、句柄 326 保持，线程 27→30，5 秒后仍为 30。两轮均未满足原 multi.ps1 的线程增长门槛。下一步应以 ETW 线程创建栈定位来源。未证明泄漏，也未排除。
- P1 文件误操作风险。src/app.rs action 和 src/shell.rs identity、rename、recycle 在模态交互两侧比较卷序列号及 128 位文件 ID，确认后重新检查父目录。只请求元数据，打开末级重解析点自身，不持有整批句柄。无法核实身份、末尾点或空格时拒绝操作。临时文件同名替换测试通过。代价是大批量操作在 UI 线程增加两遍查询，部分文件系统或权限下操作会被拒绝。该检查无法覆盖首次取样之前、最后检查到 Shell 执行之间的替换，也不拦截系统菜单或外部拖放处理器。
- P1 绘制失败隔离。H/frame.rs finish_draw 仅对 D2DERR_RECREATE_TARGET 在 EndPaint 后为该卡安排一次额外重绘，连续失败等待外部事件，成功后重置。P/main.rs 暂停旧画面点击并释放本卡捕获。InvalidateRect 成功后才记入待绘区域。测试注入连续错误验证同伴不受影响及重试上限，未人为断开物理 GPU。其他错误仍有全局退出风险。
- P2 断开的工作队列在 P/jobs.rs Lane::submit 投递失败后会清理未投递项，避免第二次提交误报成功。重复失败测试通过。P/watch.rs 在名额释放时自动接入等待源，真实 32 目录测试覆盖补扫和后续通知。src/platform.rs Ole 改为仅可在初始化线程持有的私有构造守卫。src/app.rs 检查 TaskbarCreated 注册返回值，避免误把 WM_NULL 作为重启消息。

## 第一轮风险与处理

|级别|位置与原因|处理及残余风险|
|---|---|---|
|P0 潜在 UB|src/ui.rs dialog 原先直接解引用 WM_INITDIALOG 的 LPARAM 并在 GWLP_USERDATA 保存栈指针，重复或异常初始化消息会破坏前提|改用线程局部 Cell 保存输入输出，嵌套模态调用保存和恢复外层状态。无消息指针解引用。未交互回归旧版改名框|
|P0 预防性加固|src/filesystem.rs Watch::arm 原先将 Box 字段的可变借用指针交给异步 I/O，缓冲长度另取共享引用，跨移动和内核写入的别名约束难以维护|对齐 Phase 4 的 UnsafeCell 和原始字段指针，统一缓冲类型、拒绝重复提交。保留取消后等待完成。未复现内存损坏|
|P1 潜在文件误操作|src/shell.rs rename、recycle 仅检查 PerformOperations 返回值，部分操作取消可能仍返回成功|新增 perform 检查 GetAnyOperationsAborted，传回取消状态。src/app.rs procedure 对取消静默处理，已完成的部分不会回滚。未实际删除用户文件|
|P1 残余|P/main.rs procedure 任何处理错误和 panic 都请求整个进程退出。H/frame.rs paint、H/renderer.rs render 的设备重建重试仍失败时可能连带关闭所有卡片|保留 panic 退出边界。后续对可恢复绘制错误隔离单卡片，注入设备丢失、内存不足和窗口消失测试，避免无限重绘。未复现崩溃|
|P2|P/jobs.rs Pool::start 固定启动 shell-open|改为 OpenLane 首次提交时初始化，跨卡共享，失败可再试。首次双击多一次线程创建。新测试用无效路径验证一次初始化、两个邮箱和失败返回，未启动外部应用|
|P2|P/watch.rs Service::bind，command，run 与 P/index.rs Index::read 同线程，同步枚举阻塞其他目录收包，命令 channel 无硬上限。31 个源后仅手动刷新，第一轮释放名额不会自动提升旧订阅，最终已修复|先测跨目录延迟与队列峰值。合并相同订阅的刷新、排序和卷事件，保留解绑顺序，释放名额后按需重挂。避免简单改成 UI 阻塞发送|
|P2|P/watch.rs Source::ready 收包失败后清空 contents，flush 的 rebuild(false) 只重扫。Mailbox::send 在 PostMessage 失败时丢弃结果。P/jobs.rs 也忽略投递失败，可能让 opening 停留在等待状态|提供有限重试和可见失败反馈，保留最新结果。禁止无条件定时扫描。Directories::drop 无超时 join，慢盘可能拖延退出，不能提前释放 I/O|
|P2|H/renderer.rs Dib、Canvas 与 P/state.rs pictures 每窗口独立。472×400 DIP 在 120 DPI 下单个 BGRA DIB 约 1.13 MiB，另有 D2D 目标、位图和字体开销|先用 ETW/VMMap 区分映射和私有分配，测隐藏、折叠后回收绘制目标的收益。跨目标位图不能直接共享。未清工作集|
|P2|H/host.rs handle 在 WM_DISPLAYCHANGE 只校正层级，P/manager.rs add 使用主屏工作区。移除副屏后可能无法找回卡片|按最近有效工作区限制标题栏位置，补主副屏切换、负坐标、混合 DPI 测试|
|P2|src/filesystem.rs local 与 P/shell.rs validate_directory 的路径检查和实际使用之间可发生替换|旧版补拒目录组件中的冒号。两版均未提供身份锁定。旧版破坏性操作应在确认后复核卷和文件 ID，目标变化则取消。不要把本地路径检查当隔离边界|
|P2|H/host/tests.rs 多测试并发操作同一桌面 Z 序，出现 immediately_above(app,a) 失败|串行复测通过后增加仅测试使用的互斥锁，连续五轮库测试通过。外部窗口仍可能干扰|
|P3|两套 Cargo 包、同名 EXE 和独立窗口代码易混用|在分发清单注明包、阶段和散列。保留探针，避免把旧版文件操作直接移入当前版本|

## 结构、资源及文件安全

每次启动一个进程。Phase 4 可同时启动多个实例，没有会话单实例限制。UI GetMessageW 等待，目录线程 WaitForMultipleObjects，无事件时无限等待。图标线程阻塞接收，打开线程按需，未见异步运行时或按卡建线程。系统线程数含 COM、Shell 等。共享 Graphics、前台 Hook、同路径索引和排序快照。Manager 使用 Weak 回指，关闭移除 Rc，订阅注销。批处理静默期 90 ms、最长 350 ms、超过 4096 名称回退扫描。图标共享像素和每卡缓存各限 128 项，按可见区加载。每次文字绘制新建 UTF-16 Vec，父目录匹配存在重复小写转换，同父目录仍重复监听。后续按采样热点决定是否优化。

[unsafe 位置清单](unsafe.csv) 收录两包含探针和测试的 217 个代码块。重点人工核对以下路径，清单仅是定位索引，未完成每块的独立安全证明或所有失败分支实测。

- H/lib.rs Window、H/host.rs 及 P/manager.rs 在 UI 线程管理 HWND、共享 Hook 和定时器。WndProc 和主要枚举回调有 catch_unwind，WM_GETMINMAXINFO、WM_DPICHANGED 等仍依赖系统消息指针契约。未见自定义 unsafe Send/Sync。
- P/watch_io.rs 的 DWORD 缓冲和 OVERLAPPED 同驻稳定分配，事件及目录使用 OwnedHandle。先取完成结果，再按长度读取，Drop 请求 CancelIoEx 后等待。FindFirstFileW 配 FindClose。错误设备长时间不完成仍为风险。
- H/frame.rs 配对 BeginPaint/EndPaint。H/renderer.rs 先释放目标再恢复原选入位图，删除自有 DC 和 DIB。图标尺寸限制 128×128，系统图像列表与提取的 HICON 分开管理。P/shell.rs WIC 在 MTA，选择器和打开操作各在本线程 STA，跨线程仅传拥有的数据。旧版 src/icons.rs 自有位图和图标分别 DeleteObject、DestroyIcon。
- Phase 4 只显示第一层，改标题与关闭不会调用磁盘写删。打开明确双击的选中项，拒绝 UNC、映射远端、重解析及召回属性。普通快捷方式仍可由 Shell 解析到其他位置。Unicode 名保留 OsString，显示可能有损。超长路径、权限改变、云盘、联接点替换和非正常 UTF-16 名的完整交互未实测。
- 旧版 src/shell.rs 使用 Shell 菜单复制、剪切和粘贴，SHDoDragDrop 协商复制、移动和链接，源端不二次删除。OLE 目标注册由 Drop 注销，src/app.rs OwnedCard 先释放卡片再销毁窗口。改名冲突由 Shell 处理，回收请求有显式确认和不可回收警告，继续确认仍可能永久删除。系统右键菜单也有独立语义。未覆盖所有覆盖、拒绝权限、跨卷及取消组合。旧版配置用临时文件、同步、替换及备份。Phase 4 退出不保存布局。

## 第一轮实测与可复现性

Windows 11 专业版 10.0.26300.0，Ryzen 9 7945HX，32 逻辑处理器，约 15.69 GiB RAM，RTX 4060 Laptop 和 GameViewer 虚拟显示适配器，120 DPI。rustc 1.97.1，x64 MSVC，Release s、LTO、单代码生成单元、strip、静态 CRT。PowerShell 7 用 --diagnostics、独立目录和 PID，启动等待 2 秒后确认项目数、可见性、层级与监听。每格一次约 30 秒，非独占桌面，样本不足以证明因果。

[改前](e53.json) 和 [改后](e74.json) 均通过 38 项检查，内含当次哈希和原始字节。Cards1000、Cards10000 表示单卡文件数。多卡每目录 6 文件加 1 子目录。下表单位 MiB，取末值。私有工作集由 CIM 获取，Private Bytes 与 K32 PrivateUsage 提交量分别采集，本轮末值相同，不能相加。

|场景|工作集前→后|私有工作集后|私有字节/提交后|线程前→后|句柄后|GDI/USER 后|
|---|---:|---:|---:|---:|---:|---:|
|空目录|25.5→25.1|7.0|15.3|19→17|184|4/6|
|5 卡|49.4→55.6|16.9|27.7|27→26|340|61/14|
|20 卡|105.5→104.6|36.0|48.2|33→31|381|120/29|
|千文件|37.7→37.2|11.7|25.5|25→22|287|44/10|
|万文件|40.2→39.9|14.3|27.7|25→23|285|44/10|

两轮各场景 CPU 时间差均为 0 ms，受计时分辨率限制。末次 GPU 引擎采样为 0，未连续测量。每组最后枚举的卡片帧数、扫描数及服务唤醒计数无增量。五卡工作集和句柄上升，不能宣称整体节省内存。源码确定仅少预建一个打开线程。

[压力数据](stress.json) 首次脚本点击未命中新建按钮，调整测试 DPI 上下文和比例后通过。500 个文件逐一创建删除再留一个文件，358 ms 观察到最终数量，1502 记录、1504 累计监听唤醒、1 批、1 增量、含初始共 1 扫描，0 溢出。CPU 增加 78.125 ms，含图标初始化。200 次 SetWindowPos 间隔约 10 ms，CPU 增加 62.5 ms，帧数 3→4，含图标完成，不能替代真实拖动。

预热 5 次后再创建关闭 100 张空卡，每 25 次采样。GDI 46、USER 10、句柄 287 保持，线程 26→29，超过原 multi.ps1 的 +1 门槛。随后 120 秒降至 25，句柄 285，工作集 36.75→36.70 MiB。CPU 时间增 15.625 ms，约单核 0.013%，全机 0.00041%，帧、扫描和唤醒均不变。不能排除慢泄漏。零卡即退出，无法测常驻零卡。

复跑使用 desktop-host 下的 pwsh -NoProfile -File tests/audit.ps1 -Seconds 30 和 tests/audit-stress.ps1 -Seconds 120。测试目录位于 target。采样之后增加了测试代码及压力脚本磁盘断言，重建哈希可能不同，原始数据对应采样时二进制。

## 兼容与构建

独立 WS_POPUP、TOOLWINDOW、NOACTIVATE，预期不占任务栏及 Alt+Tab、不抢焦点。H/host.rs 通过桌面类名、Shell 进程和相邻窗口推测锚点，失败降到 HWND_BOTTOM。类名和 Z 序不是公开稳定契约。TaskbarCreated、前台边沿、有限重试和 350 ms 收尾用于恢复。无默认跨进程挂载。主题消息、DPI 建议矩形已实现。实测仅覆盖当前系统的显示和模拟宿主丢失恢复等，未切换 Win+D/M、任务栏显示桌面、最大化、Alt+Tab、锁屏、睡眠、虚拟桌面、主题、全屏游戏或真实多显示器，未重启用户 Explorer。建议在隔离 Win10/11 会话逐项记录前台 HWND、层级、屏幕可达性和恢复后监听，再做 8 小时空闲及慢盘断开实验。

第一轮两包 cargo fmt --check、check、clippy --all-targets -- -D warnings、test、build --release、build --profile speed 均最终通过，Cargo 构建使用 --locked。Phase 4 包 28 测试，旧版 10。Release / speed 字节分别为 562176 / 640000 和 702464 / 868352，仅比较体积。dumpbin 检查当前版静态导入为系统 DLL，未见外置 CRT，动态 Shell 扩展另计。

- windows 0.101 提供原生 API。当前包关闭默认功能，按 renderer 和 portal 启用图形、输入、注册表、Shell、线程、文件及 I/O。传递组件 core/link/result/strings 负责 ABI 与错误字符串，其余 collections、future、numerics、reference、time 为绑定支持。旧版启用默认功能及 OLE、会话通知等，另含 threading、implement、interface。未逐开关裁剪验证。
- 旧版 serde 1.0.230 与 serde_json 1.0.157 负责配置。serde_core、derive 用于类型和派生，itoa、memchr、zmij 用于数字转换和扫描。proc-macro2、quote、syn、unicode-ident 支撑宏。syn 2 与 3 分别来自 windows 宏与 serde 派生，只影响构建。无理由强制统一或额外引入运行时。
- 本机缺 cargo-audit，按两个锁定依赖图向 OSV 批量查询 35 个包版本条目（含重复），未返回匹配。旧版解析 Value，锁定版本达到 [RustSec 2026-0650](https://rustsec.org/advisories/RUSTSEC-2026-0650.html) 修复下限。数据库快照不能保证不存在未知问题。建议 CI 固定 Rust 和 SDK 版本并复查锁文件。
