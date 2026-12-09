//! NightlordPlus（nlp-kit）：包自带清单，按清单拆成几个普通模组。
//! 作者把各组件对共用文件（文本、事件、材质……）的改动另外放在 glue 仓库里；
//! 导入时把「只开这一个组件」那份硬链接到组件自己目录下，当作它的第二个包。
//! 之后它就和别的模组一样：几个模组改了同一份文件，启动时按结构合并（见 filemerge）。

use crate::model::{Instance, Kind, Mod};
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};

pub fn read(p: &Path) -> Option<Value> {
    serde_json::from_str(&fs::read_to_string(p).ok()?).ok()
}

pub fn is_kit(root: &Path) -> bool {
    read(&root.join("manifest.json")).and_then(|v| v.get("format").and_then(|f| f.as_str()).map(|s| s.starts_with("nlp-kit/"))).unwrap_or(false)
}

fn s<'a>(v: &'a Value, k: &str) -> &'a str {
    v.get(k).and_then(|x| x.as_str()).unwrap_or("")
}

/// 按清单建实例（root = 清单所在目录，files = 实例 files 目录）
pub fn build(files: &Path, root: &Path, inst: &mut Instance) -> Result<Vec<String>, String> {
    let m = read(&root.join("manifest.json")).ok_or("无法读取清单文件。")?;
    let rel = |p: &Path| p.strip_prefix(files).unwrap_or(p).to_string_lossy().replace('/', "\\");
    let mut notes = vec![];
    inst.kind = Kind::Managed;
    let title = m.get("title").map(|t| s(t, "zh").to_string()).filter(|t| !t.is_empty()).unwrap_or_else(|| s(&m, "product").to_string());
    // 去掉括号里的补充说明，标题保持短
    let title = {
        let mut t = String::new();
        let mut depth = 0;
        for ch in title.chars() {
            match ch {
                '（' | '(' => depth += 1,
                '）' | ')' if depth > 0 => depth -= 1,
                _ if depth == 0 => t.push(ch),
                _ => {}
            }
        }
        t.split_whitespace().collect::<Vec<_>>().join(" ")
    };
    let ver = s(&m, "version");
    inst.name = if ver.is_empty() || title.contains(ver) { title } else { format!("{title} {ver}") };
    inst.name_source = "manifest".into();
    inst.src = format!("{} {}", s(&m, "product"), ver).trim().to_string();
    if let Some(gb) = m.get("gameBuild") {
        if let (Some(a), Some(b)) = (gb.get("timeDateStamp").and_then(|x| x.as_u64()), gb.get("sizeOfImage").and_then(|x| x.as_u64())) {
            inst.game_build = Some((a, b));
        }
    }
    let support = m.get("support").cloned().unwrap_or(Value::Null);
    if let Some(sc) = support.get("seamlessCoop") {
        let d = root.join(s(sc, "kitDir").replace('/', "\\"));
        if d.join("nrsc.dll").exists() {
            inst.seamless = rel(&d);
        }
    }
    for c in m.get("components").and_then(|x| x.as_array()).cloned().unwrap_or_default() {
        let kit = root.join(s(&c, "kitDir").replace('/', "\\"));
        let name = c.get("label").map(|l| s(l, "zh").to_string()).filter(|x| !x.is_empty()).unwrap_or_else(|| s(&c, "name").to_string());
        let natives: Vec<String> = c
            .get("natives")
            .and_then(|x| x.as_array())
            .map(|a| a.iter().map(|n| rel(&kit.join("natives").join(s(n, "file")))).filter(|p| files.join(p).exists()).collect())
            .unwrap_or_default();
        let mut packages = vec![rel(&kit.join("mod"))];
        if let Some(sh) = own_glue(&m, root, &c)? {
            packages.push(rel(&sh));
        }
        let mut md = Mod { name, packages, natives, ..Default::default() };
        md.id = inst.new_mod_id();
        inst.mods.push(md);
    }
    if let Some(dc) = support.get("depthChange") {
        let d = root.join(s(dc, "kitDir").replace('/', "\\"));
        let dlls: Vec<String> = fs::read_dir(&d)
            .map(|r| r.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("dll"))).map(|p| rel(&p)).collect())
            .unwrap_or_default();
        if !dlls.is_empty() {
            let mut md = Mod { name: "视距调整 DepthChange".into(), natives: dlls, ..Default::default() };
            md.id = inst.new_mod_id();
            inst.mods.push(md);
        }
    }
    if inst.mods.is_empty() {
        return Err("清单中未包含任何组件。".into());
    }
    notes.push("按 NightlordPlus 清单导入。".into());
    Ok(notes)
}

/// 组件 c 单独启用时作者给的共用文件改动，硬链接到 <组件>/shared/mod；没有就是 None
fn own_glue(m: &Value, root: &Path, c: &Value) -> Result<Option<PathBuf>, String> {
    let id = s(c, "id");
    let Some(combo) = m.get("bases").and_then(|b| b.get("vanilla")).and_then(|b| b.get("combos")).and_then(|x| x.get(id)) else { return Ok(None) };
    let entries = combo.get("glue").and_then(|x| x.as_array()).cloned().unwrap_or_default();
    if entries.is_empty() {
        return Ok(None);
    }
    let store = root.join(m.get("glueStore").and_then(|x| x.as_str()).unwrap_or("glue"));
    let out = root.join(s(c, "kitDir").replace('/', "\\")).join("shared");
    for g in &entries {
        let dst = out.join(s(g, "path").replace('/', "\\"));
        let src = store.join(s(g, "sha256"));
        if fs::metadata(&dst).map(|d| fs::metadata(&src).map(|x| x.len() == d.len()).unwrap_or(false)).unwrap_or(false) {
            continue;
        }
        if let Some(p) = dst.parent() {
            fs::create_dir_all(p).map_err(|e| e.to_string())?;
        }
        let _ = fs::remove_file(&dst);
        if fs::hard_link(&src, &dst).is_err() {
            fs::copy(&src, &dst).map_err(|e| format!("缺少共用文件「{}」：{e}", s(g, "path")))?;
        }
    }
    Ok(Some(out.join("mod")))
}

/// 旧版库：组件靠代号在启动时按组合挑补丁。改成每个组件自带自己的共用文件改动。返回是否改过
pub fn migrate(files: &Path, inst: &mut Instance) -> bool {
    if inst.nlp_manifest.is_empty() {
        return false;
    }
    let mpath = files.join(&inst.nlp_manifest);
    let (Some(m), Some(root)) = (read(&mpath), mpath.parent().map(|p| p.to_path_buf())) else { return false };
    let rel = |p: &Path| p.strip_prefix(files).unwrap_or(p).to_string_lossy().replace('/', "\\");
    let comps = m.get("components").and_then(|x| x.as_array()).cloned().unwrap_or_default();
    for md in inst.mods.iter_mut().filter(|x| !x.tag.is_empty()) {
        let Some(c) = comps.iter().find(|c| s(c, "id") == md.tag) else { continue };
        match own_glue(&m, &root, c) {
            Ok(Some(sh)) => {
                let r = rel(&sh);
                if !md.packages.contains(&r) {
                    md.packages.push(r);
                }
            }
            Ok(None) => {}
            Err(_) => return false,
        }
        md.tag.clear();
    }
    inst.nlp_manifest.clear();
    crate::scan::finish_mods(files, inst);
    if let Some(d) = files.parent() {
        let _ = fs::remove_dir_all(d.join("glue"));
    }
    true
}
