# XPin

XPin 在同一款桌面应用中提供性能和充电测试。两个工作区共用设备列表、图表和记录处理代码，可独立开始、暂停和结束。切换工作区不会中断采集。

`main` 保存统一 GPUI 原型基线。日常开发在 `dev` 进行。本仓库可独立构建，原有 XPinCore、XPinPerfTest、XPinChargeTest 无需放在相邻目录。

## Windows 快速开始

1. 将完整的 `XPin-Windows-x64.zip` 解压到新目录。保持 `XPin.exe`、`XPin.Capture.exe`、`xpin-ios.exe` 和 `tools` 在同一目录。运行环境为 Windows 10/11 x64、Direct3D 11、.NET Framework 4.8 和 Microsoft Visual C++ x64 运行库。
2. 完整版内置 Android ADB、鸿蒙 HDC 和 Rust 原生 iOS 采集程序，无需另装 Android SDK、DevEco Studio 或脚本运行环境。接入 iPhone 或 iPad 后，XPin 会自动检查 Windows 的 Apple 服务和 USB 驱动。也可打开「连接诊断」点击 iOS 行查看详情。
3. 用 USB 连接设备并在设备上允许调试或信任电脑。打开 `XPin.exe`，按需点击「查找设备」。同一台设备的 USB 和 Wi-Fi 连接会合并。
4. 在性能页选择应用或填写包名。Android 和鸿蒙上也可以打开待测应用后直接点击「开始采集」，自动识别前台应用。点击左下角切换到充电测试。充电页的开始、暂停和结束可控制多台已连接设备。
5. 点击「停止采集」或「结束测试」查看本地记录。退出应用会停止后台采集。演示模式仅在使用 `--demo` 时启用。

| 平台或选件 | 环境与读数 |
| --- | --- |
| Android | 已内置 ADB。请在手机开发者选项中打开 USB 调试，连接数据线，解锁手机并允许此电脑调试。通过 SurfaceFlinger 采集呈现帧，支持选择图层、读图形增强状态、CPU、电量和电池温度。 |
| HarmonyOS | 内置 OpenHarmony HDC，也支持 DevEco SDK。请在手机上启用 USB 调试并确认授权。通过 RenderService 读取目标应用帧，并读取设备电池服务和 CPU。 |
| iOS | 缺少 Apple 服务时点击「自动安装」，已有可用服务时直接解锁并信任电脑。Windows 与 macOS 共用 `xpin-ios`。查找设备、读取电量无需开发者映像。性能采集为实验性支持，详见 [iOS 指南](platform/windows/perf/IOS.md) 或便携包中的 `IOS.md`。 |
| USB 功率计 | 支持 POWER-Z KM003C 和 WinUSB 驱动。每台手机可绑定一个仪表。未绑定时记录设备可提供的电量与温度，功率、电流、电压留空。 |
| 红外热像 | C200 Pro 的 USB 相机模式和支持 DirectShow 的 `ffmpeg.exe`。在「热像」中主动选择预览或录制，关闭面板即停止。录制保存原始温度矩阵和 CSV，时间轴独立于手机测试。 |

### 连接诊断

