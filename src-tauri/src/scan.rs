//! 导入识别：不认具体是哪个包，只看结构。
//! 自带启动器 + 自带 ME3/ME2 → 封装；有 .me3 → 照 profile 装；有 ME2 config → 转换；否则按零散文件归类。
//! 名字：包自报 → 启动器 exe 的产品名 → profile 文件名 → 顶层文件夹 → 文件名，空泛词跳过。

use crate::model::{Instance, Kind, Mod, Sealed};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

/// 游戏资源的顶层目录名：一个目录下有这些，它就是一个资源包根
const ASSET_DIRS: &[&str] = &[
    "action", "asset", "chr", "cutscene", "event", "expanded", "font", "map", "material", "menu", "movie", "msg", "obj",
    "other", "param", "parts", "script", "sd", "sfx", "shader", "sound", "facegen", "dbg", "mapstudio",
];
const ASSET_FILES: &[&str] = &["regulation.bin"];
/// 不当启动器看的 exe
const NOT_LAUNCHER: &[&str] = &["me3", "me3-launcher", "me3_launcher", "modengine2_launcher", "nightreign", "eldenring", "start_protected_game", "crashpad_handler", "nrsc_launcher", "easyanticheat_eos_setup", "eldennrlanhost", "launcherrepair"];
/// 空泛的名字：取到这些就往下一级找
const GENERIC: &[&str] = &[
    "mod", "mods", "profile", "default", "config", "game", "nightreign", "elden ring nightreign", "eldenring", "新建文件夹", "new folder",
    "整合包", "模组", "modpack", "pack", "files", "data", "release", "dist", "build", "me3", "launcher", "main", "nrd", "seamless", "seamlesscoop", "source-profile", "payload", "content", "natives", "native", "parts", "thirdparty", "app",
];

pub struct Scan {
    pub inst: Instance,
    pub notes: Vec<String>,
}

fn rel(root: &Path, p: &Path) -> String {
    p.strip_prefix(root).unwrap_or(p).to_string_lossy().replace('/', "\\")
}

fn lower_name(p: &Path) -> String {
    p.file_name().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default()
}

fn stem_lower(p: &Path) -> String {
    p.file_stem().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default()
}

/// 目录名空泛（mod、files…）就往上找一级，到包根为止；包根本身返回空（用整合包名）
fn nice_dir_name(root: &Path, p: &Path) -> String {
    let mut cur = p;
    while cur != root {
        let n = cur.file_name().unwrap_or_default().to_string_lossy().to_string();
        if !is_generic(&n) {
            return n;
        }
        match cur.parent() {
            Some(q) => cur = q,
            None => break,
        }
    }
    String::new()
}

pub fn is_generic(n: &str) -> bool {
    let t = n.trim().to_lowercase();
    t.is_empty() || GENERIC.contains(&t.as_str()) || t.chars().all(|c| c.is_ascii_digit() || c == '-' || c == '_' || c == '.')
}

