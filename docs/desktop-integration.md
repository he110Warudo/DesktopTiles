# Windows 桌面集成

每张卡片都是独立的 WS_POPUP，扩展样式为 WS_EX_TOOLWINDOW 和 WS_EX_LAYERED。没有 WS_EX_TOPMOST。显示时使用 SW_SHOWNOACTIVATE，调整层级时使用 SWP_NOACTIVATE。用户点击可以获得真实键盘焦点，支持导航、快捷键和系统对话框。只有短暂的名称提示使用不激活的工具提示窗口。当前未为自绘文件条目提供完整的 UI Automation 语义树。

## 两种策略

退出程序后可修改配置的 `settings.desktopMode`。

- `auto` 为默认值。先获取 GetShellWindow，再借助 EnumWindows 查找含 SHELLDLL_DefView 的可见 Progman 或 WorkerW，尝试把自己的窗口插在该宿主之前。窗口类名仅作启发式信息。无法找到合适的前序窗口或插入失败时回退到 HWND_BOTTOM。
- `bottom` 直接发送到 HWND_BOTTOM，跳过窗口类名探测。此策略可能被桌面宿主遮住。发生这种情况可从托盘退出，改回 auto 后启动。

代码集中在 `src/desktop.rs`。只调整本进程 HWND，不调用跨进程 SetParent，不向 Explorer 注入、不发私有窗口消息。参见 [SetWindowPos 的插入和激活语义](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-setwindowpos)。

创建、显示、激活状态切换、显示器变化、桌面取得前台和 Shell 重建时重新检查层级。进程外前台事件回调只在桌面类取得前台时发出通知，不持续调整普通窗口。TaskbarCreated 触发托盘重新注册，失败时延后重试一次。WM_WTSSESSION_CHANGE、WM_POWERBROADCAST 和卷变化消息触发按需恢复。Win+D 可能使用不同的 Shell 机制，系统管理的隐藏或最小化状态不一定能自动恢复。托盘“显示全部卡片”是手动恢复入口。

## 布局与绘制

优先启用 Per-Monitor v2，失败时尝试 Per-Monitor v1。按显示设备名匹配工作区，缺失时选最近的显示器，将窗口限制在工作区内。位置保存虚拟屏幕坐标，尺寸在目标 DPI 下重新计算。折叠时保留展开高度。设备名可能因扩展坞或显卡配置变化而改变。

Direct2D 软件 HWND 目标配合 SetLayeredWindowAttributes 的统一 alpha 与圆角窗口区域。透明度会同时影响文本和图标。没有实时模糊或动画线程。PrintWindow 截图用于确认内容、字体、图标和布局，不能证明 DWM 混合效果或外部应用遮挡行为。
