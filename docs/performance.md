# 资源实测

2026-12-13，Windows 11 专业版 10.0.26300，x64，125% 缩放，Rust 1.97.1。3 个本地测试目录，每个含 9 个测试文件和 1 个子目录，两个网格和一个列表。卡片 420 × 336 DIP。缩略图关闭，测试日志开启。使用 `tests/smoke.ps1`，先完成文件增删、改名、折叠展开并等待保存，再各测一次 30 秒。测试程序单独运行，探针为外部 PowerShell 进程。未清理工作集。

| 指标 | release，opt-level = s | speed，opt-level = 3 |
|---|---:|---:|
| EXE 字节 | 700,416 | 865,792 |
| 采样时长 ms | 30,000.83 | 30,000.78 |
| CPU 时间增量 ms | 0 | 0 |
| Working Set 字节 | 43,421,696 | 44,032,000 |
| Private Working Set 字节 | 13,455,360 | 13,946,880 |
| Private Bytes 字节 | 22,384,640 | 22,978,560 |
| 进程 Commit 字节 | 22,384,640 | 22,978,560 |
| HANDLE | 379 | 377 |
| GDI 对象 | 40 | 40 |
| USER 对象 | 16 | 16 |
| 进程线程数 | 24 | 24 |
| GPU 引擎单次利用率读数 | 0% | 0% |

**默认体积优化版的总工作集约 41.4 MiB，高于 10～30 MB 的目标。** 私有工作集约 12.8 MiB。Private Bytes 从进程对象读取，Commit 使用 K32GetProcessMemoryInfo 的 PrivateUsage。两者在本机一致，不能相加。Working Set 包含共享驻留页。私有工作集通过 Win32_PerfFormattedData_PerfProc_Process 取样。线程数含 COM、Shell、系统组件的线程。参考 [PROCESS_MEMORY_COUNTERS_EX](https://learn.microsoft.com/en-us/windows/win32/api/psapi/ns-psapi-process_memory_counters_ex)。

空闲期间进程 CPU 时间没有可测增量，采样前后诊断日志大小未变。GPU 是末尾按 PID 过滤的瞬时计数器读数。未采集 ETW、长期 CPU 分布、DWM 端 GPU 开销、实际帧计数或网络跟踪。不能据此保证长时间占用为零，也不能认定两种优化级别的运行速度相同。两种构建均使用 LTO、单 codegen unit、strip 和静态 CRT，保留 panic 展开。默认选 s 以缩小单文件分发体积。

## 选择渲染后端的依据

开发中的同一测试场景，Direct2D 默认目标短采样工作集 66,207,744 字节、私有工作集 15,544,320 字节、50 线程。显式软件目标短采样分别为 42,364,928 字节、12,677,120 字节、24 线程。截图内容一致，因此选择软件目标。两次为单机短采样，未将差值外推到其他 GPU 或系统。单独执行 F2 Shell 改名的 Release 测试结束时观察到工作集 61,325,312 字节，说明实际使用 Shell 功能还会改变进程资源占用。

后续测量应覆盖 5 张卡片、万级文件、快速滚动、批量复制、24 小时空闲和重复销毁重建。优先观察目录快照排序延时、Shell 扩展常驻开销和 HANDLE、GDI 对象的增长趋势。
