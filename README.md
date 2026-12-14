# DesktopTiles

Windows 原生桌面文件磁贴管理器。当前工程仅生成 DesktopTiles.exe，使用 Rust、Win32、Direct2D 与 Windows Shell。

## 构建

在安装了 Visual Studio C++ Build Tools 和 Windows SDK 的 Windows x64 环境中，从仓库根目录运行。

```powershell
cargo build --release --locked
cargo test --locked -- --test-threads=1
```

运行 `target\release\DesktopTiles.exe`。默认布局存放在 `%LOCALAPPDATA%\DesktopTiles\config.json`，使用 `--portable` 可改为 EXE 同目录。

`src/portal` 包含应用入口及文件交互逻辑，`src/lib.rs` 提供桌面宿主与绘图模块。Windows 集成测试源码位于 `tests`。涉及前台切换的测试应在隔离会话中运行。

当前实测平台为 Windows 11 x64。Windows 10 尚未验证。
