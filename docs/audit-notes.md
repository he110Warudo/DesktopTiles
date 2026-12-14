# DesktopTiles 代码审查工作底稿（2026-12-14）

> 审查基线：git afbd499（重构：合并 desktop-host 为仓库根入口），Rust 1.97.1，windows 0.101，Windows 11 x64。
> 本文件是审计过程中的事实底稿，逐条记录已核对的代码位置、行为与判断。最终报告以此为准。
>
> **更新（同日晚间）：本文件部分条目已被后续修改覆盖，最终结论见 `docs/review-2026-12-14.md`。** 已过期条目：show_hidden/show_extensions 未生效（已实现，F-06/F-07）；右键菜单 TLS 引用泄漏（已修，F-10）；仅大小写重命名被拒（已修，F-05）；WM_QUERYENDSESSION 仅异步保存且传播错误（已修，F-01）；wndproc 遇错即退出（已修，F-02）；DPI awareness 失败即退出（已修，F-03）；监听错误后永久降级（已修，F-04）；`tests/Probe.cs` 类名 `DesktopTiles.Phase0` 过期（已改，F-11）；exe 体积 849,408 为旧构建，最终为 850,944 字节。长路径绑定失败经复测确认（报告 O-03）。

## 0. 工程事实

- 仓库根：`C:\Users\Lzh\Documents\Codex\DesktopTiles`，包名 `desktop-host` 0.1.0，edition 2024。
- 二进制：`src/portal/main.rs` -> `DesktopTiles.exe`（`#![windows_subsystem = "windows"]`，required-features portal）。
- 源码 27 个 .rs 文件，约 8300 行；依赖仅 serde/serde_json/windows 0.101（传递 windows-* 9 个）。无 tokio、无 GUI 框架、无 build.rs、无 manifest 文件。
- Release 产物 `target/release/DesktopTiles.exe` = 849,408 bytes（2026-12-14 16:00）。
- Cargo.lock 存在（version 4），`cargo build --locked` 可复现依赖解析。
- 线程：UI 主线程（OLE STA + 消息循环）、`directory-events`、`file-icons`、`layout-save`、按需 `shell-open`，共 1+3+N 个，符合单进程模型。
- 特性开关：default = portal；portal 依赖 renderer；renderer 是 Direct2D/DirectWrite 子特性。
- 无 docs/ 目录（README 仅 18 行，声明 Windows 11 x64 已实测、Windows 10 未验证）。git log 有 15 个 Phase/加固提交。

## 1. 架构与职责

A1（P2，维护性）`src/portal/manager.rs:1` 与 `src/portal/tray.rs:3` 使用 `use super::*;`，即反向依赖二进制根 `src/portal/main.rs` 的模块声明与 import 集合（`card/config/display/...`、`Rect/Rect` 等）。任何 main.rs 的 import 调整都会以难懂的错误影响 manager/tray；模块不再是自包含单元。同时 `src/portal/main.rs:51-68` 的 `App` 定义在根而非 card.rs，`App` 的字段与 `card::draw` 分离。

A2（P2，死配置/未实现）以下字段被反序列化、保存、归一化，但运行期从未读取（grep 全仓仅定义/默认值/测试命中）：
- `src/portal/config.rs:45` `Settings.desktop_mode`（`DesktopMode::{Auto,Bottom}`），实际 `manager.rs:274` 恒用 `DesktopHost::attach(h, Strategy::Anchor)`，`Strategy::Bottom` 只在 `src/host/tests.rs:73` 出现。
- `src/portal/config.rs:47` `Settings.show_thumbnails`。
- `src/portal/config.rs:126` `Widget.show_hidden`：`src/portal/index.rs:61-63` 无条件过滤 `FILE_ATTRIBUTE_HIDDEN|SYSTEM`，用户无法显示隐藏文件。
- `src/portal/config.rs:127` `Widget.show_extensions`：`src/portal/card.rs:177` 始终用完整 `entry.name`，没有扩展名隐藏逻辑。
- `src/portal/config.rs:34-40` `Field::Type` 可以被 JSON 读入，但 `src/portal/manager.rs:257-261` 的映射把未知/Type 都落到 `Sort::Name`；`manager.rs:190-194` 保存时也只产出 Name/Size/Modified。

