# Phase 8 多显示器与系统恢复

## 布局

卡片优先使用 Per-Monitor V2。窗口矩形及工作区原点使用虚拟桌面物理像素，左侧显示器可以有负坐标。宽高保留 DIP，按目标 DPI / 96 换算。[WM_DPICHANGED](https://learn.microsoft.com/en-us/windows/win32/hidpi/wm-dpichanged) 到达时立即处理建议矩形。用户结束移动或调整大小时才更新首选布局。

配置 v2 新增可缺省的 monitor.interface 和 monitor.origin。前者来自 [EnumDisplayDevicesW](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-enumdisplaydevicesw)，在本机配置中可能包含设备标识，分享配置前请脱敏。恢复时先匹配接口路径，旧配置缺少接口时按显示器名称匹配。只缩放相对工作区的偏移。显示器缺失时就近放入可用工作区，保留原位置供接回时恢复。期间用户主动移动会重新指定位置。换接口、驱动更新或复制显示模式可能影响标识匹配。

## 事件处理

隐藏控制窗口接收显示、工作区、设备、电源和任务栏重建通知。使用 [WTSRegisterSessionNotification](https://learn.microsoft.com/en-us/windows/win32/api/wtsapi32/nf-wtsapi32-wtsregistersessionnotification) 订阅当前会话，注册失败时仍可通过其他广播恢复。锁屏与挂起独立计数为两个状态，任一有效时暂停布局恢复。事件合并到 400 ms 单次定时器，恢复时不主动激活卡片，保留隐藏状态。没有定期枚举显示器。

## 实测范围

Windows 11 build 26300，x64 MSVC。在 desktop-host 下运行以下命令。最后一个脚本使用独立便携配置，短暂创建无边框全屏测试窗口。可选参数 -WinD 会在输入空闲且前台不是桌面时执行显示桌面并尝试还原，使用前请保存工作。

```powershell
cargo test --locked -- --test-threads=1
cargo build --release --locked --bin DesktopTiles
pwsh -NoProfile -File tests/displays.ps1 -WinD
```

[双屏记录](evidence/phase8/displays.json) 共 22 项检查。472 × 400 DIP 的真实窗口从主屏 120 DPI 移到左侧副屏 144 DPI，物理尺寸从 590 × 500 变为 708 × 600。重启后左上角恢复到 (-2440, 90)。测试通过 SetWindowPos 移动并发送结束移动消息。Win+D 后桌面位于前台，卡片仍可见且位置不变。无边框测试窗口在布局恢复后仍处于卡片上方。[IVirtualDesktopManager](https://learn.microsoft.com/en-us/windows/win32/api/shobjidl_core/nn-shobjidl_core-ivirtualdesktopmanager) 确认窗口属于当前虚拟桌面。

仅向测试进程发送模拟消息，验证了显示事件合并、越界恢复、锁屏与挂起交叠、唤醒和 TaskbarCreated 后保持隐藏。[单元测试](evidence/phase8/tests.txt) 覆盖显示器移除、重编号、缩放和工作区边界。没有实际拔插设备、更改分辨率、锁屏、睡眠或重启 Explorer。虚拟桌面实际切换、独占全屏游戏、Windows 10 仍需实机验证。复测时应检查切回原桌面后卡片可见，游戏保持前台，重新接入屏幕后恢复首选布局，托盘无重复图标。

[普通启动](evidence/phase8/normal.json)、[持久化](evidence/phase8/persistence.json)、[多卡片](evidence/phase8/multi.json)、[目录映射](evidence/phase8/portal.json)、[托盘](evidence/phase8/tray.json) 均使用相同 Release 文件。Release 815104 字节，speed 987136 字节，仅比较文件大小。
