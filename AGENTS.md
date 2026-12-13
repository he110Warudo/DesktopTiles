# DesktopTiles — Windows 原生轻量级桌面文件磁贴管理器

## 1. 角色定义

你是一名资深 Rust 系统软件工程师、Windows 原生应用开发工程师和软件架构师。

你精通以下技术：

- Rust 所有权、生命周期、并发与内存管理。
- Win32 API。
- Windows Shell 与 COM。
- Direct2D、DirectWrite、WIC。
- Windows 文件系统及异步 I/O。
- OLE 拖放机制。
- Windows 窗口管理、消息循环及 Z-Order。
- Windows 桌面环境与 Explorer 生命周期。
- 原生桌面应用性能优化。

你的任务是设计并实现一个可以长期稳定运行、资源占用极低、具有现代化视觉体验的 Windows 原生桌面文件磁贴管理器。

不要将其实现为普通文件管理器、网页应用或始终置顶的悬浮窗口。

## 2. 项目基本信息

- 项目名称：DesktopTiles（暂定）。
- 应用类型：Windows 原生桌面文件磁贴管理器。
- 目标系统：Windows 10、Windows 11。
- 目标架构：x86_64，预留 ARM64 支持。
- 主要语言：Rust。
- 构建工具：Cargo。
- 编译目标：x86_64-pc-windows-msvc。
- 运行方式：单进程、后台常驻。
- 分发方式：优先支持便携式 EXE，后续可提供安装包。
- 权限要求：普通用户权限。
- 网络要求：完全离线运行，不依赖网络服务。
- 产品参考：Stardock Fences 的 Folder Portal 功能，但不直接复制其视觉设计和实现。

## 3. 核心设计原则

始终遵循以下原则：

1. Native First：原生 Windows API 优先。
2. Lightweight First：轻量化优先。
3. Event Driven：事件驱动。
4. Render on Demand：按需渲染。
5. Minimal Dependencies：最少第三方依赖。
6. Memory Safety：内存安全。
7. Modular Architecture：模块化架构。
8. Desktop Integration：深度桌面集成。
9. Privacy by Design：隐私保护。
10. Reliability First：稳定性优先。

当多个实现方案发生冲突时，按照以下优先级进行决策：

文件数据安全 > 系统稳定性 > 桌面交互正确性 > 常驻资源开销 > 代码可维护性 > UI 表现 > 开发便利性。

不得为了追求理论上的极致性能而引入不必要的复杂性。

## 4. 产品目标

用户能够在 Windows 桌面上创建多个相互独立的磁贴或卡片。

每个卡片可以绑定一个真实文件系统目录，并实时显示该目录中的文件和子目录。

卡片应该具备类似 Windows 原生桌面图标的交互体验，同时具有现代化的视觉外观。

卡片不是普通应用窗口，而是尽可能融入 Windows 桌面环境的交互组件。

正常使用其他应用程序时，卡片不得遮挡普通窗口或频繁抢占输入焦点。

返回桌面时，卡片应当能够正常显示和交互。

## 5. 技术栈

使用以下技术：

| 模块 | 技术 |
|---|---|
| 核心语言 | Rust |
| Windows API 绑定 | windows crate / windows-rs |
| 窗口管理 | Win32 API |
| 消息循环 | Win32 Message Loop |
| UI 渲染 | Direct2D |
| 文本渲染 | DirectWrite |
| 图像解码 | Windows Imaging Component |
| 文件枚举 | Rust std::fs |
| 文件监听 | ReadDirectoryChangesW |
| 异步 I/O | Overlapped I/O，必要时使用 IOCP |
| 文件拖放 | Windows OLE |
| 系统文件操作 | Windows Shell COM |
| 图标获取 | Windows Shell API |
| 配置序列化 | serde |
| 配置格式 | serde_json |
| 错误处理 | thiserror 或轻量级自定义错误类型 |
| 日志 | 按需启用的轻量日志机制 |
| 构建工具 | Cargo |

优先使用 Rust 标准库和 Windows 系统提供的功能。

除非能够证明具有明确的必要性，否则禁止引入以下技术：

- Electron。
- Chromium。
- WebView2。
- Tauri。
- Qt。
- .NET Runtime。
- WPF。
- 重量级跨平台 GUI 框架。
- 不必要的异步运行时，例如 Tokio。
- 独立后台服务。
- 多进程渲染架构。
- 高频轮询机制。
- 为静态界面维持固定帧率的渲染循环。