/// 把文件名清成名字：去扩展名、(1)、_final、日期，下划线变空格
pub fn clean_name(raw: &str) -> String {
    let mut s = raw.trim().to_string();
    for ext in [".zip", ".7z", ".rar", ".nrpack", ".me3", ".toml"] {
        if s.to_lowercase().ends_with(ext) {
            s.truncate(s.len() - ext.len());
        }
    }
    let mut s = s.replace(['_', '+'], " ");
    loop {
        let before = s.clone();
        let t = s.trim_end().to_string();
        // (1) (2)
        if t.ends_with(')') {
            if let Some(i) = t.rfind(" (") {
                if t[i + 2..t.len() - 1].chars().all(|c| c.is_ascii_digit()) {
                    s = t[..i].to_string();
                    continue;
                }
            }
        }
        let lw = t.to_lowercase();
        for tail in [" final", "-final", " fixed", " fix", "-fix", " copy", " 副本", " - 副本"] {
            if lw.ends_with(tail) {
                s = t[..t.len() - tail.len()].to_string();
            }
        }
        // 结尾的日期 20261207 / 2026-12-07
        let digits: String = s.trim_end().chars().rev().take_while(|c| c.is_ascii_digit() || *c == '-' || *c == '.').collect();
        let dcount = digits.chars().filter(|c| c.is_ascii_digit()).count();
        if dcount >= 8 && s.trim_end().len() > digits.len() {
            let keep = s.trim_end().len() - digits.len();
            s = s[..keep].trim_end_matches([' ', '-', '.']).to_string();
        }
        if s == before {
            break;
        }
    }
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn dir_size(p: &Path) -> u64 {
    WalkDir::new(p).into_iter().flatten().filter(|e| e.file_type().is_file()).filter_map(|e| e.metadata().ok()).map(|m| m.len()).sum()
}

/// 内容摘要：所有文件的相对路径 + 大小，加上 regulation.bin 全文
pub fn content_hash(root: &Path, dirs: &[PathBuf], files: &[PathBuf]) -> String {
    let mut items: Vec<(String, u64)> = vec![];
    let mut h = Sha256::new();
    for d in dirs {
        for e in WalkDir::new(d).into_iter().flatten().filter(|e| e.file_type().is_file()) {
            let len = e.metadata().map(|m| m.len()).unwrap_or(0);
            items.push((rel(d, e.path()).to_lowercase(), len));
            if lower_name(e.path()) == "regulation.bin" {
                if let Ok(b) = fs::read(e.path()) {
                    h.update(&b);
                }
            }
        }
    }
    for f in files {
        let len = fs::metadata(f).map(|m| m.len()).unwrap_or(0);
        items.push((rel(root, f).to_lowercase(), len));
    }
    items.sort();
    for (p, l) in items {
        h.update(p.as_bytes());
        h.update(l.to_le_bytes());
    }
    hex::encode(&h.finalize()[..8])
}

/// 包结构签名：顶两层的文件/文件夹名（不含版本号里的数字），记名字用
fn signature(root: &Path) -> String {
    let mut names: Vec<String> = WalkDir::new(root)
        .min_depth(1)
        .max_depth(2)
        .into_iter()
        .flatten()
        .map(|e| rel(root, e.path()).to_lowercase().chars().filter(|c| !c.is_ascii_digit()).collect())
        .collect();
    names.sort();
    names.dedup();
    let mut h = Sha256::new();
    for n in names {
        h.update(n.as_bytes());
        h.update(b"\n");
    }
    hex::encode(&h.finalize()[..8])
}

/// 解压后若只有一层套娃文件夹，就往里走
pub fn effective_root(root: &Path) -> PathBuf {
    let mut cur = root.to_path_buf();
    for _ in 0..4 {
        let entries: Vec<_> = match fs::read_dir(&cur) {
            Ok(r) => r.flatten().filter(|e| !e.file_name().to_string_lossy().starts_with("__MACOSX")).collect(),
            Err(_) => break,
        };
        if entries.len() == 1 && entries[0].path().is_dir() {
            cur = entries[0].path();
        } else {
            break;
        }
    }
    cur
}

fn manifest_name(root: &Path) -> Option<String> {
    for n in ["nrpack.json", "manifest.json", "nlp-kit.json", "kit.json", "modpack.json"] {
        for e in WalkDir::new(root).max_depth(2).into_iter().flatten() {
            if lower_name(e.path()) == n {
                if let Ok(s) = fs::read_to_string(e.path()) {
                    if let Ok(v) = serde_json::from_str::<serde_json::Value>(&s) {
                        let title = v.get("title").and_then(|t| t.get("zh").or_else(|| t.get("en")).and_then(|x| x.as_str()).or_else(|| t.as_str()));
                        let name = v.get("name").and_then(|x| x.as_str()).or(title).or_else(|| v.get("displayName").and_then(|x| x.as_str())).or_else(|| v.get("product").and_then(|x| x.as_str())).unwrap_or("").trim().to_string();
                        if !is_generic(&name) {
                            let ver = v.get("version").and_then(|x| x.as_str()).unwrap_or("").trim();
                            return Some(if ver.is_empty() || name.contains(ver) { name } else { format!("{name} {ver}") });
                        }
                    }
                }
            }
        }
    }
    None
}

#[derive(Default)]
struct Found {
    exes: Vec<PathBuf>,
    dlls: Vec<PathBuf>,
    profiles: Vec<PathBuf>,
    me2_configs: Vec<PathBuf>,
    has_me3: bool,
    has_me2: bool,
    seamless_dir: Option<PathBuf>,
    pkg_roots: Vec<PathBuf>,
}

fn survey(root: &Path) -> Found {
    let mut f = Found::default();
    let mut roots: BTreeMap<PathBuf, ()> = BTreeMap::new();
    for e in WalkDir::new(root).into_iter().flatten() {
        let p = e.path();
        let n = lower_name(p);
        if e.file_type().is_dir() {
            if ASSET_DIRS.contains(&n.as_str()) {
                if let Some(par) = p.parent() {
                    roots.insert(par.to_path_buf(), ());
                }
            }
            continue;
        }
        let ext = p.extension().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
        match ext.as_str() {
            "exe" => {
                let s = stem_lower(p);
                if s == "me3" || s.starts_with("me3-") || s.starts_with("me3_") {
                    f.has_me3 = true;
                } else if s.contains("modengine2") {
                    f.has_me2 = true;
                }
                f.exes.push(p.to_path_buf());
            }
            "dll" => {
                let s = stem_lower(p);
                if s == "nrsc" {
                    f.seamless_dir = p.parent().map(|x| x.to_path_buf());
                } else if s.starts_with("me3_") || s == "me3-mod-host" {
                    f.has_me3 = true;
                } else if s == "modengine2" {
                    f.has_me2 = true;
                } else {
                    f.dlls.push(p.to_path_buf());
                }
            }
            "me3" => f.profiles.push(p.to_path_buf()),
            "toml" if stem_lower(p).starts_with("config_") => f.me2_configs.push(p.to_path_buf()),
            _ => {
                if ASSET_FILES.contains(&n.as_str()) {
                    if let Some(par) = p.parent() {
                        roots.insert(par.to_path_buf(), ());
                    }
                }
            }
        }
    }
    // 包根里套包根的，只留最外层
    let all: Vec<PathBuf> = roots.into_keys().collect();
    f.pkg_roots = all.iter().filter(|r| !all.iter().any(|o| o != *r && r.starts_with(o))).cloned().collect();
    // 无缝联机目录里的东西不算模组
    if let Some(sd) = &f.seamless_dir {
        f.dlls.retain(|d| !d.starts_with(sd));
        f.pkg_roots.retain(|r| !r.starts_with(sd));
    }
    f
}

fn launcher_exe(root: &Path, f: &Found) -> Option<PathBuf> {
    let mut c: Vec<&PathBuf> = f
        .exes
        .iter()
        .filter(|p| {
            let s = stem_lower(p);
            !NOT_LAUNCHER.iter().any(|n| s == *n)
                && !s.contains("unins")
                && !s.contains("setup")
                && !s.contains("redist")
                && !s.contains("install")
                && !s.contains("crash")
                && !s.contains("modengine2")
                && !s.starts_with("me3")
        })
        .collect();
    // 越浅越像启动器
    c.sort_by_key(|p| p.strip_prefix(root).map(|r| r.components().count()).unwrap_or(99));
    c.first().map(|p| (*p).clone())
}

/// 读 ME3 profile：packages 的 path/source，natives 的 path，都相对 profile 所在目录
fn read_profile(p: &Path) -> (Vec<(String, PathBuf)>, Vec<PathBuf>) {
    let mut pkgs = vec![];
    let mut nats = vec![];
    let base = p.parent().unwrap_or(Path::new("."));
    if let Ok(t) = fs::read_to_string(p) {
        if let Ok(v) = t.parse::<toml::Table>() {
            for key in ["packages", "package"] {
                if let Some(arr) = v.get(key).and_then(|x| x.as_array()) {
                    for it in arr {
                        let enabled = it.get("enabled").and_then(|x| x.as_bool()).unwrap_or(true);
                        let path = it.get("path").or_else(|| it.get("source")).and_then(|x| x.as_str());
                        if let (true, Some(path)) = (enabled, path) {
                            let id = it.get("id").and_then(|x| x.as_str()).unwrap_or("").to_string();
                            pkgs.push((id, base.join(path)));
                        }
                    }
                }
            }
            for key in ["natives", "native"] {
                if let Some(arr) = v.get(key).and_then(|x| x.as_array()) {
                    for it in arr {
                        let enabled = it.get("enabled").and_then(|x| x.as_bool()).unwrap_or(true);
                        if let (true, Some(path)) = (enabled, it.get("path").and_then(|x| x.as_str())) {
                            nats.push(base.join(path));
                        }
                    }
                }
            }
        }
    }
    (pkgs, nats)
}

/// 读 Mod Engine 2 的 config_*.toml
fn read_me2(p: &Path) -> (Vec<(String, PathBuf)>, Vec<PathBuf>) {
    let mut pkgs = vec![];
    let mut nats = vec![];
    let base = p.parent().unwrap_or(Path::new("."));
    if let Ok(t) = fs::read_to_string(p) {
        if let Ok(v) = t.parse::<toml::Table>() {
            if let Some(mods) = v.get("extension").and_then(|x| x.get("mod_loader")).and_then(|x| x.get("mods")).and_then(|x| x.as_array()) {
                for m in mods {
                    if m.get("enabled").and_then(|x| x.as_bool()).unwrap_or(true) {
                        if let Some(path) = m.get("path").and_then(|x| x.as_str()) {
                            let name = m.get("name").and_then(|x| x.as_str()).unwrap_or("").to_string();
                            pkgs.push((name, base.join(path)));
                        }
                    }
                }
            }
            if let Some(dlls) = v.get("modengine").and_then(|x| x.get("external_dlls")).and_then(|x| x.as_array()) {
                for d in dlls {
                    if let Some(s) = d.as_str() {
                        nats.push(base.join(s));
                    }
                }
            }
        }
    }
    (pkgs, nats)
}

/// 包里某处的 release-version.json / version.json 里的版本号
fn release_version(root: &Path) -> Option<String> {
    for e in WalkDir::new(root).max_depth(7).into_iter().flatten() {
        let n = lower_name(e.path());
        if n == "release-version.json" || n == "version.json" && e.depth() <= 2 {
            let v: serde_json::Value = serde_json::from_str(&fs::read_to_string(e.path()).ok()?).ok()?;
            if let Some(s) = v.get("version").and_then(|x| x.as_str()) {
                return Some(s.trim().to_string());
            }
        }
    }
    None
}

fn pick_name(root: &Path, origin: &str, f: &Found, launcher: Option<&PathBuf>, profile: Option<&PathBuf>) -> (String, &'static str) {
    if let Some(n) = manifest_name(root) {
        return (n, "manifest");
    }
    if let Some(exe) = launcher {
        let (pn, pv) = crate::env::pe_version(exe).unwrap_or_default();
        let stem = exe.file_stem().unwrap_or_default().to_string_lossy().to_string();
        let n = if !is_generic(&pn) && !pn.to_lowercase().contains("microsoft") { pn } else { stem };
        if !is_generic(&n) {
            let v = release_version(root).unwrap_or(pv);
            return (if v.is_empty() || n.contains(&v) { n } else { format!("{n} {v}") }, "exe");
        }
    }
    if let Some(p) = profile {
        let n = clean_name(&p.file_stem().unwrap_or_default().to_string_lossy());
        if !is_generic(&n) {
            return (n, "profile");
        }
    }
    let _ = f;
    let top = clean_name(&root.file_name().unwrap_or_default().to_string_lossy());
    if !is_generic(&top) && !top.starts_with('_') {
        return (top, "folder");
    }
    let o = clean_name(origin);
    if !is_generic(&o) {
        return (o, "file");
    }
    (String::new(), "none")
}

/// 识别一个已经放进 files/ 的包。root = 实例的 files 目录。
pub fn analyze(files: &Path, origin: &str, remembered: &BTreeMap<String, String>) -> Result<Scan, String> {
    let root = effective_root(files);
    let f = survey(&root);
    let mut notes = vec![];
    let mut inst = Instance::default();
    inst.origin = origin.to_string();
    inst.signature = signature(&root);
    let base = |p: &Path| rel(files, p);

    if crate::nlp::is_kit(&root) {
        let mut notes = crate::nlp::build(files, &root, &mut inst)?;
        if let Some(n) = remembered.get(&inst.signature) {
            inst.name = n.clone();
            inst.name_source = "user".into();
        }
        finish_mods(files, &mut inst);
        if inst.seamless.is_empty() {
            notes.push("未包含无缝联机，可在「联机设置」页添加。".into());
        }
        return Ok(Scan { inst, notes });
    }

    let launcher = launcher_exe(&root, &f);
    // 包根上放着 .me3 profile 的，是作者写好的 ME3 配置：照它装，不当成自带启动器。
    // 否则包里随便一个 exe（比如第三方匹配服务器的启动器）都会被当成它的启动器。
    let root_profile = f.profiles.iter().any(|p| p.strip_prefix(&root).map(|r| r.components().count() <= 2).unwrap_or(false));
    let sealed = launcher.is_some() && (f.has_me3 || f.has_me2) && !root_profile;
    let profile = f
        .profiles
        .iter()
        .find(|p| fs::read_to_string(p).map(|t| t.to_lowercase().contains("nightreign")).unwrap_or(false))
        .or(f.profiles.first())
        .cloned();

    if let Some(sd) = &f.seamless_dir {
        inst.seamless = base(sd);
    }

    if sealed {
        let exe = launcher.clone().unwrap();
        inst.kind = Kind::Sealed;
        let ini = f.seamless_dir.as_ref().map(|d| d.join("nrsc_settings.ini")).filter(|p| p.exists()).map(|p| base(&p)).unwrap_or_default();
        // 只数和无缝联机同级的那些 DLL 文件夹（启动器自己的 .NET 运行库不算）
        let native_root = f.seamless_dir.as_ref().and_then(|d| d.parent()).map(|p| p.to_path_buf());
        let dlls: Vec<PathBuf> = match &native_root {
            Some(nr) => f.dlls.iter().filter(|d| d.starts_with(nr)).cloned().collect(),
            None => vec![],
        };
        let dll_count = dlls.len() + usize::from(f.seamless_dir.is_some());
        inst.sealed = Some(Sealed { exe: base(&exe), dll_count, ini });
        inst.src = "独立启动器".into();
        // 封装包把内容列出来给人看，全部锁定
        let mut list: Vec<Mod> = vec![];
        for r in f.pkg_roots.iter().filter(|r| !r.to_string_lossy().to_lowercase().contains("backup")) {
            list.push(Mod { id: String::new(), name: nice_dir_name(&root, r), packages: vec![base(r)], locked: true, ..Default::default() });
        }
        for d in dlls.iter().take(60) {
            list.push(Mod { id: String::new(), name: d.file_stem().unwrap_or_default().to_string_lossy().to_string(), natives: vec![base(d)], locked: true, ..Default::default() });
        }
        for mut m in list {
            m.id = inst.new_mod_id();
            inst.mods.push(m);
        }
        notes.push(format!("该整合包使用独立启动器（{}），本程序仅管理存档与备份。", exe.file_name().unwrap_or_default().to_string_lossy()));
    } else {
        inst.kind = Kind::Managed;
        let (pkgs, nats, src) = if let Some(p) = &profile {
            let (a, b) = read_profile(p);
            (a, b, "ME3 模组")
        } else if let Some(c) = f.me2_configs.first() {
            let (a, b) = read_me2(c);
            notes.push("已从 Mod Engine 2 转换为 Mod Engine 3 加载方式。".into());
            (a, b, "Mod Engine 2 模组")
        } else {
            let pk: Vec<(String, PathBuf)> = f.pkg_roots.iter().map(|r| (String::new(), r.clone())).collect();
            (pk, f.dlls.clone(), "模组文件夹")
        };
        inst.src = src.into();

        let mut mods: Vec<Mod> = vec![];
        let mut seen_dll: Vec<PathBuf> = vec![];
        for (id, p) in &pkgs {
            if !p.exists() {
                notes.push(format!("配置文件中的 {} 不存在，已跳过。", p.display()));
                continue;
            }
            if f.seamless_dir.as_ref().is_some_and(|s| p.starts_with(s)) {
                continue;
            }
            let name = if !id.is_empty() && !is_generic(id) { id.clone() } else { nice_dir_name(&root, p) };
            // 包目录里的 DLL、以及同一个模组文件夹下（如 Fatalis/natives）的 DLL 跟着这个模组走
            let owner = if is_generic(&lower_name(p)) && p.parent().is_some_and(|q| q != root.as_path()) { p.parent().unwrap().to_path_buf() } else { p.clone() };
            let own: Vec<PathBuf> = nats.iter().filter(|d| d.starts_with(&owner) && !seen_dll.contains(d)).cloned().collect();
            seen_dll.extend(own.iter().cloned());
            mods.push(Mod { name, packages: vec![base(p)], natives: own.iter().map(|d| base(d)).collect(), ..Default::default() });
        }
        // 剩下的 DLL：同一个文件夹里的归成一个模组
        let mut groups: BTreeMap<PathBuf, Vec<PathBuf>> = BTreeMap::new();
        for d in nats.iter().filter(|d| !seen_dll.contains(d)) {
            if !d.exists() || f.seamless_dir.as_ref().is_some_and(|s| d.starts_with(s)) {
                continue;
            }
            groups.entry(d.parent().unwrap_or(&root).to_path_buf()).or_default().push(d.clone());
        }
        for (dir, ds) in groups {
            let dn = dir.file_name().unwrap_or_default().to_string_lossy().to_string();
            let name = if ds.len() == 1 || is_generic(&dn) || dir == root {
                if ds.len() == 1 { ds[0].file_stem().unwrap_or_default().to_string_lossy().to_string() } else { "原生 DLL".into() }
            } else {
                dn
            };
            mods.push(Mod { name, natives: ds.iter().map(|d| base(d)).collect(), ..Default::default() });
        }
        for mut m in mods {
            m.id = inst.new_mod_id();
            inst.mods.push(m);
        }
        if inst.mods.is_empty() && inst.seamless.is_empty() {
            return Err("未检测到可识别的模组。".into());
        }
        if inst.seamless.is_empty() {
            notes.push("未包含无缝联机，可在「联机设置」页添加。".into());
        }
    }

    // 名字
    let (mut name, mut src) = pick_name(&root, origin, &f, launcher.as_ref().filter(|_| sealed), profile.as_ref().filter(|_| !sealed));
    if let Some(n) = remembered.get(&inst.signature) {
        name = n.clone();
        src = "user";
    }
    inst.name = name;
    inst.name_source = src.into();
    // 没名字的模组用整合包名
    let pack = inst.name.clone();
    let mut k = 0;
    for m in inst.mods.iter_mut() {
        if m.name.is_empty() {
            k += 1;
            m.name = if pack.is_empty() { format!("模组 {k}") } else if k == 1 { pack.clone() } else { format!("{pack} {k}") };
        }
    }
    finish_mods(files, &mut inst);
    Ok(Scan { inst, notes })
}

/// 算每个模组的大小与内容摘要（封装包的内容不归 NRD 管，只算大小）
/// 32 位十六进制目录名是别的启动器的内部 id。在它的同级或上一级找 .json，
/// 里面有对象把这个 id 当某个字段的值，就用它的 name（只是版本号时退回 sourceName / identityId）。
pub fn id_name(files: &Path, m: &crate::model::Mod) -> Option<String> {
    let is_hex = |s: &str| s.len() == 32 && s.chars().all(|c| c.is_ascii_hexdigit());
    if !is_hex(&m.name) {
        return None;
    }
    let rel = m.packages.first().or(m.natives.first())?;
    let mut dir = files.join(rel);
    while dir.file_name().is_some_and(|n| n.to_string_lossy() != m.name) {
        dir = dir.parent()?.to_path_buf();
    }
    let looks_ver = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit() || c == '.' || c == 'v' || c == 'V');
    fn find<'a>(v: &'a serde_json::Value, id: &str) -> Option<&'a serde_json::Map<String, serde_json::Value>> {
        match v {
            serde_json::Value::Object(o) => {
                if o.contains_key("name") && o.values().any(|x| x.as_str() == Some(id)) {
                    return Some(o);
                }
                o.values().find_map(|x| find(x, id))
            }
            serde_json::Value::Array(a) => a.iter().find_map(|x| find(x, id)),
            _ => None,
        }
    }
    let parent = dir.parent()?.to_path_buf();
    for base in [parent, dir.clone()] {
        for e in fs::read_dir(&base).into_iter().flatten().flatten() {
            if !e.path().extension().is_some_and(|x| x.eq_ignore_ascii_case("json")) {
                continue;
            }
            let Ok(t) = fs::read_to_string(e.path()) else { continue };
            let Ok(v) = serde_json::from_str::<serde_json::Value>(t.trim_start_matches('\u{feff}')) else { continue };
            if let Some(o) = find(&v, &m.name) {
                let g = |k: &str| o.get(k).and_then(|x| x.as_str()).map(|x| x.trim().to_string()).unwrap_or_default();
                let n = g("name");
                if !n.is_empty() && !looks_ver(&n) {
                    return Some(n);
                }
                let alt = [g("identityId"), g("sourceName")].into_iter().find(|x| !x.is_empty() && !is_hex(x))?;
                let alt = clean_name(&alt);
                return Some(if !n.is_empty() && !alt.contains(&n) { format!("{alt} {n}") } else { alt });
            }
        }
    }
    None
}

