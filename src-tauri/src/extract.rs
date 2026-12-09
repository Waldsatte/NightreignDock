//! 解压与复制。只处理 .zip / .nrpack（zip 格式）和文件夹；7z、rar 请先解压。

use std::fs;
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

/// progress(已处理字节, 总字节)
pub fn unzip(zip: &Path, dst: &Path, progress: &dyn Fn(u64, u64)) -> Result<(), String> {
    let f = fs::File::open(zip).map_err(|e| format!("无法打开 {}：{e}", zip.display()))?;
    let mut a = zip::ZipArchive::new(f).map_err(|e| format!("无效的 ZIP 压缩包：{e}"))?;
    let total: u64 = (0..a.len()).filter_map(|i| a.by_index_raw(i).ok().map(|x| x.size())).sum();
    let mut done = 0u64;
    fs::create_dir_all(dst).map_err(|e| e.to_string())?;
    for i in 0..a.len() {
        let mut e = a.by_index(i).map_err(|e| e.to_string())?;
        // enclosed_name 拒绝 ../ 越界路径
        let Some(rel) = e.enclosed_name() else { continue };
        let out = dst.join(rel);
        if e.is_dir() {
            fs::create_dir_all(&out).map_err(|e| e.to_string())?;
            continue;
        }
        if let Some(p) = out.parent() {
            fs::create_dir_all(p).map_err(|e| e.to_string())?;
        }
        let mut w = fs::File::create(&out).map_err(|e| format!("无法写入 {}：{e}", out.display()))?;
        std::io::copy(&mut e, &mut w).map_err(|e| format!("解压失败：{e}"))?;
        done += e.size();
        progress(done, total);
    }
    Ok(())
}

pub fn copy_dir(src: &Path, dst: &Path, progress: &dyn Fn(u64, u64)) -> Result<(), String> {
    let total = crate::scan::dir_size(src);
    let mut done = 0u64;
    for e in WalkDir::new(src).into_iter().flatten() {
        let rel = e.path().strip_prefix(src).unwrap_or(e.path());
        let out: PathBuf = dst.join(rel);
        if e.file_type().is_dir() {
            fs::create_dir_all(&out).map_err(|e| e.to_string())?;
        } else {
            if let Some(p) = out.parent() {
                fs::create_dir_all(p).map_err(|e| e.to_string())?;
            }
            fs::copy(e.path(), &out).map_err(|x| format!("复制 {} 失败：{x}", e.path().display()))?;
            done += e.metadata().map(|m| m.len()).unwrap_or(0);
            progress(done, total);
        }
    }
    Ok(())
}

/// 把一个来源（文件夹或 zip）放进 dst
pub fn bring_in(src: &Path, dst: &Path, progress: &dyn Fn(u64, u64)) -> Result<(), String> {
    let ext = src.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    if src.is_dir() {
        copy_dir(src, dst, progress)
    } else if ext == "zip" || ext == "nrpack" {
        unzip(src, dst, progress)
    } else if ext == "7z" || ext == "rar" {
        Err("暂仅支持 .zip 压缩包与文件夹。".into())
    } else if ext == "dll" {
        fs::create_dir_all(dst).map_err(|e| e.to_string())?;
        fs::copy(src, dst.join(src.file_name().unwrap_or_default())).map(|_| ()).map_err(|e| e.to_string())
    } else {
        Err(format!("暂不支持该文件类型：{}", src.file_name().unwrap_or_default().to_string_lossy()))
    }
}
