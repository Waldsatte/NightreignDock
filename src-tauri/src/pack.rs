//! nrd.json：NRD 的公开清单格式（说明见 docs/nrd.json.md）。
//! 一份清单描述一个整合包，或者一个模组：哪些文件夹是资源包、哪些是 DLL、什么顺序、默认开不开。
//! 作者可以手写一份放在包根上；NRD 导出整合包（.nrpack = zip，根目录 = 实例 files/ + nrd.json）时也写这一份。
//! 兼容旧的 nrpack/1。

use crate::model::{now, Instance, Kind, Mod};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use walkdir::WalkDir;

pub const MANIFEST: &str = "nrd.json";
const FORMAT: &str = "nrd/1";

fn yes() -> bool {
    true
}

#[derive(Serialize, Deserialize, Default, Clone)]
#[serde(default)]
pub struct ManMod {
    pub name: String,
    /// 资源包文件夹（相对清单所在目录），里面是 regulation.bin、parts/、msg/ 之类
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub packages: Vec<String>,
    /// DLL（相对清单所在目录），按加载顺序
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub natives: Vec<String>,
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub locked: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub tag: String,
}

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Manifest {
    pub format: String,
    pub name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub version: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub author: String,
    /// 无缝联机所在文件夹（里面有 nrsc.dll），只有整合包用
    #[serde(skip_serializing_if = "String::is_empty")]
    pub seamless: String,
    /// 按加载顺序，后面的覆盖前面的
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub mods: Vec<ManMod>,
    /// 单个模组的简写：不写 mods，直接写 packages / natives
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub packages: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub natives: Vec<String>,
    // 以下 NRD 自己用，手写时不用管
    #[serde(skip_serializing_if = "String::is_empty")]
    pub nrd: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub origin: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub signature: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub nlp_manifest: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub game_build: Option<(u64, u64)>,
}

impl Manifest {
    fn title(&self) -> String {
        let n = self.name.trim();
        let v = self.version.trim();
        if v.is_empty() || n.contains(v) {
            n.to_string()
        } else {
            format!("{n} {v}")
        }
    }
}

/// 清单里的相对路径 → 实例 files/ 下的相对路径（反斜杠）。不许跳出包外。
fn resolve(files: &Path, base: &Path, p: &str, dir: bool) -> Result<String, String> {
    let rp = Path::new(p.trim());
    if rp.is_absolute() || rp.components().any(|c| matches!(c, Component::ParentDir | Component::Prefix(_) | Component::RootDir)) {
        return Err(format!("nrd.json 中的路径「{p}」须为包内相对路径。"));
    }
    let full: PathBuf = base.join(rp);
    let ok = if dir { full.is_dir() } else { full.is_file() };
    if !ok {
        return Err(format!("nrd.json 中的{}「{p}」不存在。", if dir { "文件夹" } else { "文件" }));
    }
    let rel = full.strip_prefix(files).map_err(|_| format!("路径「{p}」不在包内。"))?;
    let s = rel.to_string_lossy().replace('/', "\\");
    Ok(if s.is_empty() { ".".into() } else { s.trim_start_matches(".\\").to_string() })
}

/// 在 dir（及套娃里）找 nrd.json，读出来。不是我们的格式返回 None。
fn find(dir: &Path) -> Option<(PathBuf, Manifest)> {
    let root = crate::scan::effective_root(dir);
    for base in [root.clone(), dir.to_path_buf()] {
        let p = base.join(MANIFEST);
        let Ok(b) = fs::read(&p) else { continue };
        let t = String::from_utf8_lossy(&b);
        let Ok(m) = serde_json::from_str::<Manifest>(t.trim_start_matches('\u{feff}')) else { continue };
        if m.format.starts_with("nrd/") || m.format.starts_with("nrpack/") {
            return Some((base, m));
        }
    }
    None
}

/// 清单 → 模组列表（路径相对 files/）
fn mods_of(files: &Path, base: &Path, m: &Manifest) -> Result<Vec<Mod>, String> {
    let mut list = m.mods.clone();
    if list.is_empty() && (!m.packages.is_empty() || !m.natives.is_empty()) {
        list.push(ManMod { name: m.title(), packages: m.packages.clone(), natives: m.natives.clone(), enabled: true, ..Default::default() });
    }
    let mut out = vec![];
    for x in list {
        let packages = x.packages.iter().map(|p| resolve(files, base, p, true)).collect::<Result<Vec<_>, _>>()?;
        let natives = x.natives.iter().map(|p| resolve(files, base, p, false)).collect::<Result<Vec<_>, _>>()?;
        if packages.is_empty() && natives.is_empty() {
            continue;
        }
        let name = if x.name.trim().is_empty() {
            let first = packages.first().or(natives.first()).cloned().unwrap_or_default();
            let leaf = first.rsplit('\\').next().unwrap_or(&first).to_string();
            crate::scan::clean_name(leaf.trim_end_matches(".dll"))
        } else {
            x.name.trim().to_string()
        };
        out.push(Mod { name, packages, natives, enabled: x.enabled, locked: x.locked, tag: x.tag, ..Default::default() });
    }
    if out.is_empty() {
        return Err("nrd.json 中未包含任何资源包或 DLL。".into());
    }
    Ok(out)
}

/// 已经压过的游戏资源直接存，别的压一下；大文件压缩又慢又省不了多少
fn stored(rel: &str, size: u64) -> bool {
    let ext = rel.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    size > 8 << 20 || matches!(ext.as_str(), "dcx" | "bdt" | "bhd" | "bnd" | "zip" | "7z" | "png" | "jpg" | "mp4" | "wem" | "bnk")
}

