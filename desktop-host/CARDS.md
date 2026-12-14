# DesktopTiles · Phase 4 多卡片及布局管理

双击包内 `DesktopTiles.exe`，返回桌面，选择本地文件夹。也可一次传入多个本地绝对路径，每个参数打开一张独立卡片。

```powershell
.\DesktopTiles.exe "$env:USERPROFILE\Documents" "$env:USERPROFILE\Downloads"
```

![网格视图](evidence/phase4/grid.png)

- 右下角加号新建空卡片。左上角文件夹可绑定或换绑。右上角 × 只关闭当前卡片，最后一张关闭后退出。程序不会随卡片删除实际目录。
- 拖动标题区域移动卡片，拖动边缘或角调整宽高。底部的锁同时禁止移动和缩放。标题栏的箭头可以折叠和展开，锁定时也可使用。
- 底部铅笔打开原生名称编辑器，留空恢复目录名。修改卡片名称只影响标题。底部视图按钮切换网格和列表，标题栏排序按钮循环切换名称、最新和大小。每张卡片分别保留设置，退出后不写入配置。
- 双击打开、单击选择、滚轮滚动与实时更新沿用 [目录映射](PORTAL.md) 和 [监听服务](WATCHING.md)。仅显示本地目录第一层。目录选择器和名称编辑器一次打开一个。

![列表与自定义名称](evidence/phase4/list.png)

![折叠状态](evidence/phase4/folded.png)

## 窗口与共享资源

[窗口管理器](src/portal/manager.rs) 在 UI 线程按 HWND 路由消息。每张卡片独立持有窗口、画面、交互状态和订阅。注册表在调用 User32 前释放借用。关闭时先移除映射，最后一个回调引用释放时按顺序注销宿主、取消任务、释放渲染资源和窗口。新建位置在主屏工作区内优先避开已有卡片，空间不足允许重叠，不移动原有窗口。

[桌面宿主](src/host.rs) 共用一个前台事件钩子，最后一张卡片退出时注销。单击时只在相邻的本进程卡片间调整层级。工厂与字体共享，绘制在一个 UI 消息循环内按需进行。每张卡片需要单独的分层窗口缓冲区、渲染目标及目标相关位图，内存随像素面积增加。

[后台队列](src/portal/jobs.rs) 启动时共用目录监听与图标解码线程，首次打开文件时再启动共享的 Shell 线程。每个窗口在图标和打开队列各保留至多一份待处理请求。独立版本号和结果槽隔离取消、关闭及迟到结果。解码线程按键缓存 128 份图标，像素经 Arc 共享，COM 对象留在创建线程。同目录复用监听与索引，同排序复用快照。沿用最多 31 个主动监听数据源的限制，超限目录先手动刷新。其他数据源释放名额后，等待中的目录会按最早有效订阅顺序尝试接入，并重新扫描一次。

## Windows 11 实测

Windows 11 x64 build 26300，125% 缩放，MSVC x64。Release 为 548 KiB，Speed 为 622.5 KiB。分发版使用 Release。没有新增依赖。

- [Rust 测试](evidence/phase4/tests.txt) 共 27 项通过，包括卡片群组层级与钩子释放、锁定及折叠命中、多 DPI 布局、目录共享和取消。格式、编译、严格 Clippy、两种优化构建与独立探针检查通过。
- [Release](evidence/phase4/release.json) 和 [Speed](evidence/phase4/speed.json) 各通过 35 项多卡片检查。五张卡片绑定同目录，新增第六张并通过原生选择器绑定另一目录。改名、取消、恢复默认名、视图、排序、选中、锁定与折叠互相独立。折叠期间的目录更新在展开后可见。关闭五张后剩余卡片继续更新，原目录和文件保留。
- Release 五张同目录卡片静置 30 秒，监听唤醒、帧数、绘制、请求、扫描、解码及进程 CPU 时间均无增量。系统选择器使用后，以剩余一张卡片预热 5 次，再新建并关闭 100 张空卡片。前后均为 779 个句柄、94 个 GDI 对象、50 个 USER 对象、50 个进程线程。系统组件也可能创建线程和缓存，不能据此推断长期无泄漏。
- [拖动实测](evidence/phase4/drag.json) 在两张卡片下成对执行 Win+D，原生标题拖动位移为 (62, 26) 像素，右边和下边分别增加 62 和 26 像素，前台恢复。首次尝试在标题拖动检查中止，原因未定位。后续分别对两张卡片完成测试，记录保留最后一次。未重启 Explorer。
- [单卡片回归](evidence/phase4/portal.json) 11 个窗口共 57 项检查通过。[关闭诊断时的分发版](evidence/phase4/normal.json) 绑定源码子目录，8 项检查通过，静置 15 秒 CPU 时间增量 0 ms。

### 不同目录下的资源占用

[规模测试](evidence/phase4/scale.json) 每组单独启动一个 Release 进程，开启只读诊断。每张卡片绑定不同的本地目录，确认 6 个文本文件和一个子目录、两类图标和监听状态后，静置约 30 秒。记录结束时的值。初测路径含父目录段，未能证明成功绑定，已舍弃并改用解析后的绝对路径和逐卡校验。

| 卡片数 | 工作集 MiB | 私有工作集 MiB | Private Bytes MiB | Commit MiB | CPU 时间增量 ms | 句柄 | GDI | USER | 线程 |
|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 1 | 35.59 | 9.68 | 21.12 | 21.12 | 0 | 287 | 44 | 10 | 21 |
| 3 | 41.40 | 12.32 | 22.72 | 22.72 | 15.625 | 297 | 52 | 12 | 26 |
| 5 | 48.68 | 15.67 | 24.78 | 24.78 | 78.125 | 307 | 60 | 14 | 28 |

从一张增加到五张，工作集增加 13.09 MiB，私有字节增加 3.66 MiB。**工作集高于 30 MiB 预算。** 五张的 CPU 时间折合约 0.26% 单个逻辑核，尚未证明持续低于 0.1%。Private Bytes 和 PrivateUsage 不相加。GPU 引擎结束时样本均为 0，未持续采集。每组仅一次短测，受系统组件加载、后台活动及计时精度影响。Windows 10、多显示器混合 DPI 与长时间运行尚未验证。

## 构建和复测

在本目录使用 Rust MSVC x64、Windows SDK、PowerShell 7。交互测试仅在可用的 Windows 桌面上运行。测试程序在 target 下创建独立样本目录。[多卡片测试](tests/multi.ps1) 会操作测试进程自己的选择器和名称对话框。[单卡回归](tests/portal.ps1) 包括短暂调整自建空目录的权限，并通过默认关联启动测试标记程序。最后一项 [拖动测试](tests/card-drag.ps1) 会切换桌面并移动鼠标，需要暂时停止键鼠操作。

```powershell
cargo fmt --check
cargo check --locked
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked -- --nocapture --test-threads=1
cargo build --release --locked
cargo build --profile speed --bin DesktopTiles --locked
pwsh -NoProfile -File tests/multi.ps1 -Seconds 30
pwsh -NoProfile -File tests/multi.ps1 -Profile speed -Seconds 5
pwsh -NoProfile -File tests/portal.ps1 -Picker -Seconds 5
pwsh -NoProfile -File tests/scale.ps1 -Seconds 30
pwsh -NoProfile -File tests/render-smoke.ps1 -Portal -Exe .\target\release\DesktopTiles.exe -Seconds 15
pwsh -NoProfile -File tests/card-drag.ps1
```
