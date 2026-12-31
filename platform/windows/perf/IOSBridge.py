"""Windows-only iOS bridge. One process and one selected usbmux transport per session."""
import asyncio
import contextlib
import json
import math
import os
import re
import struct
import sys
import threading
import time
from collections import deque


def emit(**message):
    print(json.dumps(message, ensure_ascii=True, allow_nan=False, separators=(",", ":")), flush=True)


def valid_number(v):
    return type(v) in (int, float) and math.isfinite(v)


def battery_values(info):
    """Match ios/src/power.rs. Never label charger input as device consumption."""
    output = {}
    if not info:
        return output
    level, temp = info.get("CurrentCapacity"), info.get("Temperature")
    if valid_number(level) and 0 <= level <= 100 and info.get("MaxCapacity") == 100:
        output["Battery"] = level
    if valid_number(temp) and -4000 <= temp <= 10000:
        output["Temperature"] = temp / 100
    current, voltage = info.get("InstantAmperage"), info.get("Voltage")
    if type(current) is int and current >= 1 << 63:
        current -= 1 << 64
    if (info.get("ExternalConnected") in (False, 0) and info.get("IsCharging") in (False, 0)
            and valid_number(current) and -30000 <= current <= 0
            and valid_number(voltage) and 1000 <= voltage <= 20000):
        output["Power"] = -current * voltage / 1e6
    return output


class Frames:
    """CoreProfile V2 subset from ios/src/frames.rs, with an always-on layout probe."""

    def __init__(self):
        self.pid = None
        self.threads = {}
        self.remainder = b""
        self.started = False
        self.failed = False
        self.reset()

    def reset(self):
        self.pending = deque()
        self.proof = None
        self.verified = False
        self.previous = None
        self.last_end = None

    def select(self, pid):
        if self.pid != pid:
            self.reset()
            self.pid = pid

    def stackshot(self, data):
        pos, pid, stack = 0, None, []
        while pos + 16 <= len(data):
            tag, size, tid = struct.unpack_from("<IIQ", data, pos)
            pos += 16
            if pos + size > len(data):
                raise ValueError("incomplete stackshot")
            if tag == 0x13 and size >= 4:
                kind = struct.unpack_from("<I", data, pos)[0]
                stack.append(kind)
                if kind == 0x903:
                    pid = None
                if kind == 0x904 and pid:
                    self.threads[tid] = pid
            elif tag == 0x14 and stack and stack.pop() == 0x903:
                pid = None
            elif tag == 0x905 and size >= 88:
                pid = struct.unpack_from("<I", data, pos + 84)[0]
            pos += size

    def put(self, data):
        # pump_kdbuf_chunks calls put synchronously on the event loop.
        if data is None or isinstance(data, Exception):
            self.failed = True
            return
        if not data or data.startswith(b"bplist"):
            return
        if data.startswith(struct.pack("<I", 0x59A25807)):
            self.stackshot(data)
            return
        if data.startswith(struct.pack("<I", 0x55AA0200)):
            end = 288 + struct.unpack_from("<I", data, 4)[0] * 32
            aligned = (end + 4095) & ~4095
            if aligned > len(data) or not data[20] & 1:
                raise ValueError("unsupported trace header")
            if self.started:
                self.reset()
                self.threads.clear()
            for pos in range(288, end, 32):
                tid, pid = struct.unpack_from("<QI", data, pos)
                self.threads[tid] = pid
            self.started, self.remainder = True, b""
            data = data[aligned:]
        if not self.started:
            raise ValueError("unsupported trace version")
        data = self.remainder + data
        end = len(data) // 64 * 64
        self.remainder = data[end:]
        for pos in range(0, end, 64):
            arg1, arg2, stamp, tid, debug = struct.unpack_from("<QQd8xQI", data, pos + 8)
            kind = debug & ~3
            if kind == 0x07000004:
                self.threads[arg1] = arg2
            elif kind in (0x07000008, 0x07000010):
                self.threads[tid] = arg1
            elif kind == 0x07020008:
                self.reset()
            elif debug == 0x31CA0145 and self.pid and self.threads.get(tid) == self.pid:
                if math.isfinite(stamp) and stamp > 0 and (not self.pending or stamp > self.pending[-1]):
                    if len(self.pending) >= 8192:
                        self.reset()
                    self.pending.append(stamp)

    def sample(self, end, foreground):
        if self.failed or not foreground or not end:
            self.reset()
            return {"Note": "未取得应用呈现帧，请检查前台应用及 iOS 追踪服务"}
        if (self.last_end is not None and not 0 < end - self.last_end <= 2) or (
                self.pending and (self.pending[0] < end - 12 or self.pending[-1] > end + 12)):
            self.reset()
        start, self.last_end = self.last_end, end
        stamps = []
        while self.pending and self.pending[0] <= end:
            t = self.pending.popleft()
            if start is not None and t > start:
                stamps.append(t)
        if not stamps:
            self.previous = self.proof = None
            return {"Note": "等待目标应用呈现帧"}
        times = ([self.previous] if self.previous else []) + stamps
        intervals = [(b - a) * 1000 for a, b in zip(times, times[1:])]
        if any(dt < 1 for dt in intervals):
            self.reset()
            return {"Note": "iOS 帧时间戳异常，重新核验"}
        if not self.verified:
            if self.proof:
                last, count = self.proof
                self.verified = (min(count, len(stamps)) >= 3 and count + len(stamps) >= 12 and
                                 abs((stamps[-1] - last) - (end - start)) < 0.5)
            self.proof = stamps[-1], len(stamps)
            return {"Note": "正在核验应用呈现帧的设备时钟"}
        self.previous = times[-1]
        output = {"FrameMs": intervals}
        if intervals and sum(intervals) >= 750:
            output["Fps"] = len(intervals) * 1000 / sum(intervals)
        return output


