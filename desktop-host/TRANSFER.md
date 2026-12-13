# DesktopTiles · Phase 6 Windows Shell 文件交互

在可写目录启动 `DesktopTiles.exe --portable` 可独立试用。默认配置与旧预览版共用位置，避免两个版本同时写配置。布局、退出与迁移说明见 [Phase 5](CONFIG.md)。

## 使用

- 在两张绑定本地目录的卡片之间拖动文件。向外拖动可交给桌面或资源管理器。拖入时目标是整张卡片的绑定目录，悬停子目录不会切换目标。
- 系统根据来源和目标选择默认操作。同卷可能移动。Ctrl 请求复制，Shift 请求移动，Ctrl+Shift 请求创建快捷方式。释放前请核对系统光标反馈。
- 右键单个文件或子目录，使用系统菜单中的复制、剪切等操作。右键卡片内容空白处或左上角文件夹按钮，选择“粘贴到此文件夹”。
- 菜单末尾可定位、重命名或移到回收站。重命名要包含扩展名。遇到已存在的名称会停止，包括部分仅大小写不同的名称。回收前默认选中“否”。如果系统提示无法回收，请取消。第三方菜单扩展由扩展自行实现。
- 本阶段支持单项拖出，拖入的多项由系统接收。没有全局键盘钩子，快捷键和卡片内多选仍有限制。

## 实现与边界

[Shell 交互模块](src/portal/transfer.rs) 在 UI 线程使用 OleInitialize，保持消息循环，释放各卡片的注册后再 OleUninitialize。每个可用目录由 IShellFolder 创建原生 IDropTarget，换绑、目录失效和销毁时撤销注册。拖出通过父目录和相对子项 PIDL 获取 IDataObject。[SHDoDragDrop](https://learn.microsoft.com/en-us/windows/win32/api/shlobj_core/nf-shlobj_core-shdodragdrop) 使用 Shell 默认 IDropSource。三种接口均由系统提供实现。源端不会在返回移动结果后再次删除。

使用 IContextMenu 及 IContextMenu2/3 转发菜单消息，使用 Shell 谓词处理剪贴板。重命名和回收通过 IFileOperation 执行，检查取消状态。保留冲突界面、撤销记录及[无法回收时的系统警告](https://learn.microsoft.com/en-us/windows/win32/api/shobjidl_core/nf-shobjidl_core-ifileoperation-setoperationflags)。确认前后核对卷及文件 ID。核对不等于锁定，最后一次检查到 Shell 实际执行间仍可能有外部更改。无法可靠取得 ID 时拒绝相应操作。系统菜单、拖放、确认和第三方 Shell 扩展在 STA 内运行，缓慢的扩展可能影响响应。

## 验证

Windows 11 x64 build 26300，独立导出 Git 暂存内容构建。新增 windows 的 OLE 和 Shell Common 功能及测试用修饰键类型，无新增运行时依赖。首次配置回归发现 WM_LBUTTONDOWN 调整同组层级可能返回拒绝访问，现保留原层级并继续处理输入。

- [34 项 Rust 测试](evidence/phase6/tests.txt) 串行通过。使用真实 Shell 文件对象对隔离目录执行复制、移动、创建快捷方式及中文改名，检查文件内容、源文件去留和非空 .lnk。拒绝同名覆盖、非法名称、确认期间目标替换。
- [10 项拖放检查](evidence/phase6/transfer.json) 通过。两张卡片之间真实鼠标同卷移动，验证两侧监听刷新、原生菜单显示与取消、目录移走和重建后的注册变化及正常退出。
- [13 项配置](evidence/phase6/persistence.json)、[35 项多卡片](evidence/phase6/multi.json) 和 [50 项目录交互](evidence/phase6/portal.json) 回归通过。
- 尚未实测桌面或 Explorer 跨进程双向拖放、跨卷冲突弹窗、实际系统剪贴板与回收站、第三方扩展及 Windows 10。未重启 Explorer。自动化未写入用户剪贴板或回收站。

在 desktop-host 目录使用 MSVC 和 PowerShell 7。最后一项 [交互验证](tests/transfer.ps1) 会临时显示桌面、移动鼠标，并在测试专用目录间移动一个新建样本，运行期间请勿操作键鼠。

```powershell
cargo fmt --check
cargo check --locked
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked -- --test-threads=1
cargo build --release --locked
pwsh -NoProfile -File tests/persistence.ps1
pwsh -NoProfile -File tests/multi.ps1 -Seconds 2
pwsh -NoProfile -File tests/portal.ps1 -Seconds 2
pwsh -NoProfile -File tests/transfer.ps1
```
