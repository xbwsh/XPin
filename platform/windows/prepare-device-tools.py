"""Build a portable Windows bundle from pinned, verified device tools.

Run via build-windows.ps1 -WithDeviceTools with CPython 3.12 x64.
Downloads and staging stay in .build. No system driver or global pip install.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import zipfile


HERE = Path(__file__).resolve().parent
CACHE = HERE.parents[1] / ".build" / "devices"
ANDROID = "https://dl.google.com/android/repository/platform-tools_r37.0.3-win.zip"
ANDROID_SHA = "89d108360a3bf2924d3bea837239edaccc22fd6ff5befd3787c4348a9fe4f09d"
ADB_FILES = ("adb.exe", "AdbWinApi.dll", "AdbWinUsbApi.dll", "NOTICE.txt", "source.properties")
SDK = "https://repo.huaweicloud.com/openharmony/os/6.0-Release/ohos-sdk-windows_linux-public.tar.gz"
SDK_SHA = "a315834ac133625efc912bd078f3e2b2550868d04aef1b5aa4f9679c8b3c9d8e"
TOOLS = "windows/toolchains-windows-x64-6.0.0.47-Beta1.zip"
TOOLS_SHA = "57835bb3b1e235ee5c5c1ff2939a6a685df18ee6774839cc0571e6210f943677"
PYTHON = "https://www.python.org/ftp/python/3.12.10/python-3.12.10-embed-amd64.zip"
PYTHON_SHA = "4acbed6dd1c744b0376e3b1cf57ce906f9dc9e95e68824584c8099a63025a3c3"


def verify(path, expected):
    with path.open("rb") as stream:
        actual = hashlib.file_digest(stream, "sha256").hexdigest()
    if actual != expected:
        raise ValueError(f"Incorrect SHA-256 for {path}. Expected {expected}, got {actual}")
    return path


def fetch(url, sha, offline):
    archive = CACHE / url.rsplit("/", 1)[1]
    if archive.is_file():
        return verify(archive, sha)
    if offline:
        raise FileNotFoundError(f"Missing {archive}. Prepare the tools once without -Offline.")
    temp = archive.with_suffix(".part")
    subprocess.run(["curl.exe", "--fail", "--location", "--proto", "=https", "--retry", "2",
                    "--output", temp, url], check=True)
    verify(temp, sha).replace(archive)
    return archive


def prepare_adb(folder, offline):
    # Never collect an arbitrary SDK directory or the builder's .android keys.
    folder.mkdir(parents=True)
    with zipfile.ZipFile(fetch(ANDROID, ANDROID_SHA, offline)) as archive:
        for name in ADB_FILES:
            (folder / name).write_bytes(archive.read("platform-tools/" + name))
    # Check the selected client with no external SDK on PATH. "version" does
    # not start a server or open a device during packaging.
    env = dict(os.environ, PATH=str(Path(os.environ["SystemRoot"]) / "System32"))
    result = subprocess.check_output([folder / "adb.exe", "version"], cwd=folder,
                                     env=env, timeout=15)
    if b"Android Debug Bridge version 1.0.41" not in result or b"Version 37.0.3-" not in result:
        raise RuntimeError("Unexpected bundled Android Debug Bridge version")
    print("Verified bundled ADB 37.0.3 and Windows USB libraries")


def prepare_hdc(folder, offline):
    tools = CACHE / TOOLS
    if not tools.is_file():
        sdk = fetch(SDK, SDK_SHA, offline)
        subprocess.run(["tar.exe", "-xf", sdk, "-C", CACHE, TOOLS], check=True)
    folder.mkdir(parents=True)
    with zipfile.ZipFile(verify(tools, TOOLS_SHA)) as archive:
        for name in ("hdc.exe", "libusb_shared.dll", "NOTICE.txt"):
            (folder / name).write_bytes(archive.read("toolchains/" + name))
    subprocess.run([folder / "hdc.exe", "-v"], check=True, cwd=folder)


def prepare_ios(folder, offline, bridge):
    with zipfile.ZipFile(fetch(PYTHON, PYTHON_SHA, offline)) as archive:
        archive.extractall(folder)
    # site processes pywin32.pth. The embedded interpreter's _pth and -I
    # exclude the caller's working directory, PYTHONPATH and user packages.
    (folder / "python312._pth").write_text("python312.zip\n.\nLib\\site-packages\nimport site\n",
                                          encoding="ascii")
    lock = HERE / "perf" / "ios-requirements.txt"
    wheels = CACHE / "wheels"
    wheels.mkdir(exist_ok=True)
    pip = [sys.executable, "-I", "-m", "pip", "--isolated", "--disable-pip-version-check", "--no-input"]
    pins = ["--only-binary=:all:", "--require-hashes", "-r", lock]
    # Keep pip's temporary paths short even in a sandboxed Windows profile.
    env = dict(os.environ, TEMP=str(CACHE), TMP=str(CACHE))
    if not offline:
        subprocess.run([*pip, "download", "--dest", wheels, "--index-url", "https://pypi.org/simple",
                        *pins], check=True, env=env)
    packages = folder / "Lib" / "site-packages"
    subprocess.run([*pip, "install", "--no-index", "--find-links", wheels, "--target", packages,
                    "--no-compile", *pins], check=True, env=env)
    python = folder / "python.exe"
    probe = [python, "-I", "-X", "utf8", "-B", "-u", bridge]
    result = subprocess.check_output([*probe, "--check"], timeout=60)
    if json.loads(result) != {"Ready": True}:
        raise RuntimeError(f"iOS runtime check failed: {result!r}")
    subprocess.run([*probe, "--self-test"], check=True, timeout=30)


def package(output, files, offline):
    if sys.version_info[:2] != (3, 12) or sys.platform != "win32" or sys.maxsize < 2**32:
        raise SystemExit("Packaging requires 64-bit Windows CPython 3.12 and pip.")
    CACHE.mkdir(parents=True, exist_ok=True)
    # Never archive the existing output directory. It may contain unrelated
    # user tools, credentials or local recordings.
    with tempfile.TemporaryDirectory(dir=CACHE, prefix="pkg-") as temp:
        staging = Path(temp)
        tools = staging / "tools"
        prepare_adb(tools / "platform-tools", offline)
        prepare_hdc(tools / "openharmony", offline)
        prepare_ios(tools / "ios", offline, output / "IOSBridge.py")
        shutil.copyfile(HERE / "DEVICE-TOOLS.md", tools / "DEVICE-TOOLS.md")
        shutil.copyfile(HERE / "perf" / "ios-requirements.txt", tools / "ios-requirements.txt")
        archive = staging / "XPin-Windows-x64.zip"
        with zipfile.ZipFile(archive, "w", compression=zipfile.ZIP_DEFLATED, compresslevel=5) as bundle:
            for file in files:
                bundle.write(file, file.name)
            for file in sorted(tools.rglob("*")):
                if not file.is_file():
                    continue
                relative = file.relative_to(staging)
                # pip's generated console entry points contain the build
                # machine's interpreter path and are unnecessary for -m.
                if relative.is_relative_to("tools/ios/Lib/site-packages/bin") or file.suffix == ".pyc":
                    continue
                bundle.write(file, relative.as_posix())
        with zipfile.ZipFile(archive) as bundle:
            adb_members = {n for n in bundle.namelist() if n.startswith("tools/platform-tools/")}
            if adb_members != {"tools/platform-tools/" + name for name in ADB_FILES}:
                raise RuntimeError("Unexpected or missing files in the portable ADB directory")
            for name in bundle.namelist():
                if name.startswith("tools/"):
                    bundle.extract(name, output)
        shutil.copyfile(archive, output / archive.name)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--offline", action="store_true")
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("files", nargs="+", type=Path)
    args = parser.parse_args()
    package(args.output, args.files, args.offline)