pub fn finish_mods(files: &Path, inst: &mut Instance) {
    let sealed = inst.kind == Kind::Sealed;
    for m in inst.mods.iter_mut() {
        if let Some(n) = id_name(files, m) {
            m.name = n;
        }
        let dirs: Vec<PathBuf> = m.packages.iter().map(|p| files.join(p)).collect();
        let fl: Vec<PathBuf> = m.natives.iter().map(|p| files.join(p)).collect();
        m.size = dirs.iter().map(|d| dir_size(d)).sum::<u64>() + fl.iter().filter_map(|p| fs::metadata(p).ok()).map(|x| x.len()).sum::<u64>();
        if !sealed {
            m.hash = content_hash(files, &dirs, &fl);
        }
    }
}

/// 给已有实例再加一个模组（模组页的导入）。dir = 已经放进 files/ 的那个子目录。
pub fn analyze_mod(files: &Path, dir: &Path, origin: &str) -> Result<Vec<Mod>, String> {
    let root = effective_root(dir);
    let f = survey(&root);
    let mut out = vec![];
    let name0 = {
        let n = clean_name(origin);
        if is_generic(&n) { clean_name(&root.file_name().unwrap_or_default().to_string_lossy()) } else { n }
    };
    let pk = if f.pkg_roots.is_empty() { vec![] } else { f.pkg_roots.clone() };
    let mut used: Vec<PathBuf> = vec![];
    for (i, r) in pk.iter().enumerate() {
        let own: Vec<PathBuf> = f.dlls.iter().filter(|d| d.starts_with(r)).cloned().collect();
        used.extend(own.iter().cloned());
        let rn = r.file_name().unwrap_or_default().to_string_lossy().to_string();
        let name = if pk.len() == 1 || is_generic(&rn) || r == &root { if i == 0 { name0.clone() } else { format!("{name0} {}", i + 1) } } else { rn };
        out.push(Mod { name, packages: vec![rel(files, r)], natives: own.iter().map(|d| rel(files, d)).collect(), ..Default::default() });
    }
    let rest: Vec<PathBuf> = f.dlls.iter().filter(|d| !used.contains(d)).cloned().collect();
    if !rest.is_empty() {
        out.push(Mod { name: if out.is_empty() { name0.clone() } else { format!("{name0} DLL") }, natives: rest.iter().map(|d| rel(files, d)).collect(), ..Default::default() });
    }
    if out.is_empty() {
        return Err("未检测到游戏资源目录或 DLL 文件。".into());
    }
    for m in out.iter_mut() {
        let dirs: Vec<PathBuf> = m.packages.iter().map(|p| files.join(p)).collect();
        let fl: Vec<PathBuf> = m.natives.iter().map(|p| files.join(p)).collect();
        m.size = dirs.iter().map(|d| dir_size(d)).sum::<u64>() + fl.iter().filter_map(|p| fs::metadata(p).ok()).map(|x| x.len()).sum::<u64>();
        m.hash = content_hash(files, &dirs, &fl);
    }
    Ok(out)
}
