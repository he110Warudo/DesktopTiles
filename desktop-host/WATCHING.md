# DesktopTiles · Phase 3 事件驱动目录监听

本页为单卡片阶段的历史记录。当前版本见 [Phase 4 多卡片及布局管理](CARDS.md)。

**目录变化现在会自动反映到桌面卡片。** 双击 `DesktopTiles.exe`，返回桌面，点击“选择文件夹”，也可以向程序传入本地绝对路径。新增、修改、重命名或移走项目后无需点击刷新。右上角圆形箭头保留手动读取功能。卡片只显示所选目录的第一层。单击选择，双击用系统关联打开。其他操作见 [Phase 2](PORTAL.md)。

![监听到文件改名和子目录创建后的真实窗口](evidence/phase3/renamed.png)

当绑定目录移走时，卡片提示找不到目录。若可监听其父目录，在原位置恢复目录后会[自动重新绑定](evidence/phase3/recovered.png)。程序跟随原路径，不追踪移走后的新路径。无法继续监听但仍可读取时，底部提示手动刷新。此阶段为单张可见卡片，不持久化绑定，不新增文件操作。

## 实测

Windows 11 x64 build 26300，120 DPI，Rust 1.97.1，MSVC x64。发布包使用体积较小的 Release 配置。测试仅在独立创建的本地目录中改变文件和权限。

| 测量 | [Release，opt-level = "s"](evidence/phase3/release.json) | [Speed，opt-level = 3](evidence/phase3/speed.json) |
|---|---:|---:|
| EXE 体积 | 466 KiB | 526.5 KiB |
| 窗口检查 | 57 项通过 | 50 项通过 |
| 持续写入时长 | 1.51 秒 | 1.61 秒 |
| 收到的文件通知 | 7,800 | 7,800 |
| 合并后的增量更新 | 5 批 | 5 批 |
| 写入过程中已观察到的更新 | 3 批 | 4 批 |
| 压力写入期间额外全量扫描 | 0 | 0 |
| 静置 30 秒新增监听唤醒 | 0 | 0 |
| 静置新增扫描、绘制、提交 | 均为 0 | 均为 0 |
| 静置进程 CPU 时间增量 | 0 ms | 0 ms |
| 大目录静置结束 Working Set | 46.31 MiB | 46.77 MiB |
| 大目录静置结束 Private Bytes | 48.39 MiB | 49.72 MiB |

- [窗口测试](tests/portal.ps1) 每种构建分别启动 11 个测试窗口。Release 额外检查原生目录选择器。连续创建 1,800 个文件，逐一改名并删除其中 600 个，[最终显示 1,200 项](evidence/phase3/converged.png)。两版都只在启动时全量枚举一次。批次数是本轮观测值，随磁盘速度及通知时序变化。监听线程在写入时仍需响应每个已完成读取，Release 该窗口累计唤醒 5,660 次，UI 只接收合并后的批次。
- 另一个有 4,097 个文件的窗口完成快速滚动、缩放后静置 30 秒。只在静置前后读取计数，无中间查询。两次测得的监听唤醒计数都是 1，来自初始绑定。单击选中项、修改大小和时间、创建子目录、删除、改名、目录移走后重建、撤销再恢复列表权限都已实测。兄弟目录变化没有引发该卡片重扫或重绘。
- [Rust 测试记录](evidence/phase3/tests.txt) 共 24 项通过。[真实文件测试](src/portal/watch/tests.rs) 包括 1,500 次创建、1,500 次改名和 500 次删除。此次 6,500 条通知合为 3 批，最终 1,000 个名称逐项与独立磁盘枚举相同。专门将测试读取长度限制到 64 字节，创建超长名称触发两次通知丢失，合并后只补扫一次，下一次创建子目录恢复增量更新。另有 24 轮带未完成 I/O 的服务关闭测试，耗时合计约 45 ms。
- [普通运行](evidence/phase3/normal.json) 使用与发布包同一哈希的 EXE，关闭诊断，绑定 `src/portal`。实测卡片位于前台应用下方、桌面宿主上方，没有改变前台，点击关闭按钮后正常退出。静置约 30 秒，进程 CPU 时间增量为 0 ms，结束时 Working Set 34.68 MiB、Private Working Set 9.71 MiB、Private Bytes 21.80 MiB、进程 PrivateUsage（Commit）21.80 MiB。后两者不相加。进程共 18 个线程、258 个 HANDLE、44 个 GDI 对象、7 个 USER 对象。结束时 GPU 引擎计数器样本为 0，未测持续 GPU 活动。CPU 时间增量受计量精度限制。
- **工作集仍高于 30 MiB 预算。** 上述运行均为单卡片，尚未验证 3～5 张卡片的正式预算或长期资源趋势。没有主动清理工作集。

