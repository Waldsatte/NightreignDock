//! 构建安装程序：把 NRD 正式版 exe 压缩后嵌进来。
//! 载荷来源：环境变量 NRD_PAYLOAD；未设置时取 <目标目录>\release\nightreign-dock.exe。

use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-env-changed=NRD_PAYLOAD");
    println!("cargo:rerun-if-env-changed=CARGO_TARGET_DIR");

    let payload = match std::env::var("NRD_PAYLOAD") {
        Ok(p) => PathBuf::from(p),
        Err(_) => {
            let target = std::env::var("CARGO_TARGET_DIR")
                .map(PathBuf::from)
                .unwrap_or_else(|_| PathBuf::from("../target"));
            target.join("release").join("nightreign-dock.exe")
        }
    };
    println!("cargo:rerun-if-changed={}", payload.display());
    let raw = std::fs::read(&payload).unwrap_or_else(|e| {
        panic!("读不到 NRD 正式版「{}」：{e}。先在 src-tauri 里 cargo build --release。", payload.display())
    });
    let packed = zstd::encode_all(&raw[..], 19).expect("压缩载荷失败");

    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    std::fs::write(out.join("payload.zst"), packed).unwrap();
    std::fs::write(out.join("payload_size.rs"), format!("{}u64", raw.len())).unwrap();

    // 版本号跟 NRD 本体走
    println!("cargo:rerun-if-changed=../src-tauri/Cargo.toml");
    let manifest = std::fs::read_to_string("../src-tauri/Cargo.toml").unwrap();
    let ver = manifest
        .lines()
        .find_map(|l| l.trim().strip_prefix("version = \"").and_then(|v| v.strip_suffix('"')))
        .expect("src-tauri/Cargo.toml 里没有 version");
    println!("cargo:rustc-env=NRD_VERSION={ver}");

    tauri_build::build()
}
