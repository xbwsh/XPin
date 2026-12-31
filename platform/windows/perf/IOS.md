# Windows 上的 iPhone 连接、充电与性能采集

完整版附有独立的 Python 3.12 和 pymobiledevice3。无需安装系统 Python 或额外下载 `idevice_id.exe`。只有性能采集依赖 Instruments 服务，支持 iOS 16.x 或 17.4 及以上，iOS 17.0 至 17.3 暂不支持性能采集。已检查 Windows 服务连接、协议与模拟数据，尚未在 Windows 上用 iPhone 真机完成全流程验证。

## 设备识别与充电

1. 完整解压便携包，双击运行 XPin。在设备页用支持数据传输的 USB 线连接 iPhone 或 iPad。XPin 自动检查 Apple 移动设备服务和 USB 驱动。需要设置时按提示操作，也可打开「连接诊断」点击 iOS 行。已有可用的 Apple 服务时无需再次安装。
2. 解锁手机，在手机和电脑上确认信任。设置完成后程序会自动查找。如等待较久，请重新插拔设备，点击「重新查找」。提示「缺少工具」时，请检查便携包中的 `IOSBridge.py` 和 `tools\ios` 是否完整。
3. 切换到充电测试，查看电量和供电状态。输入功率、电流、电压需要另行绑定功率计。仅充电或读取应用列表无需开发者映像。

兼容已有 Windows 版 libimobiledevice。将 `idevice_id.exe`、`ideviceinfo.exe` 及所需 DLL 放到 `tools`、PATH 或 `XPIN_TOOLS` 指向的文件夹中即可。未配置或缺少其中一个工具时可直接使用内置桥接。

## Windows 连接设置

只读检测在本机运行。连接提示每次插入最多自动显示一次，选择「稍后」可继续使用其他平台。采集或暂停期间会推迟自动查找。需要安装或启动服务时，请先结束测试，再从 iOS 连接面板选择操作。

| 提示 | 处理方式 |
| --- | --- |
| 自动安装 | 通过系统 WinGet 从 Microsoft Store 获取 Apple Inc. 的 [Apple 设备](https://apps.microsoft.com/detail/9np83lwlpz9k)。需要联网。WinGet 不可用或商店需要确认时会打开官方产品页，请按提示完成安装。XPin 不代为接受协议。 |
| 启动服务 | 请求 Windows 启动已经安装的 Apple Mobile Device Service。根据系统提示确认管理员权限。服务已禁用时，请参考 [Apple 官方说明](https://support.apple.com/zh-cn/102347)。 |
| 安装驱动 | Windows 报告设备代码 18 或 28 时，可授权系统使用驱动库中已有的 Apple USB 驱动。找不到驱动时会打开 Windows 更新，请在可选更新中选择相应的 Apple 驱动。 |
| 已连接但需要信任 | 打开「Apple 设备」或 iTunes 并在手机上确认信任。驱动安装无法代替信任授权。详见 [Apple 连接排查](https://support.apple.com/zh-cn/108643)。 |

XPin 不随包分发 Apple 服务，不会停止正在运行的服务、强制替换驱动或自动重启电脑。系统提示需要重启时，请先保存工作。

## 额外准备性能采集

在手机「设置 → 隐私与安全性」开启开发者模式，按手机提示完成启用。Windows 连接设置不会更改手机的开发者模式或自动挂载映像。

已有对应版本的开发者映像可直接使用。如需准备，先只连接一台受信任的 iPhone，在应用目录打开 PowerShell 执行以下命令。准备映像可能联网下载文件、向 Apple 请求签发并在手机上挂载。设备重启后可能需要重新操作。

```powershell
.\tools\ios\python.exe -I -B -m pymobiledevice3 mounter auto-mount
```

### 不带工具的开发版

使用 64 位 Python 3.12 在程序目录准备独立环境，XPin 会自动识别 `.venv-ios`。若需使用其他位置的解释器，可将 `XPIN_IOS_PYTHON` 设为 `python.exe` 的绝对路径。该变量优先级最高，旧配置错误时请清除。开发版挂载映像时使用对应的解释器。

```powershell
py -3.12 -m venv .venv-ios
.\.venv-ios\Scripts\python.exe -m pip install pymobiledevice3==11.85.0
```

## 采集与数据口径

点击「查找设备」选择 iPhone，读取应用列表并选中 Bundle ID，也可以手工填写。打开对应应用，保持画面动态和前台运行，再开始测试。USB 和 Wi-Fi 各自使用已授权的 usbmux 通道。无线测试依赖系统已开启 Wi-Fi 同步并且工具能列出该网络设备。iOS 17.4 及以上通过进程内用户态隧道访问该台手机的开发者服务。

- 帧率来自 CoreProfile V2 中归属于所选 PID 的呈现事件。程序核对线程归属、前台状态与设备时钟，预热时至少验证两个有效窗口。切后台、进程变化或追踪丢包后重新核验。缺失字段、无有效呈现事件时保留空值，不会拿整机刷新率补齐。1% Low 使用实际帧间隔。
- CPU 使用 Sysmontap 的整机总负载除以 CPU 数。功耗使用电池侧电压与瞬时电流估算，外接供电、充电中或状态不明时留空。电池诊断权限及字段由系统决定。
- 如果能读取应用但采集超时，请检查开发者模式、映像和 USB 连接，关闭正在使用 Instruments 追踪的其他程序。通道中断后请停止并重新开始测试。

## 离线测试

在完整版应用目录运行 `.\tools\ios\python.exe -I -B IOSBridge.py --check` 检查依赖加载，正常会返回 `{"Ready":true}`。使用 `--self-test` 可验证模拟帧记录、进程隔离与电池功率。两项检查都不访问手机。
