# DesktopTiles · Phase 10 · Windows x64

DesktopTiles 在桌面上显示多个本地文件夹。每张卡片只显示一层目录。窗口按桌面事件调整层级，默认不置顶，不在后台维持固定帧率。应用使用 Rust、Win32、Direct2D、DirectWrite、WIC 和 Windows Shell，在本地运行。

**首次试用请退出旧版，或将新版解压到可写目录并显式启用便携模式。** 根目录的早期预览版使用相同的默认配置位置。升级前复制已有的 `config.json` 和备份，以便回退。旧预览版无法读取新版的 v2 布局。

## 启动

解压后只需 `DesktopTiles.exe`。双击默认使用 `%LOCALAPPDATA%\DesktopTiles\config.json`。也可在 EXE 所在目录的 PowerShell 中任选一条命令。

```powershell
.\DesktopTiles.exe --portable
.\DesktopTiles.exe "$env:USERPROFILE\Documents" "$env:USERPROFILE\Downloads"
```

第一条在 EXE 旁保存布局，需要目录可写。第二条将指定的本地绝对路径作为临时卡片，不改常用布局。传入的路径应实际存在且不经过目录联接或云占位符。同一会话内再次启动会显示已有卡片。退出后再切换模式。

![实际渲染的卡片](evidence/phase10/grid.png)

1. 进入桌面，点击“选择文件夹”。左上角文件夹切换绑定，右下角加号新建卡片。拖动标题栏移动，拖动边角调整大小。箭头折叠或展开。
2. 底部按钮依次用于保存并退出、切换视图、锁定位置与尺寸、修改标题和新建。标题留空会恢复目录名。右上角 × 关闭当前卡片，不删除文件。关闭最后一张也会退出，保留最后一次布局。
3. 单击选择，双击用系统关联程序打开，滚轮翻页。标题栏排序按钮在名称、修改时间和大小之间切换。放大镜可搜索、选择配色和开启吸附。输入 `计划 ext:pdf,txt -草稿` 查找名称含“计划”且不含“草稿”的 PDF 或 TXT 文件。[更多示例](SEARCH.md)。
4. 右键托盘图标可新建、显示、隐藏、锁定或排列卡片，选择主题和登录启动。默认不设置登录启动。移动便携 EXE 前请先关闭已开启的登录启动。
5. 右键文件打开系统菜单。右键文件区空白处或左上角文件夹可粘贴。**拖放、剪切、粘贴、重命名和回收会实际改变文件。** 同卷拖动可能移动源文件，松手前确认复制、移动或快捷方式反馈。若系统提示无法回收，请取消。优先用测试文件试用。[文件交互说明](TRANSFER.md)。

## 配置和故障处理

- 配置按 450 ms 合并写入，保留上一份有效内容为 `config.json.bak`。损坏配置会隔离并尝试恢复。配置、备份和隔离文件包含本地路径、搜索词和显示器标识，分享时仅复制 EXE。[配置格式](CONFIG.md)。
- 磁盘离线或权限不足时，恢复访问后可点刷新或重新选择目录。仅枚举本地目录，跳过隐藏和系统项。目录联接、网络路径和需要召回的文件受到限制。实时监听名额最多 31 个不同目录，超出后需要手动刷新或重新绑定。
- 显示器移除时会临时将卡片放到可见工作区。托盘“显示全部卡片”可用于找回卡片。屏幕布局恢复细节见[多显示器说明](DISPLAYS.md)。
- 卸载时先关闭登录启动，再保存并退出。可移走 EXE 和单独保管配置。无需删除任何绑定目录。

## 构建

在 Windows x64 上安装 Rust stable MSVC、Visual Studio C++ Build Tools 和 Windows SDK。Windows 应用本身无需 Rust、PowerShell 或独立服务。首次构建需要获取 Cargo.lock 中的依赖，已有缓存后可加 `--offline`。使用仓库或源码包根目录，保留 `.cargo/config.toml`，它启用 MSVC 静态 CRT。

```powershell
rustup target add x86_64-pc-windows-msvc
Set-Location desktop-host
cargo fmt --check
cargo check --locked
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked -- --test-threads=1
cargo build --release --locked --target x86_64-pc-windows-msvc --bin DesktopTiles
Get-FileHash .\target\x86_64-pc-windows-msvc\release\DesktopTiles.exe -Algorithm SHA256
```

使用 x64 MSVC 默认宿主时，省略 `--target` 的输出为 `desktop-host\target\release\DesktopTiles.exe`，测试脚本默认从这里读取。不要在仓库根目录直接调用无参数的 `cargo run`，该入口仍对应早期预览版。构建脚本没有签名步骤。发行文件的校验值只对应本次实际构建，复编时 MSVC 时间戳和调试标识可能改变。

## 支持范围

本包在 Windows 11 x64 build 26300 上验证。此系统上卡片跨虚拟桌面可见，请勿依赖桌面切换隐藏敏感文件名。Win+D、虚拟桌面切换、自建 D3D11 无边框和 DXGI 全屏程序均已实测。Windows 10、ARM64、特定商业游戏和真实 Explorer 重启等未获得完整实机覆盖。应用使用独立顶层窗口，Shell 重排时卡片显示可能受影响。单项拖出和系统接收多项拖入可用，卡片内多选和键盘导航有限。虚拟分组、高清缩略图、文件预览、专用布局导入导出、全局快捷键和完整的 UI Automation 支持尚未提供。

[性能和兼容性报告](VALIDATION.md) 记录了样本、异常、测量口径和复测方法。三个和五个普通目录的总工作集高于 30 MiB 的预算。
