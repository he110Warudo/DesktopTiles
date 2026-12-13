# DesktopTiles · Phase 2 目录映射

本页记录手动刷新版本。当前默认构建支持 [Phase 3 事件驱动目录监听](WATCHING.md)，完整枚举已移到 `src/portal/index.rs`。

在桌面显示一个真实本地文件夹的第一层内容。分发包内的 `DesktopTiles.exe` 可单独运行。应用不要求管理员权限，不写配置，不安装服务，不注册自启动。

![真实测试目录的网格和选中项](evidence/phase2/selected.png)

## 操作

1. 启动后返回桌面，点击[选择文件夹](evidence/phase2/welcome.png)。也可把本地绝对路径作为唯一参数传入，例如 `DesktopTiles.exe "D:\Projects"`。程序按需从磁盘读取项目，不附带演示文件。
2. 点击左上角蓝色文件夹可换目录。取消选择会保留原绑定。拖动标题移动，拖动边缘缩放，点击右上角 × 退出。
3. 单击项目选中，底部显示文件名。单击空白取消选择。双击通过 Windows 默认关联打开文件或文件夹。可执行文件会实际运行，请只打开可信文件。
4. 点击右侧的排序按钮，按名称升序、修改时间降序、大小降序循环切换，文件夹始终靠前。滚轮每档滚动一行，也可点击或拖动右边滚动条。
5. 点击圆形箭头重新读取。**目录变化后需要手动刷新。** 退出后不保留绑定和布局。此阶段还没有实时监听、文件操作菜单、拖放和缩略图。

可查看[空目录](evidence/phase2/empty.png)、[路径不存在](evidence/phase2/missing.png)、[没有访问权限](evidence/phase2/denied.png)和[不支持的位置](evidence/phase2/unsupported.png)的实际画面。图片从诊断实例的已完成位图导出，未截取其他窗口或用户桌面。

## 运行机制

