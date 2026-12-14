# DesktopTiles

Windows 原生桌面文件磁贴管理器。使用 Rust、Win32、Direct2D 和 Windows Shell，在单个常驻进程中显示多个本地目录。桌面应用离线运行。

## 快速开始

Windows x64 需要 Rust stable 的 `x86_64-pc-windows-msvc` 工具链、Visual Studio C++ Build Tools 和 Windows SDK。统一脚本使用 PowerShell 7.4 或更高版本。仅用 Cargo 构建无需 PowerShell 脚本。

```powershell
pwsh -NoProfile -File .\build.ps1 Release
.\target\release\DesktopTiles.exe
```

默认配置位于 `%LOCALAPPDATA%\DesktopTiles\config.json`。在可写目录启动 `DesktopTiles.exe --portable`，配置保存在 EXE 旁边。托盘不可用时可以右键卡片标题栏打开管理菜单。

## 构建和验证

在仓库根目录执行 `pwsh -NoProfile -File .\build.ps1 <任务>`。省略任务时构建 Release。脚本使用 Cargo.lock，任一命令失败都会终止并返回非零退出码。首次构建需要本地已有依赖或允许 Cargo 下载依赖，缓存齐全后可加 `-Offline`。

| 任务 | 操作或产物 |
|---|---|
| `Check` | 检查格式、所有目标和 Clippy，警告视为错误 |
| `Test` | 串行运行完整 Rust 测试，包括真实文件、Shell 和独立 HKCU 测试键 |
| `Debug` | `target\debug\DesktopTiles.exe` |
| `Release` | `target\release\DesktopTiles.exe`，以体积为优先 |
| `Speed` | `target\speed\DesktopTiles.exe`，以 opt-level 3 对照测试 |
| `Verify` | 依次完成 Check、Test 和 Release |
| `Package` | 构建 Release，校验 x64 GUI、压缩包文件清单和 EXE 内容，生成 ZIP 及 SHA-256 |

直接使用 Cargo 时，在原生 x64 MSVC 环境运行以下命令。

```powershell
cargo fmt --all --check
cargo check --locked --all-targets
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked -- --test-threads=1
cargo build --locked --release --bin DesktopTiles
cargo build --locked --profile speed --bin DesktopTiles
```

`.cargo/config.toml` 为 Windows MSVC 启用静态 CRT。统一脚本固定使用根目录下的 `target`。请勿额外设置 `CARGO_BUILD_TARGET` 或 Cargo 的 `build.target`，否则 Cargo 会在输出路径中插入目标三元组。

## 打包与验收

```powershell
pwsh -NoProfile -File .\build.ps1 Verify
pwsh -NoProfile -File .\build.ps1 Package -Offline
```

发布前先确认 Verify 成功。Package 可独立生成本地测试包，不会运行测试或发布到外部。文件名中的版本来自 Cargo.toml，同版本重新打包会替换对应的两个输出文件。

- `dist\DesktopTiles-<版本>-windows-x64.zip` 只包含 `DesktopTiles.exe`。解压后运行，便携配置仍需显式指定 `--portable`。
- `dist\DesktopTiles-<版本>-windows-x64.zip.sha256` 记录压缩包 SHA-256。可用 `Get-FileHash` 核对。

Windows 工作流在主分支推送、拉取请求及手动触发时运行 Verify 和打包检查。它不运行会改变当前桌面的脚本。工具链采用 stable，锁文件固定依赖版本，未保证不同编译器或 SDK 的输出逐字节一致。

## 目录约定

| 路径 | 用途 |
|---|---|
| `Cargo.toml`、`Cargo.lock` | 唯一的 Cargo 包 desktop-tiles 和依赖锁文件 |
| `src/lib.rs`、`src/host.rs`、`src/renderer.rs` | 内部库 desktop_tiles，提供桌面宿主、绘制和缓存 |
| `src/portal/main.rs` | 唯一应用入口，卡片、目录、配置、Shell 和托盘模块位于同目录 |
| `tests/` | Windows 场景脚本、探针和测试样例源码 |
| `docs/` | 工程审查记录 |
| `target/` | Cargo 产物、测试临时目录和场景采样结果 |
| `dist/` | 可分发的单 EXE 压缩包与校验文件 |

`target` 和 `dist` 均由 Git 忽略。`cargo clean` 会清空默认 target，包含其中的测试报告和便携配置。如需保留，请先移出。建议把日常使用的便携版解压到构建目录之外。

## Windows 场景测试

在没有其他 DesktopTiles 实例的测试会话中运行。涉及鼠标、窗口切换和显示模式的测试应使用隔离桌面。

```powershell
pwsh -NoProfile -File .\tests\portable.ps1
pwsh -NoProfile -File .\tests\persistence.ps1
pwsh -NoProfile -File .\tests\tray.ps1
pwsh -NoProfile -File .\tests\audit.ps1 -DailyOnly -Seconds 60
```

测试键写入被拒绝会使 Test 和 Verify 失败。托盘测试的 `-ControllerOnly` 只验证控制器，无法代替图标注册检查。已在 Windows 11 x64 运行部分场景，Windows 10 仍待验证。详见[二次审查记录](docs/recheck-2026-12-14.md)。