A3（P3）`src/frame.rs:15` `Frame.paints` 只自增，无读取者；诊断走 `Surface.frames`（`src/portal/main.rs:552`）。`src/renderer.rs:346` `simulated_losses` 仅测试使用；`recoveries\partials` 也仅诊断。

A4（P3）`src/portal/model.rs:39-46` `Entry.folded` 用 Unicode `to_lowercase()`，而 Windows 资源管理器的名称排序是 ordinal ignore-case；某些 Unicode 名称顺序会不同。`src/portal/model.rs:84-97` 排序键为 folder 优先、字段、folded、原 name，稳定。

A5（P3）`src/lib.rs:16` `Window` 是极薄封装；`src/host.rs:12` `Strategy` 只有两个值且 Bottom 不可达（见 A2）。`src/portal/jobs.rs` 的通用 `Queue<Q,T>` + 每窗口 `Mail` 组合承担了图标、打开两类任务，抽象量尚可接受，但 `OpenLane` 的 `OnceCell<Lane>` 与 `Pool.open: Rc<OnceCell<Rc<Queue>>>` 双层惰性（`src/portal/jobs.rs:155-180, 186-203`）是为规避“无打开任务时不建线程”而增加的复杂度，可简化为直接懒启动。

A6（P3）`src/portal/main.rs:224-232` `CURRENT` 线程局部 Weak 使任意模块可反向取 Manager，避免生命周期参数，但把所有权关系隐藏为全局查找；配合 `use super::*` 增加隐式耦合。

A7 资源可共享项已正确共享：`Manager.graphics: Rc<Graphics>`（`src/portal/manager.rs:8`）被各 App clone；同一真实目录由 `Directories` 共享一个 `Source`/`Watch`（`src/portal/watch.rs:421-433`），多个卡片共享索引与排序快照（`src/portal/index.rs:148-157` 按 Sort 缓存 Arc<Listing>）。无每卡独立线程。

## 2. CPU / 空闲行为

B1 空闲路径是事件驱动的，静态判断成立：
- UI：`GetMessageW` 阻塞（`src/lib.rs:84-99`），无帧循环；`WM_PAINT` 只由失效触发。`src/portal/main.rs:766-785`。
- 目录服务：`WaitForMultipleObjects(..., INFINITE or debounce timeout)` 阻塞（`src/portal/watch_io.rs:41-58`，`src/portal/watch.rs:518-566`）。空闲无 watcher 事件时 INFINITE，无轮询。
- 去抖：`QUIET=90ms`，`MAX_DELAY=350ms`（`src/portal/index.rs:18-19`），事件突发合并；`Batch` 上限 `MAX_NAMES=4096`（index.rs:20, 40-44）。
- 定时器均为一次性/失败恢复：host RETRY 250/750/2000ms（`src/host.rs:18-20`），SETTLE 350ms（host.rs:304-310）；tray RETRY 250/750/2000/5000ms（`src/portal/tray.rs:141-148`）；recovery SETTLE 400ms（`src/portal/recovery.rs:43-54`）。成功后 KillTimer，无周期任务。
- 无日志框架；仅 paint 失败首帧写 stderr（`src/frame.rs:163-168`）和 wndproc 错误写 stderr（`src/portal/main.rs:875-879`）。

B2（P3）目录服务每次唤醒重新分配 `Vec` handles 与 `ids`（`src/portal/watch.rs:525-542`）；唤醒频率受 90ms 去抖限制，可接受。

B3（P2，功能/正确性）`src/portal/watch.rs:373-386`：`contents.complete()` 返回 Err（例如 RDCW 被系统错误终止）时，置 `contents=None` 并 `batch.add(None)`（full）；`flush` 走 `rebuild(false)`（watch.rs:394-395），而 `rebuild` 中只有 `arm && self.contents.is_none()` 才重建 watch（watch.rs:317-319），arm=false 时不会重新监听。结果：一次瞬时监听错误会永久降级为“手动刷新”，直到用户点刷新卡或 `Command::Volumes` 设备变化（watch.rs:508-514）。UI 仅显示“实时更新不可用 · 请手动刷新”（card.rs:315-316）。缺一次性自动重建/退避。

B4（P3）`src/portal/watch.rs:437` `MAX_WATCHED=31` 与 `watch_io::wait` 的 64 handle 上限（watch_io.rs:45-47）配套；超过 31 个不同目录后新卡片静默进入手动模式。UI 只在 `stats.live=false` 时提示，用户无法知道原因。`Command::Remove` 释放槽位时会提升一个手动源（watch.rs:458-478），逻辑正确。

