# DesktopTiles · Phase 5 配置持久化

双击 DesktopTiles.exe，选择文件夹。右下角加号新建卡片，底部电源按钮保存全部卡片并退出。折叠时先展开一张。右上角 × 移除当前卡片，剩最后一张时关闭程序并保留它。卡片移除不操作绑定目录中的文件。

- 默认保存到 `%LOCALAPPDATA%\DesktopTiles\config.json`。旧预览版也使用该位置，请勿同时运行。首次迁移前建议另存旧配置，旧预览版无法读取版本 2。
- 独立试用可在可写目录执行 `.\DesktopTiles.exe --portable`，仅使用 EXE 同目录的 config.json。此模式也可以追加多个目录参数。
- 单独传入目录参数或使用 `--diagnostics` 默认作为临时会话，不替换常用布局。显式传入 `--portable` 优先。
- 启动后恢复目录、标题、视图、排序、位置、大小、锁定与折叠。外观可在程序退出后编辑 JSON。settings.theme 支持 system、light、dark。卡片 appearance 支持 opacity、cornerRadius、iconSize 与可选十进制 RGB color。网格图标显示上限 52 DIP，列表图标固定。排序沿用名称升序、最新优先或大文件优先。预览版专有的类型排序会转换为名称排序。
- 位置是虚拟桌面物理像素，尺寸是 DIP。优先按显示设备名选择工作区，无匹配时选择最近屏幕。恢复时裁入工作区。未验证所有显示器热插拔情形。

[配置模型](src/portal/config.rs) 使用 serde 和 serde_json，仅为应用启用。支持旧 folders 列表、版本 1 与版本 2，拒绝未知新版本。写入在移动和缩放结束或更改设置后触发。[写入线程](src/portal/storage.rs) 合并 450 ms 内的快照，退出时立即写入并等待完成。临时文件与目标同目录，写完同步后替换。旧有效内容保留一代 config.json.bak，损坏的主文件隔离为 config.json.corrupt-*，尝试备份或默认布局。锁文件只用于协调使用本版写入协议的实例。写入错误在正常退出时报告，强制结束进程可能丢失最近的变化。配置与备份含本地路径，请勿随应用分发。

## 验证

在 Windows 11 x64 上从 Git 暂存区独立构建。Release 749 KiB。格式、检查和严格 Clippy 通过。旧版窗口测试并发执行时曾因全局 Z 序冲突失败，串行运行 31 项通过。[持久化测试](evidence/phase5/persistence.json) 13 项、[多卡片测试](evidence/phase5/multi.json) 35 项、[目录回归](evidence/phase5/portal.json) 50 项通过。另用独立 LOCALAPPDATA 两次启动关闭，默认位置恢复了同一卡片 ID。未写入实际用户配置。Windows 10 和断电恢复未实测。

在 desktop-host 目录复测，交互测试会打开测试窗口和本进程的选择器。

```powershell
cargo fmt --check
cargo check --locked
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked -- --test-threads=1
cargo build --release --locked
pwsh -NoProfile -File tests/persistence.ps1
pwsh -NoProfile -File tests/multi.ps1 -Seconds 2
pwsh -NoProfile -File tests/portal.ps1 -Seconds 2
```