- [窗口消息](src/portal/main.rs) 沿用 [DesktopHost](src/host.rs) 和 [Phase 1](RENDERING.md) 的独立非置顶窗口。原生文件夹选择器使用 UI 线程的 STA 和 [FOS_PICKFOLDERS](https://learn.microsoft.com/en-us/windows/win32/api/shobjidl_core/ne-shobjidl_core-_fileopendialogoptions)。打开时另一个 STA 通过 [ShellExecuteExW](https://learn.microsoft.com/en-us/windows/win32/api/shellapi/nf-shellapi-shellexecuteexw) 传递原始绝对路径。没有拼接命令行，保留系统提示。
- [目录与图标任务](src/portal/jobs.rs) 使用三个固定后台线程处理枚举与排序、图标、用户请求的打开操作。线程阻塞等待消息。每种任务最多保留一个排队请求和一个待取结果。版本号使过期结果失效。后台通知仅发消息，不跨线程传递 Rust 指针或 COM 接口。退出时先取消请求，每个线程最多等待 250 ms，慢设备或第三方 Shell 扩展可能来不及完成清理。
- [数据模型](src/portal/model.rs) 用 `std::fs::read_dir` 和目录项元数据建立快照，保留原始 OsString 文件名。排序只重排索引，大小使用文件长度，不递归汇总目录。排序期间通过原条目标识恢复选中项。文件目录本身仍需完整枚举，快照的内存随条目数增长。
- [网格](src/portal/layout.rs) 按实际客户区和 DPI 计算可见区间，命中测试与[绘制](src/portal/card.rs)使用同一布局。仅为可见位置请求图标，按类型合并重复请求。文件名使用 [DirectWrite 的截断分隔符](https://learn.microsoft.com/en-us/windows/win32/api/dwrite/ns-dwrite-dwrite_trimming) 尽量保留扩展名。滚动、排序、刷新会取消先前的双击目标。
- [Shell 图标](src/portal/shell.rs) 优先使用 [SHGetFileInfoW](https://learn.microsoft.com/en-us/windows/win32/api/shellapi/nf-shellapi-shgetfileinfow) 的类型查询和系统图像列表。仅尝试为普通本地 EXE、ICO 获取专属图标。后台使用 WIC 转换预乘 BGRA，失败时使用通用符号。像素缓存和当前 Direct2D 目标的位图缓存各有 128 项 [LRU 上限](src/cache.rs)。仅在状态改变、收到异步结果或系统要求时提交画面。
- 唯一直接依赖仍为 windows 0.101.0。新增绑定用于本地文件属性、驱动器类型、COM、Shell 和 WIC。构建仍使用静态 CRT。没有引入第三方 GUI 框架、异步运行时或配置序列化库。

## 实测与局限

Windows 11 x64 build 26300，主显示器 120 DPI。Rust 1.97.1，`x86_64-pc-windows-msvc`。完整检查结果只对应报告中给出的 EXE 哈希。

| 项目 | [Release，opt-level = "s"](evidence/phase2/release.json) | [Speed，opt-level = 3](evidence/phase2/speed.json) |
|---|---:|---:|
| EXE 体积 | 400.5 KiB | 445.5 KiB |
| 窗口检查 | 38 项通过 | 31 项通过 |
| 初次枚举 4,097 个文件时的可见项 / 图标请求 | 12 / 12 | 12 / 12 |
| 压力滚动并缩放后的缓存条目数 | 128 | 128 |
| 静置时间 | 30.001 秒 | 30.003 秒 |
| 新增扫描 / 图标请求 / 绘制 / 提交 | 0 / 0 / 0 / 0 | 0 / 0 / 0 / 0 |
| 进程 CPU 时间增量 | 0 ms | 0 ms |
| 结束时 Working Set | 45.62 MiB | 46.22 MiB |
| 结束时 Private Bytes | 49.05 MiB | 50.75 MiB |

- 两版分别测试了 8 个独立窗口。Release 额外检查了真实 IFileOpenDialog 对中文路径的确认和取消。测试程序向本进程窗口发送鼠标消息，并以唯一测试 EXE 写出的新标记文件验证 Shell 确实启动了它。没有打开用户文件。排序未重新枚举，手动刷新能看到新增文件。临时空目录的列表权限被拒绝时，程序显示无权限，测试脚本随后恢复原 ACL。
- 大目录由本轮测试独立创建，4,097 个文件使用不同扩展名以增加缓存压力。第 160 个已接收图标到达时，像素缓存为 128 项。快速滚动到[最后一项](evidence/phase2/last.png)，缩放后仍选中并显示该项。整轮只扫描一次。报告中的 Requested 统计提交给后台的键数，Decoded 表示 UI 收到的成功解码数，不计被丢弃批次中的解码。每项测试只代表当次取样。
- [普通启动与资源采样](evidence/phase2/normal.json) 使用分发版、一个绑定到 7 个 Rust 源文件的卡片，不启用诊断。静置 30.002 秒后，Working Set 为 32.19 MiB，Private Working Set 为 8.32 MiB，Private Bytes 与进程 PrivateUsage（Commit）均为 17.55 MiB。后两者不能相加。进程有 18 个线程、246 个 HANDLE、44 个 GDI 对象、7 个 USER 对象。进程 CPU 时间增量为 0 ms，结束时 GPU 引擎计数器采样为 0。CPU 时间增量受计量精度限制，单个 GPU 样本无法证明整段无 GPU 工作。
- **内存预算尚未达成。** 普通单卡片样本也超过工作集预算上限 30 MiB，本阶段未测试 3～5 个卡片。没有强制清理工作集。分发保留体积较小的 Release，单轮对照不足以判定运行速度的差别。
- 普通启动检查第一次仅报告汇总失败，未保留具体失败项。改进失败输出后，[连续六次重测](evidence/phase2/launches.json)及上述资源采样均通过，包括保持前台、位于桌面上方、普通窗口下方、未置顶、诊断关闭和正常退出。初次失败原因未确定。
- [Phase 1 回归](evidence/phase2/renderer-regression.json) 通过 27 项检查。Phase 2 未实测物理双击、鼠标驱动路由、Win+D、Windows 10 或混合 DPI。系统若未向非活动窗口发送滚轮消息，可以用滚动条。未重启当前 Explorer。相关限制见 [Phase 0](README.md)。

仅接受盘符开头的普通本地绝对目录。隐藏、系统及元数据不可用的条目不显示。拒绝 UNC 路径、映射网络盘和检测到的目录重解析点。对带离线、召回或重解析标记的项目只按类型取图标，双击不主动下载。此策略可能限制本地 OneDrive 文件夹和联接点。目录检查无法排除校验后路径发生变化，也不能约束用户主动打开的快捷方式、文件关联程序或系统扩展。

## 构建与复测

在此文件所在的 Cargo 包目录中运行，需 MSVC 和 Windows SDK。仓库根目录的 `.cargo/config.toml` 配置静态 CRT，压缩包也包含该配置。Cargo 依赖已缓存时可添加 `--offline`。

```powershell
cargo fmt --check
cargo check --locked
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
cargo build --release --locked
cargo build --profile speed --bin DesktopTiles --locked
pwsh -NoProfile -File tests/portal.ps1 -Picker -Seconds 30
pwsh -NoProfile -File tests/portal.ps1 -Profile speed -Seconds 30
pwsh -NoProfile -File tests/render-smoke.ps1 -Portal -Exe .\target\release\DesktopTiles.exe -Seconds 30
pwsh -NoProfile -File tests/render.ps1 -Seconds 2
```

本轮格式、检查、严格 Clippy、14 项 Rust 测试和上述两种构建均通过。历史验证程序可用 `--no-default-features --bin DesktopHostProbe` 或 `--no-default-features --features renderer --bin DesktopRenderProbe` 单独编译。

[测试脚本](tests/portal.ps1) 在 `target/portal-*/` 下创建独立的文件夹、测试 EXE 和测量记录。权限测试需要支持 Windows ACL 的本地文件系统。`-Picker` 会显示并操作本次启动的程序拥有的选择器。测试时请避免操作该窗口。脚本用 PowerShell 7、系统绘图库和 C# 辅助测量，这些工具不随 EXE 运行。