B5（P3）`src/portal/main.rs:236-237` `partial.rs`/`card::draw` 每次绘制分配大量临时 String（`format!` 于 card.rs:192-203, 325-340；`s.title()` 每帧 clone）。局部失效限制了频率，属可接受但仍可在热路径减少。

B6（P3）`src/portal/state.rs:96-116` 每次 layout/滚动都新建 `HashSet` 并遍历可见项；可见项 ≤ 20*10，成本低。

B7（P2，性能风险）`src/portal/index.rs:74-99` 在目录线程同步读取全部条目元数据；10000 文件目录的首次扫描与每次 full rebuild 都是 O(n) 次 `DirEntry::metadata`。没有分批/取消粒度（只在每项间检查 cancelled），大目录+慢盘时 UI 长时间显示旧快照。实测数据见性能章节。

B8（P3）`src/portal/main.rs:844-849` `WM_DEVICECHANGE` 每个卡片都调用 `owner.first(h)`，仅第一张卡转发 `volumes_changed`，正确；`WM_DISPLAYCHANGE` 每卡 reconcile + 托盘 schedule，事件稀有。

## 3. 内存

C1 有界缓存齐全：`desktop_host::cache::Cache`（`src/cache.rs:2-40`）固定 limit；卡片图片 `Cache::new(128)`（state.rs:59）；Canvas 位图 `Cache::new(128)`（renderer.rs:212）；图标线程共享 `Cache::new(128)`（jobs.rs:210）。LRU 用 `min_by_key` 全扫描，n=129 时可忽略。
C2 缩略图从未实现：设置项 `show_thumbnails` 未使用，`IconKey` 只有 Folder/Type/Local 图标（model.rs:32-37），无 IShellItemImageFactory/WIC 缩略图路径；因此不存在缩略图长期驻留问题（功能缺口另计）。
C3 `Index.entries` 为 BTreeMap<OsString, Option<Arc<Entry>>>，包含被隐藏条目（index.rs:55-59），大小与目录条目数成正比，是显示所需，非泄漏；`skipped` 由 entries.len-items.len() 计算（index.rs:152）。
C4 无循环引用：Manager 由 `run` 的 Rc 持有；`CURRENT` 只存 Weak（manager.rs:17-22）；`Queue` 线程不持有 Lane/Manager；`App._window` 与 `host/workers/frame/state/target` 的字段顺序保证 host/workers/frame/target 先于 HWND 释放（main.rs:51-68，manager.rs:270-287）。target 在 `_window` 前（main.rs:66-67）。
C5 卡片销毁时：`Manager.remove` 移除 map；App 的 `Workers.icons: Lane` Drop 触发 `cancel()`（jobs.rs:147-150），旧任务输出被 generation 检查丢弃（jobs.rs:139-142）；`target` Drop 先于窗口 Destroy（main.rs:66-67 -> transfer.rs:56-62）。无“卡片销毁后仍存活”的对象。
C6（P3）`src/portal/jobs.rs:100-107` `Queue::drop` 对每个队列 `recv_timeout(250ms)`；退出时最多约 3*250ms 的等待。图标线程若正卡在 WIC/Shell 解码，退出可能被拖慢最多 250ms/队列，随后进程继续退出（不 join）。可接受但应在文档标注。
C7（P2）`src/portal/state.rs:117-127` `install_icons` 对每次返回的每个 key 都 `insert`（包括 `None`）；`received` 单调增长；Cache 有界，不会无界。无问题。
C8（P3）`src/portal/manager.rs:175-198` `save` 每次深拷贝每个 Widget 的 `saved` 与 settings，并 sort；按钮点击频繁时靠 450ms 去抖（storage.rs:45-63）。内存峰值可控。

## 4. Windows 资源生命周期

