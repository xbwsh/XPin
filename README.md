# XPin GPUI 桌面原型

用同一套 Rust 和 GPUI 代码展示性能测试、充电测试、多机监控和本地记录分析。界面参照两个 macOS 客户端。现有 SwiftUI 和 WPF 项目可独立构建、使用。

本仓库的 `main` 分支保存统一 GPUI 原型基线，开发工作在 `dev` 分支进行。原有 XPinCore、XPinPerfTest、XPinChargeTest 继续保留。

## 先看效果

Windows x64 便携包解压后双击 `XPin.exe`。在源码目录构建时，可执行文件位于 `dist\XPin.exe`。本机已在 Windows 11 x64、150% 缩放下验证。运行需要可用的 Direct3D 11 环境和 Microsoft Visual C++ x64 运行库。

- 左上角的产品名打开切换菜单。左下角可直接切换性能和充电工作区。两边的演示任务在窗口打开期间独立更新。
- 默认显示模拟的帧率、1% Low 和整机功耗。「多机并排」可同时看两台设备。「采集指标」可添加 CPU、温度和帧时间图表。
- 在图表中拖动框选，右键可以放大、清除或剪辑。滚轮缩放时间轴，按住 Shift 拖动平移，双击还原。拖动图表下方的手柄也可以缩放。长列表右侧有竖向滚动条。
- 「流畅度」展示全程或选区的有效间隔数、1% Low 首次有效位置及帧时间分位数。1% Low 至少需要 100 个有效帧间隔，0.1% Low 需要 1000 个。首批不足时保留缺测，悬停可查看进度。剪辑后按保留的间隔重算。
- 充电页可切换电量和输入功率。「分析」可选择最多 5 份同一产品的记录对比。
- 设备、应用、USB 转无线、图层、增强状态、热像及 POWER-Z 绑定均为演示，不访问真实手机、网络、仪表或摄像头。真实采集请继续使用对应的正式客户端。

## 记录与导出

使用 Ctrl+O（macOS 用 ⌘O）选择一份或多份现有 Windows 客户端的 `.jsonl` 记录，单个文件上限 128 MB。原型会读取同名 `.jsonl.edits` 中已有的剪辑和双电芯设置。记录保存在当前窗口的内存中，不会自动扫描客户端目录、修改原文件或写回剪辑。Ctrl+Z 撤销本次会话的上一次剪辑。

Ctrl+E 可将当前选区或全程导出到新文件。性能数据导出为 Excel，充电数据导出为 CSV。演示数据会标明来源。退出前请另存需要保留的结果。导入仅支持上述 Windows 日志，分析和报表为原型功能。

## 构建

以下命令均在本目录执行。使用稳定版 Rust，保留 Cargo.lock。应用内的两枚图标已打包在 `crates/xpin-app/assets` 中，构建时不需要相邻仓库。

### Windows x64

准备 Rust MSVC、Visual Studio C++ x64 工具链，以及含 fxc.exe 和 rc.exe 的 Windows SDK。在 x64 Developer PowerShell 中运行

```powershell
.\build-windows.ps1 -Test
.\dist\XPin.exe
```

已经准备好本机专用缓存 `.build/gpui` 的工作区可以使用 `.\build-windows.ps1 -LocalTools -Offline -Test`。这份可选缓存不随源码分发。若原型正在运行，可用 `-OutputDirectory .\dist\next` 指定另一个构建目录。

### macOS

准备 Rust、Xcode 和 Metal 编译工具，在 Mac 上运行

```sh
cargo test --locked
cargo run --release --locked
```

当前已验证 Intel 和 Apple 芯片两种目标的依赖解析。macOS 原生编译和运行仍需在 Mac 上验证。

### 启动参数

| 参数 | 作用 |
| --- | --- |
| `--charge` | 打开充电工作区 |
| `--multi` | 打开性能多机视图 |
| `--records` 或 `--analysis` | 打开记录或分析页 |
| `--dark` 或 `--light` | 指定外观，默认跟随系统 |
| `--still` | 固定演示数据，适合检查布局 |
| 一个 `.jsonl` 路径 | 启动时只读载入该记录 |

## 验证与代码位置

```sh
cargo fmt --all --check
cargo clippy --locked --all-targets --all-features -- -D warnings
cargo test --locked
cargo run --locked --features snapshot -- --snapshots preview-check
```

最后一条命令需要图形环境和一个尚不存在的输出目录。它仅渲染原型自身的演示场景，检查明暗两种外观中两款产品的侧栏图标边界和透明圆角，并生成常规及窄窗口预览。日常构建不启用 snapshot。真实日志的只读回归测试默认跳过，可将明确选定的文件路径放入 `XPIN_TEST_INPUTS` 后运行 `cargo test --locked inspect_local_journal -- --ignored`。

- `crates/xpin-app/src/model.rs` 管理两个工作区、演示设备与采样。真实采集接入点是 `Timeline::append`。
- `crates/xpin-app/src/data.rs` 处理时间轴、选区、剪辑和统计。`crates/xpin-app/src/files.rs` 负责本地记录及报表。
- `crates/xpin-app/src/theme.rs`、`crates/xpin-app/src/controls.rs` 和 `crates/xpin-app/src/sidebar.rs` 提供共享视觉组件。`crates/xpin-app/src/chart.rs` 绘制图表并处理鼠标输入。
- `crates/xpin-app/src/performance.rs`、`crates/xpin-app/src/charging.rs` 和 `crates/xpin-app/src/analysis.rs` 定义页面。`crates/xpin-app/src/overlays.rs` 定义菜单和弹窗。

图标分别来自 XPinPerfTest 的 `Resources/SidebarIcon.png` 和 XPinChargeTest 的 `Assets/XPinChargeTest.iconset/icon_256x256.png`。两者统一通过 `theme::logo` 布局，充电图标按性能图标的透明内边距缩放，圆角设置在 GPUI 图片元素本身。
