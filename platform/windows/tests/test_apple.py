"""Black-box IPC tests without libimobiledevice, real devices or global tool configuration."""
from contextlib import contextmanager
import json
import os
from pathlib import Path
import queue
import shutil
import subprocess
import sys
import tempfile
import threading


@contextmanager
def collector(root, case):
    env = dict(os.environ, PATH=os.environ["SystemRoot"] + r"\System32",
               XPIN_IOS_PYTHON=sys.executable, XPIN_TEST_APPLE=case,
               XPIN_TOOLS=str(root / "tools"), XPIN_DATA_DIR=str(root / "data"),
               ADB_SERVER_SOCKET="disabled-in-tests")
    for key in ("XPIN_MOCK_WIFI_RUN", "XPIN_HDC", "XPIN_ADB"):
        env.pop(key, None)
    if case == "missing":
        env["XPIN_HDC"] = str(root / "missing" / "hdc.exe")
    with subprocess.Popen([root / "XPin.Capture.exe", "--stdio"], cwd=root, env=env,
                          text=True, encoding="utf-8", stdin=subprocess.PIPE,
                          stdout=subprocess.PIPE) as process:
        events = queue.Queue()

        def read():
            for line in process.stdout:
                events.put(json.loads(line))
            events.put(None)

        threading.Thread(target=read, daemon=True).start()
        sequence = 0

        def exchange(event, op=None, **data):
            nonlocal sequence
            if op:
                sequence += 1
                process.stdin.write(json.dumps(dict(data, op=op, id=sequence)) + "\n")
                process.stdin.flush()
            while True:
                reply = events.get(timeout=15)
                assert reply and reply["kind"] not in ("error", "failed"), reply
                if reply["kind"] == event:
                    return reply["data"]
                assert reply["kind"] in ("waiting", "sample"), reply
        try:
            yield exchange
        finally:
            process.stdin.close()
            try:
                process.wait(timeout=5)
            except subprocess.TimeoutExpired:
                process.kill()
                raise
            assert process.returncode == 0


def check(root):
    with collector(root, "ready") as send:
        scan = send("devices", "scan")
        assert scan["hdc"] and scan["apple"] and scan["apple_provider"] == "pymobiledevice3", scan
        assert any(d["platform"] == "Harmony" for d in scan["phones"])
        phone, = [d for d in scan["phones"] if d["platform"] == "iOS"]
        assert phone["name"] == "测试 iPhone" and phone["wifi"] and phone["usb"], phone
        assert send("route", "wifi", key=phone["key"])["wireless"]
        route = {"key": phone["key"], "wireless": True}
        assert send("apps", "apps", **route) == ["com.example.game"]
        run = send("started", "start", mode="charge", **route)["run"]
        for level in (61, 62):
            row = send("sample")
            assert row["Battery"] == level and row["Note"] == "充电中", row
        send("stopped", "stop", mode="charge", run=run, **route)
        assert not send("route", "usb", **route)["wireless"]
        print("PASS Apple bridge enumeration, identity, routes, apps and persistent battery")
        route["wireless"] = False
        start = send("started", "start", mode="perf", target="com.example.game", **route)
        for _ in range(5):
            point = send("sample")
            if point["Fps"] is not None:
                break
        assert abs(point["Fps"] - 50) < 0.01 and point["Cpu"] == 24, point
        send("stopped", "stop", mode="perf", run=start["run"], **route)
        journal = Path(start["file"]).read_text(encoding="utf-8").splitlines()
        assert json.loads(journal[0])["Target"] == "com.example.game"
        assert len(json.loads(journal[-1])["FrameMs"]) >= 49
        print("PASS Apple bridge target, simulated RSD / CoreProfile frames, CPU and perf journal")
    for case, hint in (("disabled", "开发者模式"), ("no-image", "开发者映像"), ("old", "17.4")):
        with collector(root, case) as send:
            scan = send("devices", "scan")
            assert any(d["platform"] == "iOS" for d in scan["phones"]), scan
            assert sum(hint in n for n in scan["notices"]) == 1, scan
            print("PASS iOS performance preflight keeps charging available", case)
    for case, note in (("offline", "Apple"), ("untrusted", "信任"), ("replaced", "身份"),
                       ("empty", ""), ("missing", "tools")):
        with collector(root, case) as send:
            scan = send("devices", "scan")
            assert not any(d["platform"] == "iOS" for d in scan["phones"]), scan
            assert scan["apple"] == (case not in ("offline", "missing")), scan
            assert ("iOS" in scan["failed"]) == (case == "offline"), scan
            assert scan["hdc"] == (case != "missing"), scan
            issues = "\n".join(s for s in scan["notices"] if s.startswith("iOS"))
            assert (note in issues if note else not issues), issues
            print("PASS Apple bridge", case)


if __name__ == "__main__":
    binary, mock_tools = map(Path, sys.argv[1:])
    with tempfile.TemporaryDirectory(dir=mock_tools.parent, prefix="Apple 测试 ") as tmp:
        root = Path(tmp)
        tools = root / "tools" / "sdk" / "default" / "openharmony" / "toolchains"
        tools.mkdir(parents=True)
        shutil.copyfile(mock_tools / "hdc.exe", tools / "hdc.exe")
        # A partial legacy installation must not suppress the Python fallback.
        shutil.copyfile(mock_tools / "idevice_id.exe", root / "tools" / "idevice_id.exe")
        shutil.copyfile(binary, root / "XPin.Capture.exe")
        shutil.copyfile(binary.with_name("IOSBridge.py"), root / "real_bridge.py")
        shutil.copyfile(Path(__file__).with_name("mock_apple.py"), root / "IOSBridge.py")
        check(root)