D1 HANDLE/HWND：`OwnedHandle` 用于 mutex（tray.rs:12-27）、事件与目录句柄（watch_io.rs:24-31, 83-94）；`Window` Drop 先 IsWindow 再 DestroyWindow（lib.rs:74-83）；`Paint` guard 保证 EndPaint 一次（frame.rs:35-43）。
D2 HICON/HBITMAP/HDC：`shell::Icon` Drop DestroyIcon（shell.rs:166-174）；`tray::Icon` 同样（tray.rs:61-68）；`renderer::Dib` Drop 先 SelectObject 还原再 DeleteDC/DeleteObject（renderer.rs:145-155）；`Canvas` 字段顺序 images->brush->target->dib 保证 target 先于 DIB（renderer.rs:172-180）。
D3 COM/OLE：`Ole`/`Apartment` 用 `PhantomData<Rc<()>>` 阻止跨线程（transfer.rs:24-39，shell.rs:32-48）；UI 线程 OleInitialize，图标线程 MTA 且 Drop 时 CoUninitialize（shell.rs:181-192）；打开线程每次 `shell::open` 内平衡 STA（shell.rs:141-159）。
D4 拖放注册：`Target` 成功后 `RevokeDragDrop`（transfer.rs:44-63）；`transfer/tests` 的 `check_registration` 实测 64 次注册/注销和重复注册错误（transfer.rs:704-737）。`Target` 在 App 字段中先于 `_window` 释放。
D5 文件监听：`Watch` 拥有目录句柄、事件、`Box<UnsafeCell<Request>>`；Drop 时若 pending 先 `CancelIoEx` 再 `GetOverlappedResult(TRUE)` 排空（watch_io.rs:184-198）。这正确满足“异步结束前不释放缓冲”。
D6 Direct2D/DirectWrite/WIC：`Graphics` 工厂 SINGLE_THREADED + DWrite SHARED，仅 UI 线程（renderer.rs:17-87）；设备相关 target 每 HWND 一个，尺寸/DPI 变化即丢弃重建（renderer.rs:383-389）；目标丢失 `D2DERR_RECREATE_TARGET` 重试一次并丢弃 canvas（renderer.rs:390-426，frame.rs:155-173）。
D7（P3）`src/portal/transfer.rs:219-243` `ACTIVE` 线程局部保存 `(HWND, IContextMenu)`；`context` 在 `popup.show` 前后 replace/set（transfer.rs:260-262），正常路径平衡，但若 Show 期间发生 panic，COM 接口会残留到线程退出，可能晚于 `OleUninitialize`（run 末尾）释放。极低概率，建议 RAII guard。
D8（P2）`src/portal/main.rs:904-907` 启动时 `SetProcessDpiAwarenessContext(PER_MONITOR_AWARE_V2).or_else(PER_MONITOR_AWARE)?`。若进程已由外部（兼容性设置/宿主 manifest）设定 awareness，调用返回 ERROR_ACCESS_DENIED，fallback 同样失败，应用直接报错退出。应把 ACCESS_DENIED 视为“已设置”继续。
D9 无管理员权限、无服务、无网络：代码中无网络 API；`GetDriveTypeW` 拒绝 DRIVE_REMOTE（shell.rs:104-108）。符合离线/普通权限目标。

## 5. Rust 安全（unsafe 逐点结论）

全仓 156 处 unsafe 表达式/块（grep），集中在 platform 边界；逐点抽查结论：
- `src/lib.rs:35-70` WNDCLASS/CreateWindowExW：静态类名/标题，`hInstance` 有效；`RegisterClassW` 已存在时用 GetClassInfoW 校验 proc/style，正确。
- `src/host.rs:57-73` EnumWindows 回调：`LPARAM` 指向栈上 `Search`，同步枚举，catch_unwind，无逃逸；`src/display.rs:118-127` 同理。
- `src/frame.rs:124-149` BeginPaint/EndPaint：失败分支不构造 guard，成功构造；`pending` 与 `ps.rcPaint` 合并，边界裁剪；`finish_draw` 失败仅重试一次。
- `src/portal/main.rs:688-707` WM_GETMINMAXINFO 解引用 `l.0` 前检查 `l.0 != 0`，User32 提供可写结构；`WM_WINDOWPOSCHANGED:808-818` 先复制 flags 再 DefWindowProc；`WM_DPICHANGED:820-843` 先复制 RECT。
- `src/portal/watch_io.rs:118-145` RDCW 缓冲区：`[u32;8192]` 4 字节对齐、容量上限 32768、OVERLAPPED 与缓冲同分配；完成前不形成引用（complete 里 GetOverlappedResult 后 slice），Drop 排空；`parse` 对 next/len 做 checked_add、对齐、越界检查并复制名称。未见 UB。
- `src/renderer.rs:254-289` `icon`：校验 w/h<=128 且 `data.len()==4*w*h`，D2D 复制像素；`pixels()` 返回的 slice 绑定 `&Surface` 且 `GdiFlush`（renderer.rs:446-459）。
- `src/portal/transfer.rs:64-124` PIDL：SHParseDisplayName 结果由 Pidl Drop CoTaskMemFree；`ILFindLastID` 借用仅用于同步调用；`Selected::new` 要求同一 parent。
- `src/portal/title.rs:18-106` 手工 DLGTEMPLATE：Vec<u32> 保证 DWORD 对齐，item 前按 word 奇偶补 0，字段布局与 Win32 结构一致；模态期间模板 Vec 存活。
- 未见 `as` 扩大 unsafe 范围、未见自实现 Send/Sync、未见跨线程传 COM（`PhantomData<Rc<()>>` 阻断）。
- 唯一静态 UB 风险是 D7 的 TLS COM 残留；其余为 API 语义/错误处理问题，不是内存安全 UB。