async def trace(dvt, frames):
    from pymobiledevice3.services.dvt.instruments.core_profile_session_tap import CoreProfileSessionTap

    try:
        filters = {0x31CA0000, 0x07000000, 0x07020000}
        async with CoreProfileSessionTap(dvt, {}, filters, sample_callstacks=False) as tap:
            await tap.pump_kdbuf_chunks(frames)
    except Exception:
        frames.failed = True


async def batteries(phone, queue):
    from pymobiledevice3.services.diagnostics import DiagnosticsService

    try:
        async with DiagnosticsService(phone) as client:
            last = None
            while True:
                data = await asyncio.wait_for(client.get_battery(), 4)
                stamp = (data or {}).get("UpdateTime")
                if not stamp or stamp != last:
                    queue.append((time.monotonic(), battery_values(data)))
                    last = stamp
                await asyncio.sleep(1)
    except Exception:
        pass  # A device may grant access to DVT but deny Diagnostics Relay.


async def stream(phone, provider, bundle):
    from pymobiledevice3.services.dvt.instruments.dvt_provider import DvtProvider
    from pymobiledevice3.services.dvt.instruments.device_info import DeviceInfo
    from pymobiledevice3.services.dvt.instruments.process_control import ProcessControl
    from pymobiledevice3.services.dvt.instruments.sysmontap import Sysmontap

    async with DvtProvider(provider) as dvt, ProcessControl(dvt) as control:
        async with DeviceInfo(dvt) as info:
            clock = await info.mach_time_info()
            tick = float(clock[1]) / float(clock[2]) / 1e9
            attrs = [a for a in await info.sysmon_process_attributes()
                     if a in ("pid", "isForeground", "cpuUsage", "machSyscalls", "unixSyscalls")]
            system = await info.sysmon_system_attributes()
        if "pid" not in attrs or not math.isfinite(tick) or tick <= 0:
            raise ValueError("iOS 未提供进程标识或设备时钟")
        frames = Frames()
        queue = deque(maxlen=8)
        tasks = [asyncio.create_task(trace(dvt, frames)), asyncio.create_task(batteries(phone, queue))]
        try:
            async with Sysmontap(dvt, attrs, list(system), interval_ms=1000) as monitor:
                base = previous = cpu = None
                warm = False
                async for row in monitor:
                    if not isinstance(row, dict):
                        continue
                    load = (row.get("SystemCPUUsage") or {}).get("CPU_TotalLoad")
                    count = row.get("CPUCount")
                    if valid_number(load) and valid_number(count) and count > 0:
                        cpu = min(100, max(0, load / count)) if warm else None
                        warm = True
                    if "Processes" not in row:
                        continue
                    captured, cpu = cpu, None
                    end = row.get("EndMachAbsTime")
                    if not valid_number(end) or end <= 0:
                        continue
                    end *= tick
                    if previous is not None and end <= previous:
                        continue
                    previous = end
                    if base is None:
                        base = time.monotonic() - end
                    pid = await control.process_identifier_for_bundle_identifier(bundle)
                    frames.select(pid if type(pid) is int and pid > 0 else None)
                    foreground = False
                    for data in row["Processes"].values():
                        entry = dict(zip(attrs, data))
                        if frames.pid and entry.get("pid") == frames.pid:
                            foreground = entry.get("isForeground") is True
                            break
                    # Allow the just-ended CoreProfile update to arrive. Device time,
                    # never arrival order, determines which frames belong to this row.
                    await asyncio.sleep(0.20)
                    result = frames.sample(end, foreground)
                    if not frames.pid:
                        result["Note"] = "请在手机上打开所选应用"
                    values = {}
                    while queue and queue[0][0] <= base + end:
                        at, reading = queue.popleft()
                        if base + end - at <= 1.5:
                            values = reading
                    emit(DeviceSeconds=end + base - START, Cpu=captured, **result, **values)
        finally:
            for task in tasks:
                task.cancel()
            await asyncio.gather(*tasks, return_exceptions=True)


