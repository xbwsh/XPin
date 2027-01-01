# XPin 的 iPhone 与 iPad 采集

Windows 和 macOS 共用 Rust 原生采集程序。Windows 将 `xpin-ios.exe`、`XPin.Capture.exe` 和 `XPin.exe` 放在一起。macOS 的 `XPin.app` 包含 `XPin` 和 `xpin-ios`。只从相邻目录加载对应程序。升级时请完整解压至新目录。

## 设备识别与充电

1. 用数据线连接，解锁 iPhone 或 iPad，在手机和电脑上确认信任。Windows 使用「Apple 设备」或 iTunes，Mac 使用 Finder。
2. 点击「查找设备」。XPin 通过本机 Apple 服务读取已配对的设备，在选中的 USB 或 Wi-Fi 通道核对设备身份。需要无线连接时，先在 Apple 设备管理界面开启 Wi-Fi 同步，保持同一局域网再点击「转无线」。
3. 「充电测试」读取电量及充放电状态，无需开发者模式和映像。Windows 可额外绑定 POWER-Z 记录输入电压、电流和功率。

## Windows 连接设置

只读检测在本机运行。连接提示每次插入最多自动显示一次，选择「稍后」可继续使用其他平台。采集或暂停期间会推迟自动查找。需要安装或启动服务时，请先结束测试，再从 iOS 连接面板选择操作。

| 提示 | 处理方式 |
| --- | --- |
| 自动安装 | 通过系统 WinGet 从 Microsoft Store 获取 Apple Inc. 的 [Apple 设备](https://apps.microsoft.com/detail/9np83lwlpz9k)。需要联网。WinGet 不可用或商店需要确认时会打开官方产品页，请按提示完成安装。XPin 不代为接受协议。 |
| 启动服务 | 请求 Windows 启动已经安装的 Apple Mobile Device Service。根据系统提示确认管理员权限。服务已禁用时，请参考 [Apple 官方说明](https://support.apple.com/zh-cn/102347)。 |
| 安装驱动 | Windows 报告设备代码 18 或 28 时，可授权系统使用驱动库中已有的 Apple USB 驱动。找不到驱动时会打开 Windows 更新，请在可选更新中选择相应的 Apple 驱动。 |
| 已连接但需要信任 | 打开「Apple 设备」或 iTunes 并在手机上确认信任。驱动安装无法代替信任授权。详见 [Apple 连接排查](https://support.apple.com/zh-cn/108643)。 |

## 性能测试

- 采集通道支持 iOS 16.x 或 17.4 及以上。前者使用 Instruments 安全服务，后者使用 CoreDevice 隧道和远程服务发现。iOS 17.0 至 17.3 仍可查找设备和测试充电。
- 在手机的「设置 → 隐私与安全性」中启用开发者模式，按设备提示完成重启和确认。选择目标应用，在手机前台运行。系统应用可能限制读取。
- 已挂载开发者映像时可以直接开始。缺少映像时，在性能页点击「开发者映像 → 准备映像」。准备过程优先复用已挂载的映像，只在明确确认后联网。XPin 不会卸载其他工具挂载的映像。
- 需要时从 [DeveloperDiskImage](https://github.com/doronz88/DeveloperDiskImage) 获取对应映像。个性化映像使用仓库内的 SHA-256 清单校验，必要时通过 HTTPS 向 Apple 签发服务提交芯片、设备标识、随机数和映像信息。iOS 16 使用配套签名交给设备验证。请保持连接直到准备完成。查找设备和充电不会触发下载或签发请求。
- 帧率来自目标进程的 CoreProfile 呈现事件。帧时间戳按设备时钟分组，未验证的系统版本先核对采样布局。没有足够证据时留空。系统 CPU 来自 Sysmontap。温度和电池放电功率取决于设备是否开放诊断读数。接入外部电源时不显示整机功耗。
- 遇到连接问题请打开「连接诊断 → iOS」。已连接但无性能读数时，请核对前台应用、系统版本、开发者模式和映像。充电功能独立可用。

## 开发与验证

从新仓库根目录运行 `cargo test --locked -p xpin-ios`。采集程序的 `check` 命令返回构建版本，`devices` 只读列出设备标识，注意在分享输出前隐去标识。协议回放和模拟采集不能替代真机验证，当前版本尚未在 Mac 与 Windows 上用 iPhone 完成全链路实测。