## 6. 桌面兼容性

E1 方案：独立 top-level `WS_POPUP` + `WS_EX_TOOLWINDOW|WS_EX_NOACTIVATE|WS_EX_LAYERED`，用 WinEvent `EVENT_SYSTEM_FOREGROUND` 观察 shell 前台切换（host.rs:91-113, 131-146），以 `GetShellWindow`+EnumWindows 找 Progman/WorkerW，`SetWindowPos` 插到 shell 上方（host.rs:161-204）。不 SetParent、不注入、不发 Explorer 私有消息——符合 AGENTS 对未公开行为的限制。
E2 依赖的未公开行为：桌面窗口类名 `Progman`/`WorkerW`、`SHELLDLL_DefView` 的存在与 Z 序、Show Desktop 时 shell 成为前台。这些是经验性行为，非官方稳定接口；代码没有 docs 记录版本差异（README 仅一句“Win10 未验证”）。报告中必须明示。
E3 已处理的场景：TaskbarCreated 重新注册托盘（tray.rs:236-247）；`WM_DISPLAYCHANGE`/`SPI_SETWORKAREA`/`DBT_DEVNODES_CHANGED` 去抖恢复（recovery.rs:55-99）；锁屏/睡眠暂停恢复（recovery.rs:70-91）；WinEvent 前台切换重锚（host.rs:91-113）；窗口最小化恢复（host.rs:293-311）；DPI 变化（main.rs:820-843）；多显示器保存 interface/origin/dpi（display.rs:61-161）；Win+Z 层级（host.rs:160-204）。
E4（P2，未验证/未实现）：虚拟桌面切换（IVirtualDesktopManager 未使用）没有专门处理，依赖 Explorer 的窗口可见性；全屏独占游戏时卡片仍在底层，通常被覆盖，但未验证；Alt+Tab/任务栏因 TOOLWINDOW 不出现（正确）；Win+M 对 TOOLWINDOW 的行为未实测；Explorer 重启的实测记录只在 git 提交说明，无文档化步骤/结果。
E5（P2）`src/portal/main.rs:742-747` `WM_NCLBUTTONDOWN` 调 `host.reveal()`，`main.rs:748-753` 左键同理；`src/portal/transfer.rs:192-209` `Popup::show` 调 `SetForegroundWindow(h)` 以让 TrackPopupMenu 可关闭。NOACTIVATE 窗口被显式设为前台会短暂夺焦，与“卡片不抢焦点”目标冲突；这是右键菜单可用性的经验折中，需在文档中记录。
E6（P3）`src/portal/main.rs:800-807` `WM_SHOWWINDOW` 隐藏时 `frame.reset()`，但未释放 `target` 的拖放注册；窗口隐藏期间不可放置，资源保留到卡片销毁或路径变化。可接受。
E7（P3）`src/host.rs:293-311` 收到 TaskbarCreated/DESKTOP_FOREGROUND 时若窗口 IsIconic 则 ShowWindow(SW_SHOWNOACTIVATE)；Win+M 后被恢复，符合“返回桌面可用”，但也会在任意 TaskbarCreated 时恢复用户手动最小化的卡片——卡片本无最小化按钮，影响小。

## 7. 文件安全

