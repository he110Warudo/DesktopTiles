# DesktopTiles · Phase 0 桌面集成验证

当前版本见 [Phase 10 使用和构建说明](RELEASE.md) 与[验证报告](VALIDATION.md)。历史版本见 [Phase 9 卡片搜索与布局工具](SEARCH.md)。另见 [Phase 8 多显示器与系统恢复](DISPLAYS.md)。另见 [Phase 7 托盘和设置](TRAY.md)。另见 [Phase 6 Windows Shell 文件交互](TRANSFER.md)。另见 [Phase 5 配置持久化](CONFIG.md)。多卡片版本见 [Phase 4 多卡片及布局管理](CARDS.md)。另见 [Phase 3 事件驱动目录监听](WATCHING.md)。本页保留 GDI 对照程序和实验记录。另见 [Phase 1 原生渲染](RENDERING.md) 和 [Phase 2 目录映射](PORTAL.md)。

**建议下一阶段沿用独立 HWND，按事件定位到桌面宿主上方。** Windows 11 build 26300 的实测表明，仅用 HWND_BOTTOM 时，Win+D 后卡片会落在 Progman 后面。采用桌面锚定方案后，卡片保持可见，可拖动，退出显示桌面后回到前台应用下方。这个结论限定于本次实测的系统与场景。

![GDI 验证窗口截图](evidence/anchor.png)

## 运行方式

双击 `DesktopHostProbe.exe`，返回桌面查看屏幕中上部的卡片。按住卡片拖动，右键退出。默认标签是 ANCHOR。使用 `DesktopHostProbe.exe --bottom` 启动 BOTTOM 对照组。对照组在显示桌面时可能完全不可见，可在任务管理器中按进程名结束该测试副本。

验证程序是单独的 Cargo 包，不启动原有 Folder Portal，不读写其配置、不访问文件目录、不注册托盘、不设置登录启动。运行时只直接依赖 windows 0.101.0。使用 Win32 消息泵，GDI 仅响应 WM_PAINT。测试代码与程序分开，PowerShell、C# 和 UI Automation 只用于外部测量。无需安装这些工具来运行验证 EXE。

## 桌面集成机制

