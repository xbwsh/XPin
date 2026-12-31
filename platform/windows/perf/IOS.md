# Windows 上的 iPhone 性能采集

此功能为可选的实验性支持。采集程序使用 Windows 版 Python 和 pymobiledevice3，适用于能提供 Instruments 服务的 iOS 16.x 或 17.4 及以上设备。iOS 17.0 至 17.3 的开发者连接方式暂未接入。已做协议和模拟数据测试，尚未在 Windows 上用真机验证。Android 和 HarmonyOS 测试无需安装以下依赖。

## 准备

1. 安装 Apple Devices 或含 Apple Mobile Device Service 的桌面版 iTunes。用 USB 连接手机，解锁并确认信任电脑。准备 Windows 版 libimobiledevice，将 `idevice_id.exe`、`ideviceinfo.exe` 及其所需 DLL 放到 XPin 的 `tools` 子目录、PATH 或 `XPIN_TOOLS` 指向的文件夹中。
2. 在手机「设置 → 隐私与安全性」开启开发者模式，按手机提示完成启用。采集程序不会替你更改手机设置、安装驱动或申请管理员权限。
3. 安装 64 位 Python 3.12。进入解压后的应用目录，在 PowerShell 中创建隔离环境，安装匹配的依赖并指定解释器。此处的环境变量只对当前 PowerShell 和从它启动的进程生效。

```powershell
py -3.12 -m venv .venv-ios
$env:XPIN_IOS_PYTHON = (Resolve-Path .\.venv-ios\Scripts\python.exe).Path
& $env:XPIN_IOS_PYTHON -m pip install pymobiledevice3==11.85.0
```

4. 确保手机上已挂载对应版本的 Apple 开发者映像。已有映像可以直接使用。如需准备，可在连接单台受信任的 iPhone 后手动执行下面的命令。准备映像时可能需要联网下载文件、向 Apple 请求签发并在手机上挂载，重启手机后可能需要重新操作。应用本身不会自动挂载或卸载。

```powershell
& $env:XPIN_IOS_PYTHON -m pymobiledevice3 mounter auto-mount
```

5. 保持 `IOSBridge.py` 与应用程序在同一目录，用同一 PowerShell 启动 `.\XPin.exe`。如需双击启动，可在 Windows 用户环境变量中持久设置 `XPIN_IOS_PYTHON`，或将装有上述依赖的 `python.exe` 加入 PATH。

## 采集与数据口径

点击「查找设备」选择 iPhone，读取应用列表并选中 Bundle ID，也可以手工填写。打开对应应用，保持画面动态和前台运行，再开始测试。USB 和 Wi-Fi 各自使用已授权的 usbmux 通道。无线测试依赖系统已开启 Wi-Fi 同步并且工具能列出该网络设备。iOS 17.4 及以上通过进程内用户态隧道访问该台手机的开发者服务。

- 帧率来自 CoreProfile V2 中归属于所选 PID 的呈现事件。程序核对线程归属、前台状态与设备时钟，预热时至少验证两个有效窗口。切后台、进程变化或追踪丢包后重新核验。缺失字段、无有效呈现事件时保留空值，不会拿整机刷新率补齐。1% Low 使用实际帧间隔。
- CPU 使用 Sysmontap 的整机总负载除以 CPU 数。功耗使用电池侧电压与瞬时电流估算，外接供电、充电中或状态不明时留空。电池诊断权限及字段由系统决定。
- 如果找不到设备，请先检查信任、驱动和 libimobiledevice 路径。如果能读取应用但采集超时，请检查开发者模式、映像和 USB 连接，关闭正在使用 Instruments 追踪的其他程序。通道中断后请停止并重新开始测试。

## 离线测试

在应用目录运行 `python -B IOSBridge.py --self-test` 验证模拟帧记录、进程隔离与电池功率。此测试不需要手机或第三方库。C# 侧 JSON 字段与重复时间戳检查已包含在 Windows 构建的 `-Test` 中。