F1 删除卡片不触碰文件系统：`Hit::Close`/`WM_CLOSE` 仅 `owner.remove(h)`（main.rs:217-225, 625-636），全仓无删除绑定目录的代码路径。
F2 删除/回收站：`recycle` 先取每个路径的 VolumeSerial+FILE_ID（transfer.rs:457-461），弹 MB_YESNO|MB_DEFBUTTON2 确认（469-484），再 check_parent/identity（485-488），用 IFileOperation + FOFX_RECYCLEONDELETE|FOF_ALLOWUNDO（310-321, 489-497）。如果 Windows 无法回收，FOFX_RECYCLEONDELETE 会失败而不是永久删除（注释与代码一致）。
F3 重命名：`rename` 校验保留名/控制字符/非法字符/尾点尾空格（transfer.rs:408-431），拒绝目标已存在（437-447），identity 校验后 IFileOperation.RenameItem（448-455）。TOCTOU 存在但有 Shell 冲突 UI。
F4（P2 功能缺陷）大小写重命名被误判为“已存在”：`std::fs::symlink_metadata(dest)` 对 `a.txt` -> `A.txt` 在 NTFS 大小写不敏感下返回 Ok（同一文件），transfer.rs:439-446 直接 ERROR_ALREADY_EXISTS；`path.file_name() == name` 的提前返回是大小写敏感比较（432），因此无法做仅大小写变更的重命名。资源管理器允许该操作。
F5 粘贴：`paste` 先 `directory_identity` 取得目录 ID（transfer.rs:158-161），检查后 QueryContextMenu 初始化粘贴处理器，再检查一次（162-173），再 invoke("paste")。目录被替换会拒绝。剪贴板内容本身由 Shell 决定，代码不覆盖/不静默移动。
F6 拖出：`drag` 对每个源做 parent 校验 + identity（transfer.rs:125-129），SHDoDragDrop 交给 Shell；返回值 effect 被忽略，代码不自行二次删除/移动（正确）。
F7 拖入：`Target::register` 用目录的 `IShellFolder::CreateViewObject` 得到原生 IDropTarget 并 RegisterDragDrop（transfer.rs:46-54）。因此复制/移动语义完全由 Shell 决定；卡片不自行实现文件搬运。`refresh_drop` 在 `pick()` 中先 `drop(self.target.take())` 再 bind（main.rs:142-144），避免换目录后拖到旧目录。**但** 当目录变为不可用（listing Err，path 仍 Some）时，`refresh_drop` 因 `self.target.borrow().is_some()` 提前返回（main.rs:346-348），旧的 drop target 继续注册在该 HWND 上；若路径被同名新目录替换，拖放会进入新目录，与界面当前提示不一致。属 P2 边界。
F8 路径校验：`validate_directory` 只接受 `Prefix::Disk` + RootDir + 逐段 Normal，拒绝 UNC/`\\?\`/相对/`..`、尾点尾空格、含 `:` 的段、reparse/offline/recall 属性（shell.rs:93-133）。目录联接点/符号链接/云占位目录均被拒绝绑定，安全但功能上不能显示 OneDrive 占位目录。
F9（P2 需求缺口）长路径：`validate_directory` 用 `GetFileAttributesW` 逐段查询（shell.rs:83-92, 124），没有添加 `\\?\` 前缀；超过 MAX_PATH 的合法本地目录在未启用长路径策略时会被判 Missing/Unavailable，尽管 `std::fs::read_dir` 自己可能支持长路径。AGENTS 要求处理长路径。需要实测 >260 字符目录（见测试章节）。
F10 Unicode：全部路径走 `OsStr`/`PathBuf`；`wide()` 仅编码为 UTF-16（shell.rs:29-31），`validate_directory` 拒绝段内 NUL；`entry.name` 用 `OsString`；UI 用 `to_string_lossy` 仅显示。重命名入口 `file_name().to_str()` 对非法 UTF-16 名称返回 Err（transfer.rs:301-304），不会损坏文件。
F11 网络/云：DRIVE_REMOTE 拒绝（shell.rs:104-108）；`RESTRICTED = OFFLINE|RECALL_ON_OPEN|RECALL_ON_DATA_ACCESS|REPARSE_POINT`（shell.rs:25-28）阻止枚举/图标触发云下载。`Index::read` 只读元数据。
F12 配置写入：`config::save` 先校验旧文件可解码并备份到 `.json.bak`，再 `create_new` 临时文件 + `sync_all` + `rename`（config.rs:326-357），失败清理临时文件；`MAX_CONFIG_BYTES=4MiB`，超限拒绝且不移动原文件（config.rs:263-281）。`storage` 用 `.json.lock` try_lock 防止双实例写（storage.rs:35-43）；写入线程 450ms 去抖（storage.rs:53-63）。
F13（P2 数据风险）`WM_QUERYENDSESSION` 只调用异步 `owner.save()`（main.rs:651-653），随后系统可能在 450ms 去抖完成前结束进程；最后布局可能丢失。`WM_CLOSE`/托盘退出路径有 `writer.finish()` 兜底（main.rs:954-957），关机路径没有。
F14（P3）`config::load` 对损坏主文件 rename 成 `.corrupt-时间戳`，若 `.bak` 也坏则默认配置；不会删除用户数据。正确。
F15（P3）`storage::start` 在便携只读介质上失败会直接启动失败（lock 文件无法创建），没有只读模式降级。

## 8. 构建与依赖

G1 依赖必要性：serde+serde_json 用于配置（AGENTS 指定）；windows 用于全部 Win32/COM；无第三方 UI/异步/日志依赖。传递 crate 均为 windows-* 与 serde 依赖。可用 `cargo tree --duplicates` 验证无重复版本（待执行）。
G2 features：portal 启用 Imaging/FileSystem/Security/IO/Threading/RemoteDesktop/Com/Ole/Shell/Shell_Common/WindowsProgramming；renderer 启用 Direct2D_Common/DirectWrite/Dxgi_Common/Registry/Controls/Input_KeyboardAndMouse。`Win32_Security` 在源码中未直接使用（待 grep `Security` 确认，可能为其他 API 的隐性依赖）；`Win32_UI_Accessibility` 只用于 SetWinEventHook（host.rs），必要时。
G3 Release：opt-level="s"、lto=true、codegen-units=1、strip=true（Cargo.toml:51-55）；无 panic="abort"（合理保留 unwind，因为 wndproc 依赖 catch_unwind）。`[profile.speed]` opt-level=3 可用于对比。
G4 产物 849KB，远低于 1-5MB 目标上限；无运行时 DLL 依赖（除系统 DLL）；无管理员/网络。
G5 可复现：Cargo.lock 固定；`--locked` 可用。未固定 rust-toolchain 文件，README 未写最低 Rust 版本（edition 2024 需 1.85+）。P3。
G6（P3）包名 `desktop-host` 与产品名 DesktopTiles 不一致，且库+二进制的布局让 `cargo install`/分发语义模糊；不影响运行。

## 9. 已确认的功能缺口（相对 AGENTS 第 7 节）

H1 多选（Ctrl/Shift）未实现：`Hit::Item` 只 `select(Some(i))`（main.rs:280-281），`Selection` 只有单个 Option<usize>（model.rs:134-153）。因此右键/删除/拖出永远只处理一个文件。
H2 键盘导航未实现：wndproc 不处理 WM_KEYDOWN/Tab/方向键；卡片 NOACTIVATE 也没有焦点。
H3 文件排序只有名称/修改时间/大小三态（model.rs:9-30），没有类型/升降序切换；`config::Sort.ascending` 保存但 `State.sort` 无方向状态，保存时 `ascending = s.sort == Sort::Name`（manager.rs:195）——即“Modified/Size”永远写成 false（降序），与实际 UI 的 next() 循环一致但字段语义含混。
H4 文件类型筛选只支持搜索语法 `ext:`/`file:`/`folder:`（search.rs:24-62），没有独立筛选 UI；可用但非 AGENTS 所列“文件类型筛选”常规交互。
H5 显示隐藏文件、显示扩展名、缩略图三个设置项是死配置（A2）。
H6 没有自动更新/安装包（非本阶段目标）。

## 10. 待执行的验证

- `cargo fmt --check` 已通过（exit 0）。
- `cargo clippy --locked --all-targets -- -D warnings` 运行中（后台 job）。
- `cargo test --locked -- --test-threads=1` 待跑。
- `cargo build --release --locked` 待跑。
- 性能场景：--diagnostics --empty 基线、1/5/20 卡、1000/10000 文件、空闲 60s、高频创建删除、重复开关卡片、Explorer 重启/多显示器（能测则测，不能测则标明）。
- 长路径 >260 字符绑定实测。
- 大小写重命名实测（可写单元/集成测试）。
- 进程 HANDLE/GDI/线程/工作集采样。
