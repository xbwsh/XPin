"""Test-only Apple service stand-in. Run the shipped bridge against fake transports."""
import asyncio
from contextlib import asynccontextmanager
import importlib.metadata
import os
from pathlib import Path
import runpy
import struct
import sys
from types import SimpleNamespace


case = os.getenv("XPIN_TEST_APPLE")
serial = "0000811000012345067890ab"


async def list_devices():
    if case == "offline":
        raise ConnectionRefusedError
    if case == "empty":
        return []
    return [
        SimpleNamespace(serial=serial, connection_type="USB"),
        SimpleNamespace(serial=serial, connection_type="USB"),
        SimpleNamespace(serial="invalid", connection_type="USB"),
        SimpleNamespace(serial=serial.upper(), connection_type="Network"),
    ]


class Phone:
    paired = case != "untrusted"
    udid = serial if case != "replaced" else "0" * 40
    all_values = {"DeviceName": "测试 iPhone"}
    product_version = "17.3" if case == "old" else "18.2"
    count = 0

    async def get_developer_mode_status(self):
        return case != "disabled"

    async def get_value(self, domain):
        assert domain == "com.apple.mobile.battery"
        self.count += 1
        return {"BatteryCurrentCapacity": 60 + self.count, "BatteryIsCharging": True,
                "ExternalConnected": True}


@asynccontextmanager
async def paired_phone():
    yield Phone()


async def connect(**kw):
    assert kw["autopair"] is False
    assert kw["serial"] == (serial.upper() if kw["connection_type"] == "Network" else serial)
    return paired_phone()


class Apps:
    def __init__(self, phone):
        assert phone.paired

    async def __aenter__(self):
        return self

    async def __aexit__(self, *_):
        pass

    async def get_apps(self, bundle_identifiers):
        assert bundle_identifiers in (None, ["com.example.game"])
        return {"com.example.game": {}, "--invalid": {}}


class Mounter(Apps):
    async def is_image_mounted(self, image_type):
        assert image_type == "Personalized"
        return case != "no-image"


@asynccontextmanager
async def tunnel(provider_factory):
    # Ensure the RSD provider uses the already verified USB/network phone.
    selected = await provider_factory()
    assert selected.udid == serial
    yield selected


async def create_proxy(phone):
    return phone


class Dvt:
    def __init__(self, *_args, **_kwargs):
        pass

    async def __aenter__(self):
        return self

    async def __aexit__(self, *_):
        pass

    async def mach_time_info(self):
        return (0, 1, 1)

    async def sysmon_process_attributes(self):
        return ["pid", "isForeground"]

    async def sysmon_system_attributes(self):
        return ["CPUCount", "CPU_TotalLoad"]

    async def process_identifier_for_bundle_identifier(self, bundle):
        assert bundle == "com.example.game"
        return 101

    async def get_battery(self):
        return {"CurrentCapacity": 61, "MaxCapacity": 100}

    async def pump_kdbuf_chunks(self, frames):
        header = bytearray(4096)
        struct.pack_into("<II12xI", header, 0, 0x55AA0200, 1, 1)
        struct.pack_into("<QI", header, 288, 10, 101)
        frames.put(bytes(header))
        Dvt.frames = frames
        await asyncio.Event().wait()

    async def __aiter__(self):
        await asyncio.sleep(0)
        for end in range(10, 15):
            if end > 10:
                Dvt.frames.put(b"".join(struct.pack("<24xd8xQI12x", end - 1 + i / 50, 10, 0x31CA0145)
                                        for i in range(1, 51)))
            yield {"SystemCPUUsage": {"CPU_TotalLoad": 48}, "CPUCount": 2,
                   "Processes": {101: [101, True]}, "EndMachAbsTime": end * 1_000_000_000}
        await asyncio.Event().wait()


importlib.metadata.version = lambda _: "0.1" if case == "missing" else "11.85.0"
sys.modules["pymobiledevice3.usbmux"] = SimpleNamespace(list_devices=list_devices)
sys.modules["pymobiledevice3.lockdown"] = SimpleNamespace(create_using_usbmux=connect)
sys.modules["pymobiledevice3.services.installation_proxy"] = SimpleNamespace(InstallationProxyService=Apps)
sys.modules["pymobiledevice3.services.mobile_image_mounter"] = SimpleNamespace(MobileImageMounterService=Mounter)
sys.modules["pymobiledevice3.remote.userspace_tunnel"] = SimpleNamespace(
    UserspaceRsdTunnel=tunnel, TunnelProvider=lambda service: service)
sys.modules["pymobiledevice3.remote.tunnel_service"] = SimpleNamespace(
    CoreDeviceTunnelProxy=SimpleNamespace(create=create_proxy))
sys.modules["pymobiledevice3.services.diagnostics"] = SimpleNamespace(DiagnosticsService=Dvt)
for mod, name in (("core_profile_session_tap", "CoreProfileSessionTap"), ("dvt_provider", "DvtProvider"),
                  ("device_info", "DeviceInfo"), ("process_control", "ProcessControl"),
                  ("sysmontap", "Sysmontap")):
    sys.modules["pymobiledevice3.services.dvt.instruments." + mod] = SimpleNamespace(**{name: Dvt})
runpy.run_path(str(Path(__file__).with_name("real_bridge.py")), run_name="__main__")