def canonical_udid(value):
    if not isinstance(value, str):
        return None
    if re.fullmatch(r"[a-fA-F0-9]{40}", value):
        return value.lower()
    match = re.fullmatch(r"([a-fA-F0-9]{8})-?([a-fA-F0-9]{16})", value)
    return "-".join(match.groups()).upper() if match else None


def device_routes(devices):
    routes = {"Usb": [], "Network": []}
    for device in devices:
        transport = {"USB": "Usb", "Network": "Network"}.get(device.connection_type)
        serial = canonical_udid(device.serial)
        if transport and serial and serial not in routes[transport]:
            routes[transport].append(serial)
    return routes


def charge_values(fields):
    if not isinstance(fields, dict):
        raise ValueError("iOS 未提供电池状态，请解锁并检查信任。")
    level = fields.get("BatteryCurrentCapacity", fields.get("CurrentCapacity"))
    result = {}
    if type(level) is int and 0 <= level <= 100:
        result["Battery"] = level
    for key, value in (("External", fields.get("ExternalConnected")),
                       ("Charging", fields.get("BatteryIsCharging", fields.get("IsBatteryCharging")))):
        if type(value) in (int, bool) and value in (0, 1):
            result[key] = bool(value)
    return result


async def charge(phone):
    emit(Ready=True)
    while (await asyncio.to_thread(sys.stdin.readline)).strip().lstrip("\ufeff") == "read":
        fields = await asyncio.wait_for(phone.get_value(domain="com.apple.mobile.battery"), 3)
        emit(**charge_values(fields))


