# Windows 便携包的设备工具

完整包可离线查找 Android、鸿蒙和 iOS 设备。保留本目录结构，不需要将这些工具加入全局 PATH。

- `platform-tools` 取自 [Google Android SDK Platform-Tools 37.0.3](https://developer.android.com/tools/releases/platform-tools)。包含 Android Debug Bridge、两份 Windows USB 运行库、版本信息和[原始许可声明](platform-tools/NOTICE.txt)。源代码见 [AOSP ADB](https://android.googlesource.com/platform/packages/modules/adb/) 和 [Windows USB 接口](https://android.googlesource.com/platform/development/+/refs/heads/main/host/windows/usb/)。XPin 默认使用内置客户端，指定其他客户端时可设置 `XPIN_ADB` 为 `adb.exe` 的绝对路径。

- `openharmony` 来自 [OpenHarmony 6.0 Release SDK](https://repo.huaweicloud.com/openharmony/os/6.0-Release/) 的 Windows 工具链。HDC 3.2.0b 和 libusb 1.0.28 的声明见 [NOTICE.txt](openharmony/NOTICE.txt)。对应源码见 [HDC](https://gitee.com/openharmony/developtools_hdc/tree/OpenHarmony-6.0-Release) 与 [libusb](https://gitee.com/openharmony/third_party_libusb/tree/OpenHarmony-6.0-Release)。如需厂商版本，使用 [DevEco Studio 或命令行工具](https://developer.huawei.com/consumer/cn/doc/harmonyos-guides/hdc/) 的 HDC，并在启动前通过 XPIN_HDC 指定 hdc.exe 的绝对路径。
- `xpin-ios.exe` 位于工具目录上一级，随 XPin 从 `crates/xpin-ios` 构建。两端的原生 iOS 采集均使用 [idevice 0.1.68](https://crates.io/crates/idevice/0.1.68)。参阅[许可声明](../MIT-Jackson-Coxson.txt)。
- Apple 移动设备服务和 USB 驱动由系统或厂商提供。首次接入 iPhone 时，XPin 检测连接状态。经确认后，缺少的组件从 [Microsoft Store](https://apps.microsoft.com/detail/9np83lwlpz9k) 安装，驱动修复使用 Windows 驱动库或系统更新。详见 [iOS 指南](../IOS.md)。性能采集需另行准备开发者模式和映像。
