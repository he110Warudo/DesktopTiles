# DesktopTiles

**Windows x64 · Phase 10**　[使用和构建说明](desktop-host/RELEASE.md) · [性能和兼容性报告](desktop-host/VALIDATION.md)

在 Windows 桌面放置多个本地文件夹卡片，使用系统图标、实时目录监听和原生文件菜单。界面按需重绘，程序可离线运行。正式构建入口位于 `desktop-host`。下方旧版有独立入口和不同的交互方式。

![Phase 10 卡片截图](desktop-host/evidence/phase10/grid.png)

## 快速开始

1. 本地构建产物位于 `dist/phase10/DesktopTiles.exe`。从源码检出时，在仓库根目录执行 `cargo build --manifest-path desktop-host/Cargo.toml --release --locked --bin DesktopTiles`，输出为 `desktop-host/target/release/DesktopTiles.exe`。
2. 旧预览版正在运行时，请先退出旧版，或把新版放在独立可写目录中用 `.\DesktopTiles.exe --portable` 试用。默认配置在 `%LOCALAPPDATA%\DesktopTiles`，旧版无法读取升级后的布局，升级前请备份。
3. 返回桌面，点击“选择文件夹”。右下角加号新建，左上角文件夹换绑，放大镜设置搜索、配色与吸附。右键托盘图标可整理布局或保存并退出。
4. 关闭卡片保留绑定文件。拖放、粘贴、重命名和回收会更改真实文件，请核对系统操作提示。

当前实测平台为 Windows 11 x64 build 26300。三张及五张卡片的短时总工作集超过预算。完整数据、未验证场景及复测脚本见[测试报告](desktop-host/VALIDATION.md)。[历史技术记录](desktop-host/README.md) 分阶段保留。

---

## 原有开发预览版

Windows x64 的桌面文件夹卡片，当前版本 0.1.0。每张卡片显示一层真实目录，使用独立的非置顶工具窗口。程序可离线运行，不需要管理员权限。当前仍是开发预览版，已验证范围见[兼容性记录](docs/compatibility.md)。

![浅色网格实机截图](docs/grid.png) ![深色列表实机截图](docs/list.png)

## 使用

1. 双击 `DesktopTiles.exe`。首次启动选择本地文件夹。取消后程序仍在托盘，左键单击托盘图标可以重新选择。已有卡片时左键会显示全部。
2. 拖动标题移动卡片，拖动边缘缩放。双击标题或点右侧箭头折叠。左侧文件夹图标打开目录。点右上角的“…”或右击空白处，切换视图、排序、更换目录、修改名称、筛选文件、锁定位置或调整外观。
3. 右击托盘图标可新建、隐藏、显示、全部锁定、选择系统或深浅主题、启用本地图片预览、设置登录启动、刷新目录或退出。托盘使用系统默认应用图标，提示为“DesktopTiles · 文件夹卡片”。正常模式和便携模式共用一个登录会话内的单实例锁。
4. **移除卡片仅移除布局记录。** 文件区的重命名、粘贴、拖放、删除和系统菜单操作作用于磁盘。建议首次试用时选择临时目录。遇到 Windows 提示无法回收时，请取消。

| 操作 | 方式 |
|---|---|
| 选择和打开 | 单击选择，Ctrl 切换，Shift 连选，双击或 Enter 打开 |
| 导航 | 方向键、Home、End、Page Up、Page Down、滚轮，Esc 清除选择 |
| 文件操作 | F2 重命名（包含扩展名），Ctrl+A/C/X/V，Delete 确认后请求回收 |
| 系统菜单和定位 | 右击文件或按菜单键，Ctrl+O 在资源管理器中定位 |
| 拖放 | 拖到卡片即以绑定目录为目标，包括指针位于子目录图标时。Ctrl 请求复制，Shift 请求移动，Ctrl+Shift 请求创建快捷方式，最终效果由 Shell 协商 |
| 筛选与刷新 | 输入逗号分隔的扩展名，如 `pdf,docx`，清空取消筛选。子文件夹保留。F5 重新建立监听并刷新所有卡片 |

## 配置和恢复

- 默认使用 `%LOCALAPPDATA%\DesktopTiles\config.json`。显式使用 `DesktopTiles.exe --portable` 将配置放到 EXE 同目录，需要该目录可写。正常退出后再换模式或手工编辑配置。
- `config.json.bak` 保存上次有效版本。损坏的主文件会改名为 `config.json.corrupt-时间戳`，程序尝试读取备份并提示。未来版本或不支持的卡片类型会阻止加载以保护原配置。
- 登录启动默认关闭，只在点击托盘选项时写入或删除当前用户 Run 键的 DesktopTiles 值。移动 EXE 前先关闭此选项。单独编辑 JSON 不会注册开机启动。
- 只接受普通本地磁盘目录。UNC、映射网络盘、重解析目录和离线目录受限。目录不可用时可更换路径或按 F5。数量旁出现 ! 表示目录不可用或失去实时监听。当前同时最多监听 31 个不同路径，重复绑定同一路径共享监听。
- 文件系统视图不递归。图片缩略图默认关闭。显式打开文件、调用第三方 Shell 扩展或对云文件操作时，相关程序可能自行联网。应用没有网络服务和遥测。
- 调试时可在启动前将环境变量 `DESKTOPTILES_LOG` 设为一个可写的日志文件路径，建议放在绑定目录之外。默认不记录日志。

## 构建与验证

需要 Rust stable、MSVC x64 工具链和 Windows SDK。提交的 Cargo.lock 固定依赖版本。首次构建需要已缓存的 crate 或允许 Cargo 下载依赖。默认目标为本机的 x86_64-pc-windows-msvc，MSVC 目标静态链接 CRT。

```powershell
cargo fmt --check
cargo check --locked
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
cargo build --release --locked
cargo build --profile speed --locked
```

产物在 `target\release\DesktopTiles.exe`。性能对照产物在 `target\speed`。运行以下脚本需 PowerShell 7 和可交互的 Windows 会话。脚本拒绝与现有实例共用进程，在唯一的 `target\smoke-*` 下创建临时目录、便携配置、日志和窗口截图。带 CheckRename 时会短暂显示原生对话框，只对测试副本执行改名。

```powershell
pwsh -NoProfile -File tests/smoke.ps1 -Seconds 30
pwsh -NoProfile -File tests/smoke.ps1 -Profile speed -Seconds 30
pwsh -NoProfile -File tests/smoke.ps1 -CheckRename
```

更多细节见[架构](docs/architecture.md)、[桌面集成](docs/desktop-integration.md)、[性能记录](docs/performance.md)和[兼容性记录](docs/compatibility.md)。