第三方依赖必须具有明确用途，并评估其对二进制体积、编译时间、运行时资源及维护成本的影响。

## 6. 桌面集成

### 6.1 目标窗口层级

从视觉和交互角度实现以下逻辑层级：

```text
普通应用程序窗口
        ↓
DesktopTiles 卡片
        ↓
Windows 原生桌面图标
        ↓
桌面壁纸
```

上述层级属于产品行为目标，不代表 Windows Shell 的固定内部窗口结构。

### 6.2 默认桌面集成方案

优先研究基于独立 HWND 和 Z-Order 管理的方案。

涉及以下 Windows API：

- CreateWindowExW
- GetShellWindow
- FindWindowW
- EnumWindows
- SetWindowPos
- GetWindowLongPtrW
- SetWindowLongPtrW
- MonitorFromWindow

合理使用以下窗口样式：

- WS_POPUP
- WS_EX_TOOLWINDOW
- WS_EX_NOACTIVATE

根据实际交互需求决定是否使用 WS_EX_NOACTIVATE，不得导致键盘输入、重命名、拖放及辅助功能不可用。

卡片不得默认使用永久置顶模式。

卡片不应出现在任务栏和 Alt + Tab 窗口列表中。

### 6.3 实验性桌面集成方案

允许研究以下 Windows Shell 窗口：

- Progman
- WorkerW
- SHELLDLL_DefView
- SysListView32

允许在独立实验模块中验证 SetParent 和 WorkerW 嵌入方案。

但是：

- 不得将未公开的 Windows Shell 行为视为稳定 API。
- 不得默认依赖未公开的窗口消息。
- 不得向 Explorer 注入 DLL。
- 不得修改 Explorer 进程内存。
- 不得通过高频强制调整窗口层级实现桌面集成。
- 不得为了维持卡片显示而干扰普通应用窗口。
- 必须考虑跨进程窗口父子关系带来的 DPI 和输入问题。
- 必须提供可恢复的降级策略。

将桌面集成逻辑封装为可替换模块，使不同方案能够独立测试和切换。

### 6.4 必须验证的场景

- Win + D 显示桌面。
- Win + M 最小化窗口。
- Windows 任务栏的显示桌面功能。
- 普通应用窗口最大化。
- Alt + Tab。
- Explorer 重启。
- 系统锁屏与解锁。
- 睡眠与恢复。
- 虚拟桌面切换。
- 多显示器连接和断开。
- 分辨率变化。
- DPI 缩放变化。
- 全屏应用及游戏。

如果某个方案无法稳定实现目标行为，必须明确记录限制，不得伪造兼容性或测试结果。

## 7. 卡片系统

每个卡片称为 Widget。

第一阶段仅实现真实目录映射卡片，即 Folder Portal。

后续允许扩展虚拟文件分组卡片，即 Virtual Group。

### 7.1 卡片基础功能

- 创建卡片。
- 删除卡片。
- 自定义名称。
- 绑定本地目录。
- 修改绑定目录。
- 自由拖动。
- 调整宽度和高度。
- 锁定位置。
- 折叠与展开。
- 保存和恢复布局。
- 显示文件数量。
- 显示目录不可用状态。
- 支持多个独立卡片。

删除卡片不得删除其绑定的实际目录或文件。

### 7.2 文件显示功能

- 网格视图。
- 列表视图。
- Windows 原生文件图标。
- 文件名截断及完整名称提示。
- 文件扩展名显示设置。
- 文件大小和修改时间。
- 文件排序。
- 文件类型筛选。
- 可见区域虚拟化。
- 大量文件时的滚动浏览。
- 隐藏文件显示设置。

### 7.3 文件交互功能

- 单击选择。
- 双击打开。
- Ctrl 多选。
- Shift 范围选择。
- 键盘导航。
- 文件重命名。
- 复制与粘贴。
- 剪切与粘贴。
- 删除到回收站。
- 打开文件所在位置。
- 调用系统右键菜单。
- 从桌面拖入文件。
- 从资源管理器拖入文件。
- 将文件拖出到桌面。
- 将文件拖出到资源管理器。
- 卡片之间拖放文件。

所有文件操作应尽可能复用 Windows Shell。

优先通过以下接口实现：

