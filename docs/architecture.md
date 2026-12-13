# 架构与安全边界

## 事件流

- `main.rs` 和 `app.rs` 建立会话互斥量、OLE STA、隐藏的顶层控制窗口和 Win32 消息循环。托盘与系统广播通过控制窗口处理。每张卡片有独立 HWND。应用状态只放在 UI 线程的 RefCell 内，弹出模态菜单、文件对话框、拖放和默认窗口过程前释放应用借用。回调捕获 Rust panic，窗口过程异常时结束消息循环。
- `widget.rs`、`interaction.rs` 与 `model.rs` 处理卡片、命中测试、虚拟化、排序和选择。位置使用虚拟屏幕物理像素，尺寸、图标与命中区域使用 DIP。选择集以原始 OsString 保存，避免排序后索引漂移。大目录的筛选与排序当前在 UI 线程进行，变更批次会生成新的 Arc 引用列表，仍需大规模压力测试。
- `filesystem.rs` 的单个线程用 WaitForMultipleObjects 等待命令事件和目录事件。每个不同路径最多两个事件，目录本身监听条目，父目录监听绑定路径的移走、重建和属性变化。预留命令事件后限制到 31 个不同目录。相同 PathBuf 共用数据和监听，未按磁盘文件 ID 合并所有路径别名。
- 每次 ReadDirectoryChangesW 使用固定地址的 32 KiB 缓冲区。按最终动作合并文件名，首个事件后 110 ms 发布一批，避免连续写入时无限延期。新建和修改读取该条目的元数据，删除与旧名从索引移除。溢出、不完整记录、重新绑定和恢复执行全量校验。取消后等待重叠请求完成才释放内存。父目录不可访问时只能依靠子目录通知、系统事件或手工刷新。参见 [ReadDirectoryChangesW](https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-readdirectorychangesw)。
- `icons.rs` 在线程内初始化 COM MTA 和 WIC，最多排队 96 个图像请求。通常按扩展名复用系统图标，文件夹共享图标。对本地 EXE、ICO、LNK 和启用的图片预览按路径及修改时间缓存。限制为 192 个 CPU 图像和每个渲染目标 96 个位图，最大解码尺寸为 128 × 128。系统图标或预览失败时使用类型图标或字体符号。跨线程数据为文件信息和 BGRA 字节，不传递 COM 接口。程序退出时关闭图像通道，未等待潜在阻塞的第三方图标处理程序。
- `renderer.rs` 仅在 WM_PAINT 中使用软件 Direct2D HWND 目标。工厂、DirectWrite 格式、图像加载器在卡片间复用。刷子和位图属于各自的渲染目标。保留内容并裁剪无效区域，滚动与结构改变可整卡失效，悬停和图标完成仅标记相关区域。绘制或 Resize 失败后丢弃目标并重建一次。无空闲动画循环。
- `config.rs` 接受 v1 和旧版 v0 的 folders 路径数组。字段缺省时填入默认值。结束拖动、缩放或操作菜单后延迟 500 ms 保存。按需建立一个写入线程，旧写入结束后才允许新写入，退出时收尾。写入同目录独占临时文件，sync_all 后替换目标并保留上一版。未承诺断电时目录元数据的持久性。

## Shell 边界

ShellExecuteExW 接收独立的文件路径。IFileOperation 负责改名与回收，回收请求同时开启回收、撤销和不可回收警告，程序不自行永久删除。路径选择、菜单与系统文件操作留在 STA，第三方菜单处理程序或大批量 Shell 操作仍可能引入延迟。参考 [IFileOperation 操作标志](https://learn.microsoft.com/en-us/windows/win32/api/shobjidl_core/nf-shobjidl_core-ifileoperation-setoperationflags)。

同一父目录的绝对 PIDL 由 CoTaskMemFree 管理。IShellFolder 提供选择项的 IContextMenu、IDataObject 和目录的 IDropTarget。注册期间由 OLE 持有目标引用，先撤销再销毁卡片。SHDoDragDrop 使用系统拖放源。剪切、复制和粘贴通过原生菜单动词执行。应用不根据返回效果再次删除源文件。Shell 扩展的实际文件操作和联网行为不在程序控制范围内。

## 依赖

运行时代码仅直接依赖 windows 0.101.0、serde 1.0.230、serde_json 1.0.157。windows 的功能开关决定生成绑定和编译成本，测试额外使用 SystemServices 以校验拖放修饰键。serde 派生宏仅在构建时运行。应用保留 panic 展开和错误诊断，无异步运行时、Web 渲染器、后台服务或安装器。