def check_dependencies():
    # Exercise Windows' native libraries and the actual DVT import paths at
    # packaging time. No device connection, pairing or tunnel is created.
    from pymobiledevice3.usbmux import list_devices
    from pymobiledevice3.lockdown import create_using_usbmux
    from pymobiledevice3.services.installation_proxy import InstallationProxyService
    from pymobiledevice3.services.diagnostics import DiagnosticsService
    from pymobiledevice3.services.mobile_image_mounter import MobileImageMounterService
    from pymobiledevice3.services.dvt.instruments.dvt_provider import DvtProvider
    from pymobiledevice3.services.dvt.instruments.core_profile_session_tap import CoreProfileSessionTap
    from pymobiledevice3.services.dvt.instruments.device_info import DeviceInfo
    from pymobiledevice3.services.dvt.instruments.process_control import ProcessControl
    from pymobiledevice3.services.dvt.instruments.sysmontap import Sysmontap
    from pymobiledevice3.remote.userspace_tunnel import UserspaceRsdTunnel, TunnelProvider
    from pymobiledevice3.remote.tunnel_service import CoreDeviceTunnelProxy
    emit(Ready=True)


async def performance_note(phone):
    """Read-only preflight. Restricted or slow services must not hide a charging device."""
    try:
        major, minor = map(int, phone.product_version.split(".")[:2])
        if major < 16 or (major == 17 and minor < 4):
            return "性能采集支持 iOS 16.x 或 17.4 及以上，仍可使用充电测试。"
        if not await phone.get_developer_mode_status():
            return "性能采集需在「设置 → 隐私与安全性」中打开开发者模式。"
        from pymobiledevice3.services.mobile_image_mounter import MobileImageMounterService
        async with MobileImageMounterService(phone) as mounter:
            if not await mounter.is_image_mounted("Developer" if major == 16 else "Personalized"):
                return "尚未挂载开发者映像。请按 IOS.md 准备后再开始性能采集。"
    except Exception:
        # Some systems allow Instruments but deny image queries.
        return None
    return None


async def run(action, serial=None, transport=None, bundle=None):
    from importlib.metadata import version, PackageNotFoundError
    try:
        if version("pymobiledevice3") != "11.85.0":
            raise ImportError("需要 pymobiledevice3==11.85.0")
    except PackageNotFoundError:
        raise ImportError("缺少 pymobiledevice3==11.85.0") from None
    if action == "--check":
        check_dependencies()
        return
    if action == "devices":
        from pymobiledevice3.usbmux import list_devices
        devices = await asyncio.wait_for(list_devices(), 5)
        emit(**device_routes(devices))
        return
    if canonical_udid(serial) is None or transport not in ("USB", "Network"):
        raise ValueError("无效的 iOS 设备标识或连接方式。")
    # pymobiledevice3 compares the mux serial case-sensitively. Keep its
    # spelling for the actual transport and compare normalized identities.
    from pymobiledevice3.usbmux import list_devices
    from pymobiledevice3.lockdown import create_using_usbmux
    selected = next((d for d in await list_devices() if d.connection_type == transport
                     and canonical_udid(d.serial) == canonical_udid(serial)), None)
    if selected is None:
        raise ValueError("所选的 iOS 连接已断开，请重新查找。")

    async with await create_using_usbmux(serial=selected.serial, connection_type=transport, autopair=False) as phone:
        if not phone.paired:
            raise ValueError("请解锁设备，在「Apple 设备」或 iTunes 中确认信任这台电脑，再重新查找。")
        if canonical_udid(phone.udid) != canonical_udid(serial):
            raise ValueError("iOS 设备身份发生变化，请重新查找。")
        if action in ("info", "status"):
            name = phone.all_values.get("DeviceName") or await phone.get_value(key="DeviceName")
            note = None
            if action == "status":
                with contextlib.suppress(TimeoutError):
                    note = await asyncio.wait_for(performance_note(phone), 2)
            emit(Name=name if isinstance(name, str) and name.strip() else "iPhone / iPad", Note=note)
            return
        if action == "charge":
            await charge(phone)
            return
        from pymobiledevice3.services.installation_proxy import InstallationProxyService
        async with InstallationProxyService(phone) as proxy:
            apps = await proxy.get_apps(bundle_identifiers=[bundle] if bundle else None)
        if action == "apps":
            emit(Apps=sorted(k for k in apps if re.fullmatch(r"[a-zA-Z0-9][a-zA-Z0-9.-]{0,254}", k)))
            return
        if action != "sample" or not bundle or bundle not in apps:
            raise ValueError("未找到指定应用，请重新加载应用列表")
        major, minor = map(int, phone.product_version.split(".")[:2])
        if major < 16 or (major == 17 and minor < 4):
            raise ValueError("此采集方式需 iOS 16.x 或 17.4 以上")
        if major == 16:
            await stream(phone, phone, bundle)
            return
        from pymobiledevice3.remote.userspace_tunnel import UserspaceRsdTunnel, TunnelProvider
        from pymobiledevice3.remote.tunnel_service import CoreDeviceTunnelProxy

        async def selected_device():
            return TunnelProvider(await CoreDeviceTunnelProxy.create(phone))

        async with UserspaceRsdTunnel(provider_factory=selected_device) as rsd:
            if canonical_udid(rsd.udid) != canonical_udid(serial):
                raise ValueError("iOS 开发者通道的设备身份不符")
            await stream(phone, rsd, bundle)