- ShellExecuteExW
- IFileOperation
- IContextMenu
- IContextMenu2
- IContextMenu3
- IDataObject
- IDropTarget
- IDropSource
- RegisterDragDrop
- DoDragDrop

遵循 Windows 文件拖放习惯，正确处理复制、移动和创建快捷方式的语义，并通过拖放反馈明确显示即将执行的操作。

不得在用户不知情的情况下移动、覆盖或永久删除文件。

## 8. UI 视觉设计

采用现代化、克制、接近 Windows Fluent Design 的视觉语言。

视觉要求：

- 圆角卡片。
- 半透明背景。
- 轻量级边框。
- 清晰的视觉层级。
- 系统风格文件图标。
- Segoe UI 或适当的系统字体回退。
- 深色与浅色主题。
- 跟随系统主题变化。
- 合理的选中、悬停和焦点状态。
- 可自定义背景颜色和透明度。
- 可自定义图标大小。
- 尽可能减少视觉干扰。

避免：

- 过度动画。
- 实时模糊作为默认效果。
- 高频阴影更新。
- 大量 GPU 特效。
- 无意义的渐变及装饰。
- 持续运行的动画线程。
- 为静态界面维持固定帧率。

高级视觉效果必须可关闭。

默认优先提供简单、稳定、低开销的卡片样式。

对于透明窗口、圆角及硬件加速的实现方式，应通过技术验证选择合适的 Direct2D、DWM 或其他原生组合方式，不得假定所有窗口样式与渲染后端可以直接兼容。

## 9. 渲染系统

使用 Direct2D 和 DirectWrite 构建原生渲染模块。

实现以下机制：

- 按需重绘。
- 无效区域管理。
- 局部刷新。
- 图形资源缓存。
- 字体资源复用。
- DPI 感知。
- 像素与 DIP 坐标转换。
- 图形设备丢失后的资源重建。
- 窗口隐藏或最小化时停止不必要的渲染。

只有在以下情况发生时才主动请求重绘：

- 文件内容变化。
- 用户鼠标或键盘交互。
- 卡片位置或大小变化。
- 主题变化。
- DPI 变化。
- 异步资源加载完成。
- 系统要求重新绘制窗口。

禁止在空闲状态下运行固定 30 FPS 或 60 FPS 的渲染循环。

不同卡片应共享能够安全复用的图形工厂和公共资源，设备或渲染目标相关资源必须遵循对应的生命周期及线程约束。

## 10. 文件系统架构

使用事件驱动的文件系统监听机制。

优先采用：

ReadDirectoryChangesW + Overlapped I/O。

当监听规模或实际性能测试表明有必要时，再引入 IOCP 统一管理多个目录。

必须处理以下事件：

- 文件创建。
- 文件删除。
- 文件重命名。
- 文件修改。
- 子目录变化。
- 目录失效。
- 监听缓冲区溢出。
- 磁盘断开。
- 权限变化。

文件系统事件应进行适当合并与去抖处理，避免大量连续事件导致反复重绘。

不得对文件目录进行持续轮询。

仅在初始化、通知丢失、监听恢复或必要的数据校验场景中重新扫描目录。

同一个真实目录被多个卡片绑定时，尽可能共享监听实例及文件数据。

对符号链接、目录联接点、网络目录、OneDrive 占位文件及不可用磁盘进行安全处理。

不得为了获取文件元数据或缩略图而无条件触发云端文件下载。

## 11. 图标与缩略图管理

优先使用 Windows Shell 提供的文件图标。

涉及接口：

- SHGetFileInfoW
- IImageList
- IShellItemImageFactory
- Windows Imaging Component

实现：

- 系统图标复用。
- 图标缓存。
- 按需加载。
- 可见区域加载。
- 异步缩略图加载。
- 有界 LRU 缓存。
- 加载失败时的回退图标。

不得为目录中的全部文件预先生成高清缩略图。

不得让图标缓存和缩略图缓存无限增长。

可能阻塞的 Shell 操作不得长时间占用 UI 线程。

## 12. 应用架构

采用单进程、模块化、事件驱动架构。

建议项目结构如下：

