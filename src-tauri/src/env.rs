//! 本机环境：Steam、游戏目录、存档目录、ME3、主视觉图。

use std::fs;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

pub const APPID: &str = "2622380";
pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub fn steam_dir() -> Option<PathBuf> {
    let out = Command::new("reg")
        .args(["query", r"HKCU\Software\Valve\Steam", "/v", "SteamPath"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()?;
    let s = String::from_utf8_lossy(&out.stdout);
    let line = s.lines().find(|l| l.contains("SteamPath"))?;
    let v = line.split("REG_SZ").nth(1)?.trim();
    let p = PathBuf::from(v.replace('/', "\\"));
    p.exists().then_some(p)
}

fn library_folders(steam: &Path) -> Vec<PathBuf> {
    let mut out = vec![steam.to_path_buf()];
    if let Ok(vdf) = fs::read_to_string(steam.join("steamapps").join("libraryfolders.vdf")) {
        for line in vdf.lines() {
            let t = line.trim();
            if t.starts_with("\"path\"") {
                if let Some(v) = t.split('"').nth(3) {
                    let p = PathBuf::from(v.replace("\\\\", "\\"));
                    if !out.contains(&p) {
                        out.push(p);
                    }
                }
            }
        }
    }
    out
}

pub fn game_exe(game_dir: &str) -> PathBuf {
    Path::new(game_dir).join("Game").join("nightreign.exe")
}

pub fn detect_game_dir() -> Option<String> {
    let steam = steam_dir()?;
    for lib in library_folders(&steam) {
        let d = lib.join("steamapps").join("common").join("ELDEN RING NIGHTREIGN");
        if d.join("Game").join("nightreign.exe").exists() {
            return Some(d.to_string_lossy().to_string());
        }
    }
    None
}

/// 游戏主程序版本（读 PE 版本资源，各台电脑一致，指纹「游戏」段用）
pub fn game_version(game_dir: &str) -> Option<String> {
    pe_version(&game_exe(game_dir)).map(|(_, v)| v)
}

/// 读 exe 的 (ProductName, 版本号)
pub fn pe_version(path: &Path) -> Option<(String, String)> {
    use pelite::pe64::{Pe, PeFile};
    let map = pelite::FileMap::open(path).ok()?;
    let pe = PeFile::from_bytes(&map).ok()?;
    let res = pe.resources().ok()?;
    let vi = res.version_info().ok()?;
    let mut name = String::new();
    let mut ver = vi.fixed().map(|f| {
        let v = f.dwProductVersion;
        format!("{}.{}.{}.{}", v.Major, v.Minor, v.Patch, v.Build)
    }).unwrap_or_default();
    if let Some(lang) = vi.translation().first() {
        if let Some(n) = vi.value(*lang, "ProductName") {
            name = n.trim().to_string();
        }
        if let Some(v) = vi.value(*lang, "ProductVersion") {
            let v = v.trim().to_string();
            if !v.is_empty() {
                ver = v;
            }
        }
    }
    let ver = ver.trim_end_matches(".0").to_string();
    Some((name, ver))
}

/// 存档目录：%APPDATA%\Nightreign\<SteamID64>\，取最近改过的那个
pub fn save_dir() -> Option<PathBuf> {
    let root = dirs::data_dir()?.join("Nightreign");
    let mut best: Option<(std::time::SystemTime, PathBuf)> = None;
    for e in fs::read_dir(&root).ok()?.flatten() {
        let p = e.path();
        if p.is_dir() && p.file_name()?.to_string_lossy().chars().all(|c| c.is_ascii_digit()) {
            let t = fs::metadata(p.join("NR0000.sl2")).and_then(|m| m.modified()).or_else(|_| e.metadata().and_then(|m| m.modified()));
            if let Ok(t) = t {
                if best.as_ref().map_or(true, |(bt, _)| t > *bt) {
                    best = Some((t, p));
                }
            }
        }
    }
    best.map(|(_, p)| p)
}

pub fn find_me3(cfg_path: &str, lib: &Path) -> Option<PathBuf> {
    let mut cands: Vec<PathBuf> = vec![];
    if !cfg_path.is_empty() {
        cands.push(PathBuf::from(cfg_path));
    }
    cands.push(lib.join("tools").join("me3").join("bin").join("me3.exe"));
    cands.push(lib.join("tools").join("me3").join("me3.exe"));
    if let Some(l) = dirs::data_local_dir() {
        cands.push(l.join("garyttierney").join("me3").join("bin").join("me3.exe"));
        cands.push(l.join("Programs").join("me3").join("bin").join("me3.exe"));
    }
    if let Ok(out) = Command::new("where").arg("me3").creation_flags(CREATE_NO_WINDOW).output() {
        for l in String::from_utf8_lossy(&out.stdout).lines() {
            cands.push(PathBuf::from(l.trim()));
        }
    }
    cands.into_iter().find(|p| p.is_file())
}

pub fn me3_version(me3: &Path) -> Option<String> {
    let out = Command::new(me3).arg("--version").creation_flags(CREATE_NO_WINDOW).output().ok()?;
    let s = String::from_utf8_lossy(&out.stdout);
    s.split_whitespace().find(|w| w.chars().next().is_some_and(|c| c.is_ascii_digit())).map(|v| v.trim_start_matches('v').to_string())
}

/// 主视觉：优先 2x（3840×1240，Steam 官方 CDN，下载一次缓存在库目录 cache 里），
/// 取不到就用本机 Steam 缓存里的 1x（1920×620），都没有前端用纯色。
pub fn hero_art(cache: &Path) -> Option<String> {
    use base64::Engine;
    let enc = |b: Vec<u8>| format!("data:image/jpeg;base64,{}", base64::engine::general_purpose::STANDARD.encode(b));
    let hi = cache.join("library_hero_2x.jpg");
    if let Ok(b) = fs::read(&hi) {
        return Some(enc(b));
    }
    let url = format!("https://shared.steamstatic.com/store_item_assets/steam/apps/{APPID}/library_hero_2x.jpg");
    if let Ok(r) = ureq::get(&url).timeout(std::time::Duration::from_secs(20)).call() {
        let mut b = Vec::new();
        if std::io::Read::read_to_end(&mut std::io::Read::take(r.into_reader(), 20 << 20), &mut b).is_ok() && b.len() > 100_000 && b.starts_with(&[0xFF, 0xD8]) {
            let _ = fs::create_dir_all(cache);
            let _ = fs::write(&hi, &b);
            return Some(enc(b));
        }
    }
    let dir = steam_dir()?.join("appcache").join("librarycache").join(APPID);
    let found = walkdir::WalkDir::new(&dir).max_depth(2).into_iter().flatten()
        .find(|e| e.file_name().to_string_lossy().eq_ignore_ascii_case("library_hero.jpg"))?;
    fs::read(found.path()).ok().map(enc)
}

pub fn is_game_running() -> bool {
    let mut sys = sysinfo::System::new();
    sys.refresh_processes(sysinfo::ProcessesToUpdate::All, true);
    sys.processes().values().any(|p| p.name().to_string_lossy().eq_ignore_ascii_case("nightreign.exe"))
}

pub fn open_in_explorer(p: &Path) {
    let _ = if p.is_file() {
        Command::new("explorer").arg(format!("/select,{}", p.display())).spawn()
    } else {
        Command::new("explorer").arg(p).spawn()
    };
}
