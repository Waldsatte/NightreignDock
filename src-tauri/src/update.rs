//! 更新：ME3 从官方 GitHub Releases 取；NRD 本体查自己仓库的 Releases，有新版只提示并打开下载页。

use serde::Serialize;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

pub const NRD_VERSION: &str = env!("CARGO_PKG_VERSION");
/// NRD 自己的发布仓库（owner/repo）。仓库私有或还没有 Release 时查不到，界面显示「暂时无法检查」。
pub const NRD_REPO: &str = "Waldsatte/NightreignDock";
const ME3_REPO: &str = "garyttierney/me3";
const ME3_ASSET: &str = "me3-windows-amd64.zip";

#[derive(Serialize, Default)]
pub struct Latest {
    pub version: String,
    pub url: String,
    pub size: u64,
    pub notes: String,
}

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new().timeout(std::time::Duration::from_secs(20)).user_agent("NightreignDock").build()
}

/// 先查 GitHub API（有更新说明和文件大小）；API 匿名每小时只给每个 IP 60 次，
/// 共用代理出口时常被用光，这时改看 Releases 页面的跳转地址，只拿版本号，不限次数。
fn latest(repo: &str, asset: &str) -> Result<Latest, String> {
    match latest_api(repo, asset) {
        Ok(l) => Ok(l),
        Err(e) => latest_redirect(repo, asset).map_err(|_| e),
    }
}

fn latest_api(repo: &str, asset: &str) -> Result<Latest, String> {
    let v: serde_json::Value = agent()
        .get(&format!("https://api.github.com/repos/{repo}/releases/latest"))
        .call()
        .map_err(|e| format!("网络不可用，未能连接 GitHub：{e}"))?
        .into_json()
        .map_err(|e| e.to_string())?;
    let tag = v.get("tag_name").and_then(|x| x.as_str()).unwrap_or("").trim_start_matches('v').to_string();
    let mut out = Latest { version: tag, notes: v.get("body").and_then(|x| x.as_str()).unwrap_or("").chars().take(1200).collect(), ..Default::default() };
    if let Some(a) = v.get("assets").and_then(|x| x.as_array()).and_then(|a| a.iter().find(|x| x.get("name").and_then(|n| n.as_str()) == Some(asset))) {
        out.url = a.get("browser_download_url").and_then(|x| x.as_str()).unwrap_or("").to_string();
        out.size = a.get("size").and_then(|x| x.as_u64()).unwrap_or(0);
    }
    Ok(out)
}

/// github.com/<repo>/releases/latest 会跳转到 …/releases/tag/<标签>；不跟随跳转，直接读标签
fn latest_redirect(repo: &str, asset: &str) -> Result<Latest, String> {
    let a = ureq::AgentBuilder::new().timeout(std::time::Duration::from_secs(20)).user_agent("NightreignDock").redirects(0).build();
    let r = a.get(&format!("https://github.com/{repo}/releases/latest")).call().map_err(|e| e.to_string())?;
    let loc = r.header("Location").unwrap_or("");
    let tag = loc.split("/releases/tag/").nth(1).map(|t| t.split(['?', '#']).next().unwrap_or("")).unwrap_or("");
    if tag.is_empty() {
        return Err("没有找到发布版本。".into());
    }
    let mut out = Latest { version: tag.trim_start_matches('v').to_string(), ..Default::default() };
    if !asset.is_empty() {
        out.url = format!("https://github.com/{repo}/releases/download/{tag}/{asset}");
    }
    Ok(out)
}

pub fn me3_latest() -> Result<Latest, String> {
    latest(ME3_REPO, ME3_ASSET)
}

pub fn nrd_latest() -> Result<Option<Latest>, String> {
    if NRD_REPO.is_empty() {
        return Ok(None);
    }
    latest(NRD_REPO, "").map(Some)
}

pub fn newer(a: &str, b: &str) -> bool {
    let p = |s: &str| s.split('.').map(|x| x.trim().parse::<u64>().unwrap_or(0)).collect::<Vec<_>>();
    p(a) > p(b)
}

/// 下载 ME3 到 <库>\tools\me3，返回 me3.exe 路径。progress(已下载, 总数)
pub fn install_me3(lib: &Path, l: &Latest, progress: impl Fn(u64, u64)) -> Result<PathBuf, String> {
    if l.url.is_empty() {
        return Err("最新版本中未包含 Windows 安装包。".into());
    }
    let tools = lib.join("tools");
    fs::create_dir_all(&tools).map_err(|e| e.to_string())?;
    let zip_path = tools.join("me3-download.zip");
    let resp = agent().get(&l.url).call().map_err(|e| format!("下载失败：{e}"))?;
    let total = resp.header("Content-Length").and_then(|s| s.parse().ok()).unwrap_or(l.size);
    let mut r = resp.into_reader();
    let mut f = fs::File::create(&zip_path).map_err(|e| e.to_string())?;
    let mut buf = vec![0u8; 1 << 16];
    let mut got = 0u64;
    loop {
        let n = r.read(&mut buf).map_err(|e| format!("下载已中断：{e}"))?;
        if n == 0 {
            break;
        }
        std::io::Write::write_all(&mut f, &buf[..n]).map_err(|e| e.to_string())?;
        got += n as u64;
        progress(got, total);
    }
    drop(f);
    if total > 0 && got != total {
        let _ = fs::remove_file(&zip_path);
        return Err(format!("下载不完整（{got} / {total} 字节），请重试。"));
    }
    let dst = tools.join("me3");
    let staging = tools.join("me3-new");
    let _ = fs::remove_dir_all(&staging);
    crate::extract::unzip(&zip_path, &staging, &|_, _| {})?;
    let _ = fs::remove_file(&zip_path);
    let root = crate::scan::effective_root(&staging);
    // 旧版先改名留作备份，新版放到位再删；中途失败就把旧版挪回来，手上始终有一份能用的
    let backup = tools.join("me3-old");
    let _ = fs::remove_dir_all(&backup);
    if dst.exists() {
        fs::rename(&dst, &backup).map_err(|e| format!("Mod Engine 3 正在使用中，请先关闭游戏再更新（{e}）"))?;
    }
    if let Err(e) = fs::rename(&root, &dst) {
        if backup.exists() {
            let _ = fs::rename(&backup, &dst);
        }
        let _ = fs::remove_dir_all(&staging);
        return Err(format!("替换旧版 Mod Engine 3 失败，已保留旧版：{e}"));
    }
    let _ = fs::remove_dir_all(&backup);
    let _ = fs::remove_dir_all(&staging);
    for c in [dst.join("bin").join("me3.exe"), dst.join("me3.exe")] {
        if c.exists() {
            return Ok(c);
        }
    }
    Err("解压后未找到 me3.exe。".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_versions() {
        assert!(newer("0.1.10", "0.1.9"));
        assert!(newer("1.0", "0.9.9"));
        assert!(!newer("0.1.1", "0.1.1"));
    }

    /// 要联网：cargo test -- --ignored
    #[test]
    #[ignore]
    fn reads_latest_from_redirect() {
        let nrd = latest_redirect(NRD_REPO, "").unwrap();
        assert!(!nrd.version.is_empty() && !nrd.version.starts_with('v'));
        let me3 = latest_redirect(ME3_REPO, ME3_ASSET).unwrap();
        assert!(me3.url.ends_with("/me3-windows-amd64.zip"), "{}", me3.url);
        println!("nrd {} · me3 {} {}", nrd.version, me3.version, me3.url);
    }
}