## 实现

1. [监听服务](src/portal/watch.rs) 在独立线程上等待命令事件和每个目录的异步完成事件。初次绑定先启动监听再枚举，避免扫描期间漏掉新增项目。未发生变化时通过 WaitForMultipleObjects 无限等待。仅存在待合并通知时才设置到期时间。该线程复用原有枚举与排序职责，没有按卡片增加线程。
2. [Windows I/O 封装](src/portal/watch_io.rs) 使用 [ReadDirectoryChangesW](https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-readdirectorychangesw) 和 Overlapped I/O，每个目录句柄只有一个未完成请求。生产读取长度 32 KiB，按 DWORD 对齐。收到完成信号后解析边界、操作类型及 UTF-16 名称，重新提交读取。该 API 只报告目录内的变化，因此额外监听父目录并过滤名称。路径缺失时尝试监听最近可用的祖先。
3. [增量索引](src/portal/index.rs) 对同名记录采用最后一次操作。改名的旧名与新名可分属两批。静默窗口为 90 ms，连续写入时合并等待上限为 350 ms，实际显示还需计入文件查询、排序与消息派发。普通批次只对受影响名称查询目录记录，不读取文件正文。零字节、ERROR_NOTIFY_ENUM_DIR、非法数据、超过 4,096 个待处理名称或无法安全核对的短名称会触发全量校验。手动刷新及恢复监听也会重新枚举。
4. 同一路径或匹配规范路径的订阅共享监听、索引与相同排序的只读快照。不同排序共享条目，各自保留索引序列。订阅只保留最新结果，切换目录或改变排序会屏蔽旧结果。测试用两个真实订阅检查快照共享和取消，并确认第三个目录不受影响。当前 UI 仍只有一张卡片。选中项按原始文件名恢复，目标被重命名后清空选择，防止旧位置误开文件。
5. 取消时先请求 [CancelIoEx](https://learn.microsoft.com/en-us/windows/win32/api/ioapiset/nf-ioapiset-cancelioex)，再等待 [GetOverlappedResult](https://learn.microsoft.com/en-us/windows/win32/api/ioapiset/nf-ioapiset-getoverlappedresult) 返回，随后释放缓冲区、事件和句柄。最后一个订阅释放时关闭相应监听，退出时唤醒并等待监听线程结束。异常驱动延迟完成 I/O 时退出也可能延迟。
6. 服务为命令事件保留一个等待位置，每个数据源最多两个，当前最多同时主动监听 31 个不同数据源。超出预算的新增目录仅提供手动刷新。当前规模无需 IOCP。只为现有 windows 0.101.0 启用安全描述符、I/O、线程等待相关绑定，没有新增运行时依赖。

## 局限与复现

- 保留 Phase 2 的本地路径限制。目录联接、云占位、网络位置不做透明跟随。监听失败时不周期性探测，依赖父目录事件、卷事件或手动刷新。直接父目录以外的祖先单独改名、实际磁盘拔插、系统长时间休眠及 Windows 10 仍待验证。保留了当前 Explorer 会话。
- 变化批次不会全盘重读，但仍需在后台重排受影响的内存列表。首次绑定和大规模校验的耗时随项目数增长。等待规模与内存上限需要后续多卡片测试。
- [实测脚本](tests/portal.ps1) 在包内 `target/portal-*/` 生成独立目录和测试文件。仅对新建的空测试目录临时设置列表权限并恢复。需要支持 ACL 的本地文件系统。测试会用系统默认打开动作运行刚构建并校验过的标记 EXE。`-Picker` 会显示并操作验证窗口自己的原生选择器。脚本使用 PowerShell 7，运行应用本身无需安装这些工具。

在本文件所在目录使用 MSVC 与 Windows SDK。已缓存依赖时可以加入 `--offline`。本轮已执行格式、编译、严格 Clippy、测试及两种优化构建。

```powershell
cargo fmt --check
cargo check --locked
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked -- --nocapture --test-threads=1
cargo build --release --locked
cargo build --profile speed --bin DesktopTiles --locked
pwsh -NoProfile -File tests/portal.ps1 -Picker -Seconds 30
pwsh -NoProfile -File tests/portal.ps1 -Profile speed -Seconds 30
pwsh -NoProfile -File tests/render-smoke.ps1 -Portal -Exe .\target\release\DesktopTiles.exe -Seconds 30
```