/// progress(已写字节, 总字节)。返回写出的字节数。
pub fn export(inst: &Instance, files: &Path, out: &Path, progress: &dyn Fn(u64, u64)) -> Result<u64, String> {
    if inst.kind == Kind::Sealed {
        return Err("当前整合包使用独立启动器，不支持导出。".into());
    }
    let list: Vec<_> = WalkDir::new(files)
        .into_iter()
        .flatten()
        .filter(|e| e.file_type().is_file())
        .filter_map(|e| {
            let rel = e.path().strip_prefix(files).ok()?.to_string_lossy().replace('\\', "/");
            (rel != MANIFEST && !rel.starts_with("_seamless_in/")).then(|| (e.path().to_path_buf(), rel, e.metadata().map(|m| m.len()).unwrap_or(0)))
        })
        .collect();
    let total: u64 = list.iter().map(|x| x.2).sum();
    let fwd = |p: &String| p.replace('\\', "/");
    let man = Manifest {
        format: FORMAT.into(),
        nrd: crate::update::NRD_VERSION.into(),
        name: inst.name.clone(),
        origin: inst.origin.clone(),
        signature: inst.signature.clone(),
        mods: inst
            .mods
            .iter()
            .map(|m| ManMod { name: m.name.clone(), packages: m.packages.iter().map(fwd).collect(), natives: m.natives.iter().map(fwd).collect(), enabled: m.enabled, locked: m.locked, tag: m.tag.clone() })
            .collect(),
        seamless: fwd(&inst.seamless),
        nlp_manifest: fwd(&inst.nlp_manifest),
        game_build: inst.game_build,
        ..Default::default()
    };
    let tmp = out.with_extension("nrpack.part");
    let f = fs::File::create(&tmp).map_err(|e| format!("无法写入 {}：{e}", out.display()))?;
    let mut z = zip::ZipWriter::new(std::io::BufWriter::with_capacity(1 << 20, f));
    let opt = |store: bool, big: bool| {
        zip::write::SimpleFileOptions::default()
            .compression_method(if store { zip::CompressionMethod::Stored } else { zip::CompressionMethod::Deflated })
            .large_file(big)
    };
    let fail = |e: &dyn std::fmt::Display| {
        let _ = fs::remove_file(&tmp);
        format!("导出失败：{e}")
    };
    z.start_file(MANIFEST, opt(false, false)).map_err(|e| fail(&e))?;
    z.write_all(serde_json::to_string_pretty(&man).unwrap().as_bytes()).map_err(|e| fail(&e))?;
    let mut done = 0u64;
    let mut buf = vec![0u8; 1 << 20];
    for (path, rel, size) in &list {
        z.start_file(rel.as_str(), opt(stored(rel, *size), *size >= 0xFFFF_FFFF)).map_err(|e| fail(&e))?;
        let mut r = fs::File::open(path).map_err(|e| fail(&e))?;
        loop {
            let n = r.read(&mut buf).map_err(|e| fail(&e))?;
            if n == 0 {
                break;
            }
            z.write_all(&buf[..n]).map_err(|e| fail(&e))?;
            done += n as u64;
            progress(done, total);
        }
    }
    z.finish().map_err(|e| fail(&e))?.flush().map_err(|e| fail(&e))?;
    let _ = fs::remove_file(out);
    fs::rename(&tmp, out).map_err(|e| fail(&e))?;
    Ok(fs::metadata(out).map(|m| m.len()).unwrap_or(0))
}

/// 导入整合包时：包里有 nrd.json 就照它装，不再猜结构。没有返回 Ok(None)；写错了返回原因。
pub fn restore(files: &Path, origin: &str) -> Result<Option<Instance>, String> {
    let Some((base, man)) = find(files) else { return Ok(None) };
    let mods = mods_of(files, &base, &man)?;
    let seamless = if man.seamless.trim().is_empty() {
        String::new()
    } else {
        let s = resolve(files, &base, &man.seamless, true)?;
        if !files.join(&s).join("nrsc.dll").is_file() {
            return Err(format!("nrd.json 中的 seamless「{}」下未找到 nrsc.dll。", man.seamless));
        }
        s
    };
    let nlp_manifest = if man.nlp_manifest.is_empty() { String::new() } else { resolve(files, &base, &man.nlp_manifest, false).unwrap_or_default() };
    let _ = fs::remove_file(base.join(MANIFEST));
    let title = man.title();
    let mut inst = Instance {
        name: if title.is_empty() { crate::scan::clean_name(origin) } else { title },
        name_source: "manifest".into(),
        origin: origin.into(),
        signature: man.signature,
        kind: Kind::Managed,
        src: if man.nrd.is_empty() { "清单 nrd.json".into() } else { "NRD 整合包".into() },
        created: now(),
        mods,
        seamless,
        nlp_manifest,
        game_build: man.game_build,
        ..Default::default()
    };
    inst.next_mod = inst.mods.len() as u32 + 1;
    for (i, m) in inst.mods.iter_mut().enumerate() {
        m.id = format!("m{}", i + 1);
    }
    crate::scan::finish_mods(files, &mut inst);
    Ok(Some(inst))
}

/// 往已有整合包里加模组时：模组文件夹里有 nrd.json 就照它分。dir = 已放进 files/ 的子目录。
pub fn mods_in(files: &Path, dir: &Path) -> Result<Option<Vec<Mod>>, String> {
    let Some((base, man)) = find(dir) else { return Ok(None) };
    let mut mods = mods_of(files, &base, &man)?;
    let mut inst = Instance { mods: std::mem::take(&mut mods), ..Default::default() };
    crate::scan::finish_mods(files, &mut inst);
    Ok(Some(inst.mods))
}