- 「可用 · 未连接」表示已成功查询该平台，目前没有可用的手机。「缺少工具」表示程序或依赖缺失。「连接异常」表示工具已运行但服务、驱动或调用异常。按下「重新查找」可原地更新结果。
- Android 默认显示「内置 ADB」。保持 `tools\platform-tools` 中的 `adb.exe`、`AdbWinApi.dll` 和 `AdbWinUsbApi.dll` 同版本且同目录。电脑未识别 USB 设备时，请检查数据线、调试授权和[厂商 USB 驱动](https://developer.android.com/studio/run/oem-usb)。已有 ADB 服务时会先核对协议版本，不兼容时保留现有连接。需要指定其他版本时，可在启动前设置 `XPIN_ADB` 为可执行文件的绝对路径。随后依次查找 `XPIN_TOOLS`、内置工具、PATH 和 Android SDK。
- 鸿蒙缺少 HDC 时，请确认 `tools\openharmony\hdc.exe` 和 `libusb_shared.dll` 同在。也可将 DevEco SDK 的整个 `toolchains` 文件夹放进 `tools`。有多个 SDK 时，启动前设置 `XPIN_HDC` 为所需 `hdc.exe` 的绝对路径。XPin 还检查 PATH、`HDC_SDK_PATH`、`DEVECO_SDK_HOME`、`OHOS_SDK_HOME` 及常用的 DevEco 安装位置。串口 `UART Ready` 不会被当作手机。
- iOS 连接面板会按实际情况提供「自动安装」「启动服务」或「安装驱动」。点击后才执行操作。XPin 优先通过 Microsoft Store 安装 [Apple 设备](https://apps.microsoft.com/detail/9np83lwlpz9k)，修复 USB 驱动时优先使用 Windows 本机驱动库。商店登录、许可、管理员授权和可选更新可能需要手动确认。完成后 XPin 会重新查找。遇到「缺少工具」时，请确认 `xpin-ios.exe` 与 `XPin.Capture.exe` 在同一目录。
- ADB 与 HDC 可使用程序旁的 `tools` 文件夹、`PATH` 或环境变量 `XPIN_TOOLS` 指向的绝对目录。其他厂商驱动和热像录制所需的 FFmpeg 按需另行准备。各项读数取决于系统版本、权限和运行状态。

### 无线连接与设备缓存

- 在设备卡片选择「转无线」。优先复用已授权的 Wi-Fi 连接，核对同一设备的身份。若必须重启调试服务并打开 5555 端口，应用会再次请求确认。只在可信网络使用。切回 USB 后请按需在手机上关闭无线调试。
- 「手动连接」支持 Android 和鸿蒙的 IPv4 地址与端口。Android 首次配对时输入配对地址、空格和六位配对码，成功后使用无线调试主页面的连接端口。iOS 通过已配对的 Wi-Fi 同步连接。
- Android 默认直接采样。带缓存组件的版本可在选择应用后的「FPS 图层」面板启用设备缓存。启动时会向已授权设备的临时目录上传采样组件，无需安装 APK。正常结束时清理，断连后设备进程会自行超时退出。缓存最多保留 120 个采样点，恢复连接时核对设备和会话再补录。暂停或停止会结束当前缓存段。

### 指标与记录

- 帧率取自应用实际呈现时间戳。开始或恢复时先建立基线，首批可能没有帧。可读取的静止画面可能显示 0 FPS，缺测显示「—」。1% Low 至少需要 100 个有效帧间隔，0.1% Low 需要 1,000 个。剪辑和选区按保留的间隔重算。
- 性能页的整机功耗根据电池放电估算。外接供电、正在充电或来源不明时留空。充电页的平均输入功率和输入电能按功率计时间戳进行梯形积分，跳过暂停、剪辑断点和超过 1.5 秒的采样间隙。
- 新记录从首个有效读数起逐行写入本地。Windows 使用 `%LOCALAPPDATA%\XPin\sessions`，macOS 使用 `~/Library/Application Support/XPin/sessions`。可通过 `XPIN_DATA_DIR` 指定其他根目录。启动自动载入最近 20 个日志中合计不超过 32 MB 的记录。点击「连接诊断 → 记录目录」可定位文件。
- Ctrl+O 支持只读导入原 Windows 客户端或 XPin 的 JSONL 记录，单个文件上限 128 MB。兼容原有 `.jsonl.edits` 剪辑信息。应用不会扫描旧客户端目录。移除列表项或剪辑曲线不会改写磁盘上的原始日志。
- 拖动图表框选，右键打开操作菜单，滚轮缩放，Shift 拖动平移，双击还原。Ctrl+Z 撤销剪辑。Ctrl+E 将选区或全程另存为 Excel（性能）或 CSV（充电）。剪辑和显示设置仅在本次窗口中保留。「分析」支持最多 5 份同一类型记录对比。

## 源码与构建

```powershell
git switch dev
.\build-windows.ps1 -Test
.\dist\XPin.exe
```

使用稳定版 Rust MSVC、Visual Studio C++ x64 工具链和包含 fxc.exe、rc.exe 的 Windows SDK。在 x64 Developer PowerShell 中执行。脚本使用 Windows 自带的 .NET Framework C# 编译器，输出 `dist\XPin-Windows-x64.zip`。可用 `-OutputDirectory` 指定空目录。

默认构建完整便携包，构建脚本使用 PowerShell、.NET ZIP 库、curl.exe 和 tar.exe。首次需要联网下载 [Android Platform-Tools](https://developer.android.com/tools/releases/platform-tools) 和 [OpenHarmony 6.0 SDK](https://repo.huaweicloud.com/openharmony/os/6.0-Release/)（约 2.3 GiB）。脚本校验 SHA-256，缓存放在 `.build/devices`。Android 和鸿蒙只打包 ADB、HDC、所需 USB 库及说明文件，iOS 采集程序和前端从同一个 Cargo 工作区构建。缓存齐备后可加 `-Offline`。快速开发可用 `-WithDeviceTools:$false` 生成省略 ADB 和 HDC、保留 iOS 采集的 `XPin-Windows-x64-dev.zip`，不会覆盖完整压缩包。工具来源见 [组件说明](platform/windows/DEVICE-TOOLS.md)。

Android 缓存组件的构建依赖 JDK 17+、Android SDK Platform 26+ 与包含 D8 的 Build Tools。可设置 `JAVA_HOME`、`ANDROID_HOME` 或 `ANDROID_SDK_ROOT`。缺少工具时自动构建直接采样版，也可传入 `-DirectOnly`。只有本地已经准备好 `.build/gpui` 工具链缓存时才使用 `-LocalTools -Offline`。

### macOS

在 Mac 上准备 Rust 和 Xcode 命令行工具，从仓库根目录运行以下命令。脚本构建当前架构的本地应用包，将 GPUI 前端与原生采集程序放在一起。也可使用 `cargo build --locked --release --workspace --features gpui_platform/runtime_shaders` 后运行 `target/release/XPin`。

```sh
sh ./build-macos.sh
open dist/XPin.app
```

macOS 默认启用 iPhone 和 iPad 实机模式。用 Finder 确认信任，点击「查找设备」。USB 与 Wi-Fi 使用同一个配对身份。性能页的「开发者映像」可按需准备映像。使用 `--demo` 可切换到内存演示。Android、鸿蒙、POWER-Z 和 C200 Pro 目前仅在 Windows 统一版接入。Mac 实机采集仍待验证。

### 开发检查

```sh
cargo fmt --all --check
cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
cargo test --locked --workspace
cargo run --locked -p xpin-gpui --features snapshot -- --snapshots preview-check
```

Windows 的 `-Test` 还会运行采集器自测、设备身份与无线切换测试、热像归档测试，以及使用隔离设备工具的跨进程测试。iOS 测试覆盖 USB 和 Wi-Fi 连接、信任状态、连续电量、开发者服务诊断、帧间隔和日志回放。渲染检查需要可用的图形环境和未创建的输出目录，不访问真实设备。可用 `XPIN_TEST_INPUTS` 明确指定本地样本，再执行 `cargo test --locked -p xpin-core inspect_local_journal -- --ignored` 做只读回放。

| 位置 | 职责 |
| --- | --- |
| `crates/xpin-app` | GPUI 窗口、性能和充电页面、图表、记录对比和设备操作 |
| `crates/xpin-core` | 采样模型、帧与能量统计、剪辑、JSONL 读取和报表 |
| `crates/xpin-device` | 启动与回收本地采集进程，通过标准输入输出收发事件 |
| `crates/xpin-ios` | 两端共用的 Rust 设备发现、应用列表、充电、开发者映像、Instruments 与 CoreProfile 采集，以及 Mac 的本地会话管理 |
| `platform/windows` | Windows 多平台采集宿主、iOS 进程通信、Android 采样组件和仪器支持 |

使用 `XPin.exe --diagnostics` 可直接打开「连接诊断」。其他启动参数包括 `--charge`、`--multi`、`--records`、`--analysis`、`--dark`、`--light`、`--demo`、`--still`（冻结演示数据），也可直接传入一个 JSONL 路径。两个产品图标沿用 XPinPerfTest 和 XPinChargeTest 的原始资源，统一在 GPUI 中处理边距和圆角。