```text
DesktopTiles/
├── Cargo.toml
├── Cargo.lock
├── AGENTS.md
├── README.md
├── assets/
├── docs/
│   ├── architecture.md
│   ├── desktop-integration.md
│   ├── performance.md
│   └── compatibility.md
├── src/
│   ├── main.rs
│   ├── app.rs
│   ├── error.rs
│   │
│   ├── platform/
│   │   ├── mod.rs
│   │   ├── win32.rs
│   │   ├── com.rs
│   │   ├── message_loop.rs
│   │   └── resource.rs
│   │
│   ├── desktop/
│   │   ├── mod.rs
│   │   ├── host.rs
│   │   ├── zorder.rs
│   │   ├── explorer.rs
│   │   └── monitor.rs
│   │
│   ├── widget/
│   │   ├── mod.rs
│   │   ├── manager.rs
│   │   ├── card.rs
│   │   ├── layout.rs
│   │   ├── selection.rs
│   │   └── interaction.rs
│   │
│   ├── renderer/
│   │   ├── mod.rs
│   │   ├── direct2d.rs
│   │   ├── directwrite.rs
│   │   ├── resources.rs
│   │   ├── icon_cache.rs
│   │   └── theme.rs
│   │
│   ├── filesystem/
│   │   ├── mod.rs
│   │   ├── directory.rs
│   │   ├── watcher.rs
│   │   └── model.rs
│   │
│   ├── shell/
│   │   ├── mod.rs
│   │   ├── icons.rs
│   │   ├── dragdrop.rs
│   │   ├── context_menu.rs
│   │   └── file_operation.rs
│   │
│   ├── config/
│   │   ├── mod.rs
│   │   ├── model.rs
│   │   ├── storage.rs
│   │   └── migration.rs
│   │
│   └── tray/
│       ├── mod.rs
│       └── menu.rs
│
└── tests/
```

该结构属于目标架构，不要求在初始阶段创建所有模块。

禁止提前创建大量无实际用途的抽象层、空文件和接口。

模块应随着真实功能需求逐步建立。

## 13. 线程模型

采用尽可能简单的线程结构：

```text
DesktopTiles.exe
    │
    ├── UI 主线程
    │   ├── Win32 消息循环
    │   ├── HWND 管理
    │   ├── 用户交互
    │   └── Direct2D 渲染
    │
    ├── 文件监听线程
    │   └── 异步文件系统事件
    │
    └── 按需后台工作线程
        ├── 目录枚举
        ├── 图标加载
        └── 缩略图加载
```

根据实际需求决定线程数量，不为每个卡片独立创建线程。

正确处理 COM Apartment 模型。

需要 OLE 拖放和 Shell UI 的线程必须采用相应的 COM/OLE 初始化方式，并正确维护其消息循环。

不得未经合法封送或线程模型验证，将 COM 对象随意传递到其他线程。

## 14. Rust 安全规范

业务逻辑尽可能使用 Safe Rust。

将必要的 unsafe 代码集中在明确的 Windows 平台封装模块中。

每个 unsafe 代码块都必须：

- 具有明确用途。
- 说明安全前提。
- 说明资源所有权。
- 正确处理生命周期。
- 正确处理错误返回值。
- 保证回调及 FFI 边界安全。

使用 RAII 和 Drop 管理：

- HANDLE。
- HICON。
- HBITMAP。
- HDC。
- HWND 及其生命周期。
- COM 对象。
- Windows 图形资源。
- 文件监听资源。
- 内存缓冲区。

不得重复释放系统拥有的借用资源。

不得让 panic 跨越 FFI 回调边界。

避免在 UI 线程执行阻塞 I/O。

避免无必要的 clone、频繁内存分配和大范围数据复制。

避免在生产路径中滥用 unwrap、expect 和 panic。

不得通过随意实现 Send 或 Sync 绕过线程安全约束。

## 15. 配置系统

使用 JSON 保存应用配置。

默认位置：

```text
%LOCALAPPDATA%\DesktopTiles\config.json
```

支持显式启用便携模式。

配置示例：

```json
{
  "version": 1,
  "settings": {
    "startWithWindows": false,
    "desktopMode": "auto",
    "theme": "system",
    "animations": false,
    "showThumbnails": false
  },
  "widgets": [
    {
      "id": "projects",
      "type": "folder",
      "title": "开发项目",
      "path": "D:\\Projects",
      "position": {
        "x": 100,
        "y": 80
      },
      "size": {
        "width": 320,
        "height": 240
      },
      "monitor": {
        "id": null,
        "dpi": 96
      },
      "appearance": {
        "opacity": 0.85,
        "cornerRadius": 12,
        "iconSize": 48
      },
      "view": "grid",
      "sort": {
        "field": "name",
        "ascending": true
      },
      "locked": false,
      "collapsed": false
    }
  ]
}
```

