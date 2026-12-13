# Phase 9 卡片搜索与布局工具

点击标题栏的放大镜打开“卡片选项”。输入查询，按 Enter 应用，Esc 取消。筛选生效时图标变成漏斗，底栏显示匹配数和当前目录的可显示项目总数。重新打开选项后点“清空”再确认可取消筛选。没有匹配项时也可直接点击卡片上的“清除筛选”。

![松绿卡片，筛选后显示两个匹配文件](evidence/phase9/filtered.png)

## 查询示例

| 输入 | 匹配内容 |
|---|---|
| `计划 2026` | 名称同时包含两个词，顺序不限 |
| `计划 ext:pdf,txt -草稿` | 名称含“计划”的 PDF 和 TXT 文件，排除含“草稿”的名称 |
| `folder: 设计` | 名称含“设计”的子目录 |
| `file: -临时` | 名称不含“临时”的文件 |

搜索限当前目录的直接子项，仅使用已枚举的文件名，不读取文件内容。按空白分词，使用 Unicode 小写比较。扩展名匹配最后一个点之后的完整后缀。多个扩展名用英文逗号连接，中间不要加空格。查询限 160 个 UTF-16 码元，保留在每张卡片的本地配置及备份中，更换目录时仍生效。

共享目录的各卡片复用文件条目和排序快照。监听线程在收到查询或目录变化时计算匹配索引，未启用查询的卡片直接使用原快照。按确定后才提交，不在每次按键时遍历。查询变更会取消旧选择，操作文件仍按筛选后的顺序映射到真实文件。

## 配色和位置

- 海蓝、松绿、鸢紫三种配色随深浅模式切换。已有自定义背景色优先保留。
- 网格与边缘吸附默认关闭，可分别开启。移动或调整尺寸结束后按本屏工作区原点对齐 16 DIP 网格，距离工作区边缘 10 DIP 内优先贴边。锁定卡片跳过吸附。
- 右键托盘图标选择“自动排列未锁定卡片”。按高度从大到小在当前各屏工作区试排，预留 12 DIP 间距并绕开锁定卡片。空间不足或有最小化卡片时放弃此次试排。已有卡片的手动位置会随成功排列更新，涉及的文件不会移动。排列按当前尺寸计算，折叠卡片展开后可能与其他卡片相交。
- 原生对话框支持 Tab 导航和 Alt 访问键。没有注册全局快捷键。

## 复测

在 desktop-host 目录运行以下命令。搜索脚本会在 target 中创建独立便携实例及临时样本。吸附断言使用工作区左上角为 (0, 0) 的主屏。

```powershell
cargo fmt --check
cargo check --locked
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked -- --test-threads=1
cargo build --release --locked
pwsh -NoProfile -File tests/search.ps1
```

[原生交互记录](evidence/phase9/search.json) 覆盖同目录双卡片、筛选与排序、增量创建和改名、重启恢复、取消、清空、吸附与锁定避让。空闲检查只比较 3 秒前后绘制与监听唤醒计数。[Rust 测试](evidence/phase9/tests.txt) 另测负坐标、屏幕空间不足和过滤后的条目映射。

本阶段按需选取上述功能。沿用已有的配置故障备份。虚拟分组、缩略图、文件预览、专用布局导入导出、全局热键及完整的 UI Automation 支持尚未实现。

Windows 11 build 26300，x64 MSVC。Release 文件为 855552 字节，speed 文件为 1026560 字节。与 [普通启动](evidence/phase9/normal.json) 使用同一 Release 的回归记录包括 [持久化](evidence/phase9/persistence.json)、[多卡片](evidence/phase9/multi.json)、[目录显示](evidence/phase9/portal.json)、[托盘](evidence/phase9/tray.json) 和 [双屏恢复](evidence/phase9/displays.json)。本轮未执行 Win+D。
