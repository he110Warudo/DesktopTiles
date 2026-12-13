# DesktopTiles · Phase 7 托盘和设置

双击 DesktopTiles.exe 后，在 Windows 通知区域寻找蓝绿色的四格图标。Windows 可能将它收在隐藏图标菜单中。旧预览版与本版共用默认配置，请避免同时使用。独立试用可在可写目录用 `DesktopTiles.exe --portable`。

- 左键点击托盘图标显示全部卡片。右键菜单可以新建、显示、隐藏、锁定或解锁全部卡片、打开设置、保存并退出。新建卡片会一并显示其他卡片。隐藏仅在本次运行有效。关闭最后一张卡片仍会退出。
- 设置可选择跟随系统、浅色或深色主题。保存后应用于全部卡片。布局与配置规则见 [配置说明](CONFIG.md)。
- 登录启动默认关闭。仅在明确切换复选框并保存后，才会修改当前用户 Run 键中的 DesktopTiles 值。程序不会单凭 JSON 启用它。便携模式保留 --portable，移动 EXE 前请先取消登录启动。若同名值指向其他程序路径，或处于诊断模式，复选框禁用。任务管理器中的启动禁用状态与系统策略也可能影响实际登录启动。
- 同一 Windows 登录会话只保留一个本版进程。重复启动请求现有实例显示卡片，不传递第二次的目录参数。旧预览版使用不同的互斥量。

## 实现

[托盘控制器](src/portal/tray.rs) 在 UI 线程使用独立隐藏顶层窗口接收 TaskbarCreated。通过 [Shell_NotifyIconW](https://learn.microsoft.com/en-us/windows/win32/shell/notification-area) 注册自绘的 16 像素图标，优先使用版本 4 的通知格式。注册失败后最多追加 4 次延迟重试，正常空闲时无定时刷新。销毁时先删除通知图标，再释放图标和窗口。未新增依赖。

[设置窗口](src/portal/settings.rs) 使用 Win32 对话框与标准控件。启动命令以带引号的 EXE 完整路径写入当前用户的 [Run 键](https://learn.microsoft.com/en-us/windows/win32/setupapi/run-and-runonce-registry-keys)，超过长度限制时不新增。程序不修改其他路径的同名值。

## Windows 11 x64 build 26300 验证

从待提交内容独立构建。格式、编译、严格 Clippy 通过。Release 787.5 KiB，Speed 952 KiB。

- [35 项 Rust 测试](evidence/phase7/tests.txt) 串行通过。启动项测试使用唯一的临时非启动注册表键，验证启用、路径保护、关闭，随后清理。未写真实登录启动项，未注销或重启。
- [25 项托盘检查](evidence/phase7/tray.json) 通过。[测试脚本](tests/tray.ps1) 通过 Shell 查询真实图标矩形，投递托盘回调打开原生菜单，通过诊断命令走相同处理函数，操作设置对话框并检查每张卡片、持久化及重复启动。删除测试实例图标后仅向测试窗口发送 TaskbarCreated，再次查询图标矩形成功。没有终止 Explorer，未验证真实重启时序。
- [配置 13 项](evidence/phase7/persistence.json)、[多卡片 35 项](evidence/phase7/multi.json)、[目录 50 项](evidence/phase7/portal.json) 和 [普通启动 8 项](evidence/phase7/normal.json) 通过。普通运行单卡片 10 秒 CPU 时间增量 0 ms，工作集 38.87 MiB，仍高于 30 MiB 预算。
- 本次鼠标拖放回归在按下鼠标前的安全检查中止。完整拖放未复验。隔离 Shell 对象的复制、移动与创建链接测试通过。Windows 10、实际登录和第三方 Shell 环境仍待实测。

使用 MSVC x64 和 PowerShell 7，测试前退出本阶段实例。交互脚本会操作自己的测试窗口。

```powershell
cargo fmt --check
cargo check --locked
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked -- --test-threads=1
cargo build --release --locked
cargo build --profile speed --bin DesktopTiles --locked
pwsh -NoProfile -File tests/tray.ps1
pwsh -NoProfile -File tests/persistence.ps1
pwsh -NoProfile -File tests/multi.ps1 -Seconds 2
pwsh -NoProfile -File tests/portal.ps1 -Seconds 2
pwsh -NoProfile -File tests/render-smoke.ps1 -Portal -Exe ./target/release/DesktopTiles.exe -Seconds 10
```