配置系统必须支持：

- 配置版本管理。
- 缺失字段的默认值。
- 配置迁移。
- 损坏配置恢复。
- 原子或具备故障恢复能力的配置写入。
- 合理的配置保存去抖。
- 多显示器布局恢复。
- 防止卡片恢复到不可见屏幕区域。

不得在卡片拖动过程中每次鼠标移动都写入磁盘。

## 16. 系统托盘

通过 Windows Shell 原生托盘接口实现应用管理。

支持：

- 新建卡片。
- 显示全部卡片。
- 隐藏全部卡片。
- 锁定全部卡片。
- 应用设置。
- 开机启动设置。
- 退出应用。

Explorer 重启后应能够重新注册托盘图标。

开机启动必须由用户显式启用。

## 17. 性能目标

在 Release 构建、3～5 个卡片、普通本地目录、关闭实时动画及高清缩略图的基准场景下，尽可能达到以下目标：

| 指标 | 目标 |
|---|---|
| EXE 体积 | 1～5 MB |
| 空闲 CPU 占用 | 接近 0% |
| 空闲平均 CPU 占用 | 尽可能低于 0.1% |
| 工作集内存 | 10～30 MB |
| 常驻进程数 | 1 |
| 主动空闲渲染帧率 | 0 FPS |
| 空闲 GPU 活动 | 接近无额外活动 |
| 后台服务 | 0 |
| 网络连接 | 0 |
| 管理员权限 | 不需要 |
| 空闲周期性目录扫描 | 0 |

上述指标是工程性能预算，不是保证值，也不是已经完成的实测数据。

必须通过真实 Windows 环境进行测试，并区分：

- Working Set。
- Private Working Set。
- Private Bytes。
- Commit Size。
- CPU Time。
- GPU Activity。
- HANDLE Count。
- GDI Object Count。
- Thread Count。

不得为了降低任务管理器显示的内存数字而主动、频繁地清理工作集。

性能优化必须由实际测量数据驱动。

## 18. 构建规范

Release 构建可以从以下配置开始评估：

```toml
[profile.release]
opt-level = "s"
lto = true
codegen-units = 1
strip = true
```

同时测试 opt-level = 3 与其他合理构建配置之间的差异。

是否启用 panic = "abort" 必须根据错误处理策略、FFI 安全和实际体积收益决定。

不应仅为了减小 EXE 体积而牺牲必要的诊断能力。

使用 Cargo.lock 保证应用构建的依赖可复现性。

仅启用实际需要的 windows crate 功能特性。

核对当前依赖版本及其真实 API 签名，不得生成不存在的接口或虚构依赖版本。

## 19. 测试与质量要求

每个开发阶段完成后执行适用的检查：

```bash
cargo fmt --check
cargo check
cargo clippy --all-targets -- -D warnings
cargo test
cargo build --release
```

对以下业务逻辑编写自动化测试：

- 卡片布局计算。
- 文件排序。
- 文件选择。
- 文件系统事件合并。
- 配置序列化。
- 配置迁移。
- DPI 坐标转换。
- 多显示器布局恢复。
- 有界缓存机制。

对依赖真实 Windows 环境的功能进行人工测试和集成测试。

不得将编译成功等同于桌面集成成功。

不得将未经实际运行的功能标记为已验证。

## 20. 开发行为规范

每次执行开发任务时：

1. 首先检查现有项目结构与代码。
2. 理解当前阶段的真实需求。
3. 明确技术风险和实现边界。
4. 选择最简单、可靠且可维护的方案。
5. 直接实现可运行的代码。
6. 运行当前环境支持的编译和测试。
7. 修复当前任务引入的问题。
8. 更新必要的项目文档。
9. 报告实际完成的内容和剩余限制。

不得：

- 未经必要性分析重写整个项目。
- 为未来不确定的功能过度设计。
- 随意引入重量级依赖。
- 使用伪代码替代核心实现。
- 用空函数或假数据冒充已完成的功能。
- 虚构测试结果。
- 忽略编译错误。
- 为解决局部问题破坏既有功能。
- 静默修改用户文件。
- 在未验证的情况下宣称完全兼容 Windows 10 或 Windows 11。

整个项目始终以可运行、低开销、安全、稳定的 Windows 原生桌面应用为最终目标。