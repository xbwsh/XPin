use std::{env, fs, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=assets/perf.png");
    println!("cargo:rerun-if-env-changed=GPUI_FXC_PATH");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") || !cfg!(windows) {
        return;
    }
    // Embed the existing 256px PNG as an ICO resource, without resampling.
    let png = include_bytes!("assets/perf.png");
    let mut bytes = vec![0, 0, 1, 0, 1, 0, 0, 0, 0, 0, 1, 0, 32, 0];
    bytes.extend_from_slice(&(png.len() as u32).to_le_bytes());
    bytes.extend_from_slice(&22_u32.to_le_bytes());
    bytes.extend_from_slice(png);
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    build_collector(&out);
    fs::write(out.join("XPin.ico"), bytes).unwrap();
    fs::write(out.join("XPin.rc"), "1 ICON \"XPin.ico\"\r\n").unwrap();
    let rc = env::var_os("GPUI_FXC_PATH")
        .map(|fxc| PathBuf::from(fxc).with_file_name("rc.exe"))
        .unwrap_or_else(|| "rc.exe".into());
    match Command::new(rc)
        .current_dir(&out)
        .args(["/nologo", "XPin.rc"])
        .status()
    {
        Ok(code) if code.success() => {
            println!("cargo:rustc-link-arg={}", out.join("XPin.res").display())
        }
        _ => println!(
            "cargo:warning=Windows SDK rc.exe not found; using the default application icon."
        ),
    }
}

// Keep Cargo builds and the portable package identical. Only the .NET Framework
// already included in Windows 10/11 is needed by the sampling process.
fn build_collector(out: &std::path::Path) {
    println!("cargo:rerun-if-env-changed=XPIN_ANDROID_RECORDER");
    println!("cargo:rerun-if-changed=../../platform/windows");
    let dir =
        PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap()).join("../../platform/windows");
    let compiler = PathBuf::from(env::var_os("WINDIR").unwrap())
        .join("Microsoft.NET/Framework64/v4.0.30319/csc.exe");
    let mut sources = Vec::new();
    for name in ["", "core", "charge", "perf", "thermal"] {
        for entry in fs::read_dir(dir.join(name)).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_some_and(|s| s == "cs") {
                sources.push(path);
            }
        }
    }
    sources.sort();
    let mut cmd = Command::new(compiler);
    cmd.current_dir(out).args([
        "/nologo",
        "/utf8output",
        "/codepage:65001",
        "/langversion:5",
        "/platform:x64",
        "/optimize+",
        "/target:exe",
        "/main:XPin.Program",
        "/r:System.Web.Extensions.dll",
        "/r:System.Runtime.Serialization.dll",
        "/r:System.IO.Compression.dll",
        "/out:XPin.Capture.exe",
    ]);
    if let Some(archive) = env::var_os("XPIN_ANDROID_RECORDER").filter(|p| !p.is_empty()) {
        let path = PathBuf::from(archive)
            .canonicalize()
            .expect("Android recorder archive");
        let path = path.to_string_lossy();
        let path = path.strip_prefix(r"\\?\").unwrap_or(&path);
        println!("cargo:rerun-if-changed={path}");
        cmd.arg(format!("/resource:{path},XPinRecorder.zip"));
    }
    let result = cmd
        .args(sources)
        .output()
        .expect("Install Windows .NET Framework 4.8");
    assert!(
        result.status.success(),
        "Collector build failed\n{}\n{}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
    let profile = out
        .ancestors()
        .find(|p| p.ends_with("build"))
        .unwrap()
        .parent()
        .unwrap();
    fs::copy(
        out.join("XPin.Capture.exe"),
        profile.join("XPin.Capture.exe"),
    )
    .unwrap();
    for file in ["IOSBridge.py", "IOS.md"] {
        fs::copy(dir.join("perf").join(file), profile.join(file)).unwrap();
    }
}