async def main():
    # The desktop app owns stdin. EOF closes the tap even if the UI exits abruptly.
    loop = asyncio.get_running_loop()
    task = asyncio.create_task(run(*sys.argv[1:]))

    def wait_for_stop():
        os.read(sys.stdin.fileno(), 1)
        with contextlib.suppress(RuntimeError):
            loop.call_soon_threadsafe(task.cancel)

    if sys.argv[1] == "sample":
        threading.Thread(target=wait_for_stop, daemon=True).start()
    with contextlib.suppress(asyncio.CancelledError):
        await task


def self_test():
    """Synthetic V2 data, no external tools, DVT services, or connected device."""
    header = bytearray(4096)
    struct.pack_into("<II12xI", header, 0, 0x55AA0200, 2, 1)
    struct.pack_into("<QI", header, 288, 10, 101)
    struct.pack_into("<QI", header, 320, 11, 102)
    frames = Frames()
    frames.select(101)
    frames.put(bytes(header))
    assert "Fps" not in frames.sample(10, True)
    for end in range(11, 15):
        packet = b"".join(struct.pack("<24xd8xQI12x", end - 1 + i / 50, tid, 0x31CA0145)
                          for i in range(1, 51) for tid in (11, 10))
        frames.put(packet[:197])
        frames.put(packet[197:])
        result = frames.sample(end, True)
        if end < 13:
            assert "FrameMs" not in result
        else:
            assert abs(result["Fps"] - 50) < 0.01
            assert len(result["FrameMs"]) == (49 if end == 13 else 50)
    frames.select(103)
    frames.put(packet)
    assert not frames.pending
    assert "Fps" not in frames.sample(15, False)
    source = {"InstantAmperage": (1 << 64) - 1000, "Voltage": 3800, "Temperature": 3100,
              "ExternalConnected": False, "IsCharging": False}
    assert battery_values(source) == {"Power": 3.8, "Temperature": 31}
    source["ExternalConnected"] = True
    assert "Power" not in battery_values(source)
    print("PASS iOS V2 PID ownership, fragmented records, warm-up, frame times and discharge")


if __name__ == "__main__" and sys.argv[1:] == ["--self-test"]:
    self_test()
elif __name__ == "__main__":
    START = time.monotonic()
    try:
        asyncio.run(main())
    except ImportError as exc:
        emit(Missing=True, Error="请完整解压 tools\\ios 或按 IOS.md 准备环境。 " + str(exc)[:120])
    except ValueError as exc:
        emit(Error=str(exc)[:200])
    except Exception as exc:
        if sys.argv[1] == "devices":
            note = "无法连接 Apple 移动设备服务。请安装或启动「Apple 设备」或 iTunes，检查 USB 驱动。"
        elif sys.argv[1] in ("info", "status", "charge", "apps"):
            note = "请检查 iPhone 连接，解锁并确认信任电脑。"
        else:
            note = "请检查信任、开发者模式和开发者映像（IOS.md）。"
        emit(Error=note + " · " + type(exc).__name__)
