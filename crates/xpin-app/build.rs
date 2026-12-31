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