- `src/host.rs` 封装 DesktopHost。独立 WS_POPUP 使用 WS_EX_TOOLWINDOW 和 WS_EX_NOACTIVATE。只调整自己窗口的层级，保持普通窗口优先。整个卡片命中为 HTCAPTION，由系统处理拖动。没有键盘操作需求的验证阶段采用不激活样式。后续引入键盘和辅助功能时需单独复核该选择。参见 [Windows 扩展窗口样式](https://learn.microsoft.com/en-us/windows/win32/winmsg/extended-window-styles)。
- ANCHOR 获取 GetShellWindow 的进程，查找同进程、可见、含 SHELLDLL_DefView 的 Progman 或 WorkerW。仅把类名作为线索，没有私有 Shell 消息、注入或对 Explorer 的写入。找不到含图标视图的宿主时尝试可见的 Shell 根窗口。
- 沿 Z 序查找桌面宿主的前一窗口。若前一窗口属于普通层，把卡片插入其后。若桌面本身正处于前台且已经是普通层首个窗口，则使用 HWND_TOP 和 SWP_NOACTIVATE。不会把置顶窗口用作插入点，也不设置 HWND_TOPMOST。参见 [SetWindowPos](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-setwindowpos)。
- 通过 [SetWinEventHook](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-setwineventhook) 的进程外前台事件捕捉进入和离开桌面。应用间普通切换不会反复重排。对显示桌面或 Shell 重建事件立即重新定位，350 ms 后合并复查一次，覆盖 Shell 异步重排。移动结束和显示设置变化也会重新定位。卡片静止时没有维持层级的轮询或渲染定时器。
- Shell 宿主失效时降级为 HWND_BOTTOM。在解析失败后有最多三次延迟重试，间隔为 250、750、2000 ms。恢复成功即取消。收到新的 [TaskbarCreated 广播](https://learn.microsoft.com/en-us/windows/win32/shell/taskbar) 或后续前台切换时重新发现宿主。窗口句柄不会跨轮次缓存。
- BOTTOM 跳过 Shell 探测，直接置底。测试中的第三种方式是同进程 SetParent 实验，放在 `src/host/tests.rs`。嵌入式子窗口随父窗口销毁，独立窗口不受影响。未对 Explorer 使用跨进程 SetParent，原因包括父子生命周期耦合、输入处理和 [DPI 上下文兼容问题](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-setparent)。

## 2026-12-13 实测

环境为 Windows 11 专业版 x64 10.0.26300，主屏 2560 × 1440，系统缩放 125%，Rust 1.97.1，x86_64-pc-windows-msvc。截图用 PrintWindow 记录自身内容，另用屏幕取色、窗口命中、前台窗口、DWM cloaking 和层级共同判断实际可见性。

| 场景 | 观察结果 | 原始证据 |
|---|---|---|
| 早期 Win+D | 两种模式均报告 Visible，但均落到桌面后面。原始实现缺少桌面处于普通层首位时的处理 | [失败基线](evidence/wind-baseline.json) |
| 右上角放置 | 修正后层级正确，测试点仍被其他应用窗口覆盖。保留普通窗口优先，改在无遮挡位置检验卡片自身 | [遮挡记录](evidence/wind-occluded.json) |
| 最终 Win+D | ANCHOR 上方没有覆盖该点的应用，中心像素符合背景色，两种命中查询均为卡片。相邻点为桌面。BOTTOM 的中心落在 Progman 上 | [显示桌面及拖动](evidence/wind-drag.json) |
| 真实拖动与恢复 | ANCHOR 左上角从 (1080,480) 到 (1142,506)，正好移动 (62,26)，拖动后前台仍是桌面。第二次 Win+D 后恢复原前台，卡片位于其下方 | [拖动前后坐标](evidence/wind-drag.json) |
| 最大化窗口与任务栏 | 普通非置顶最大化对照窗口位于两卡片上方。启动前和两张卡片启动后均有 6 个任务栏按钮，加入对照窗口变为 7，关闭后回到 6 | [任务栏对照](evidence/taskbar.json) |
| 切换器 | 用 Ctrl+Alt+Tab 固定切换器，一次获取到 17 个节点，含普通对照窗口，未检出卡片。该轮还存在任务栏标题匹配与前台恢复断言失败。复查时 UIA 有时未暴露对照窗口，不能据此认定完整通过 | [首次](evidence/switcher-initial.json)、[复查](evidence/switcher-recheck.json) |
| Shell 恢复 | 向本程序投递 TaskbarCreated 后正常响应。另在隐藏的隔离 HWND 上测试句柄失效、降级、新宿主重新锚定和 SetParent 子窗口销毁 | [测试代码](src/host/tests.rs)、[广播后状态](evidence/taskbar.json) |

早期记录来自不同哈希的验证构建，保留以便复查故障。最终 Release 的 SHA-256 为 `3989EA88E96871D0B58C05BF01BBA89E9DC39275405DD66370A7FC09FB479B43`。

### 单张卡片，空闲 30 秒

| 指标 | [Release，s](evidence/release-idle.json) | [speed，3](evidence/speed-idle.json) |
|---|---:|---:|
| EXE 字节 | 223,744 | 231,424 |
| CPU 时间增量 ms | 0 | 0 |
| Working Set 字节 | 8,290,304 | 9,072,640 |
| Private Working Set 字节 | 901,120 | 942,080 |
| Private Bytes 字节 | 1,441,792 | 1,441,792 |
| 进程 Commit 字节 | 1,441,792 | 1,441,792 |
| 句柄 / GDI / USER | 82 / 1 / 4 | 88 / 1 / 4 |
| 采样结束时线程数 | 1 | 1 |
| GPU 引擎计数器 | 未取得 | 未取得 |

两次分别只启动一个 ANCHOR 实例。CPU 增量小于本次计量精度，不代表永久零开销。私有工作集来自系统性能计数器，Private Bytes 和 Commit 分别取进程对象及 K32GetProcessMemoryInfo 的 PrivateUsage，不能相加。GPU 计数器没有返回对应 PID 的样本。实际拖动后短时采样显示额外 USER/GDI 对象和进程线程，尚未验证长期趋势。以上数字仅描述 GDI 原型。

## 未决问题与下一阶段建议

本次按要求保留了当前 Explorer 会话，没有实际终止 Explorer。隔离 HWND 测试不能覆盖多进程输入、新 Shell PID、真实广播时序或窗口管理器的所有重排行为。未确认普通 Alt+Tab 在多次切换、各系统版本和任务栏分组策略下的表现。Windows 10、其他 Windows 11 版本、多显示器、混合 DPI、虚拟桌面、睡眠和锁屏、游戏或第三方桌面程序均待验证。

建议 Phase 1 保留 ANCHOR 的独立窗口与消息接口，替换 GDI 绘制后复跑层级和鼠标测试。继续把 BOTTOM 作为保守降级，不将其视为能保证桌面可见的实现。暂不采用跨进程嵌入。

## 复现

在源码目录 `desktop-host` 中使用 MSVC 构建工具和 Windows SDK。仓库根目录的 `.cargo/config.toml` 对 MSVC 目标启用静态 CRT。Cargo.lock 固定依赖，离线构建要求已有对应缓存。

```powershell
cargo fmt --check
cargo check --locked
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
cargo build --release --locked --no-default-features --bin DesktopHostProbe
cargo build --profile speed --locked --no-default-features --bin DesktopHostProbe
pwsh -NoProfile -File tests/verify.ps1 -AnchorOnly -Seconds 30
pwsh -NoProfile -File tests/verify.ps1 -AnchorOnly -Profile speed -Seconds 30
pwsh -NoProfile -File tests/verify.ps1 -Taskbar
```

以下命令用于可交互的测试会话。第一条会发送成对 Win+D 并移动鼠标拖动探针，第二条会打开并尝试关闭系统切换器。请在测试时暂停键鼠操作，避免干扰或意外改变前台窗口。脚本不会重启 Explorer。输出在本目录 `target/probe-*/`，验证失败时保留结果并以非零状态结束。

```powershell
pwsh -NoProfile -File tests/verify.ps1 -WinD -Drag
pwsh -NoProfile -File tests/verify.ps1 -ShellLists
```
