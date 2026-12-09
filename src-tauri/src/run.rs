//! 启动：写 ME3 profile、拼合并补丁、拉起游戏、盯着进程、前后备份；以及联机指纹。

use crate::env;
use crate::ini::Ini;
use crate::model::{Config, Instance, Kind};
use crate::{filemerge, regmerge, saves};
use sha2::{Digest, Sha256};
use std::fs;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

fn lit(p: &Path) -> String {
    // TOML 字面量字符串，不用转义反斜杠
    format!("'{}'", p.to_string_lossy().replace('\'', "''"))
}

fn has_non_ascii(p: &Path) -> bool {
    !p.to_string_lossy().is_ascii()
}

/// 无缝联机放在含非 ASCII 字符（如中文）的路径下会出问题，这里在纯 ASCII 路径下建一个目录联接指向它
pub fn ascii_seamless(inst_dir: &Path, sc: &Path) -> PathBuf {
    if !has_non_ascii(sc) {
        return sc.to_path_buf();
    }
    let link = inst_dir.join("sc");
    if fs::metadata(link.join("nrsc.dll")).is_ok() {
        return link;
    }
    let _ = fs::remove_dir(&link);
    let _ = fs::create_dir_all(inst_dir);
    let _ = Command::new("cmd").args(["/c", "mklink", "/J"]).arg(&link).arg(sc).creation_flags(env::CREATE_NO_WINDOW).output();
    if link.join("nrsc.dll").exists() {
        link
    } else {
        sc.to_path_buf()
    }
}

/// 写 profile.me3，返回路径
pub fn write_profile(cfg: &Config, inst: &Instance) -> Result<PathBuf, String> {
    let lib = cfg.lib();
    let dir = inst.dir(&lib);
    let files = inst.files(&lib);
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let mut t = String::from("# 由 Nightreign Dock 自动生成，每次启动前重写，手动修改将被覆盖\nprofileVersion = \"v1\"\nstart_online = false\n");
    if inst.seamless.is_empty() {
        t += &format!("savefile = \"{}\"\n", saves::save_name(inst, &files));
    }
    t += "\n[[supports]]\ngame = \"nightreign\"\n";
    if !inst.seamless.is_empty() {
        let sc = ascii_seamless(&dir, &files.join(&inst.seamless));
        t += &format!("\n[[natives]]\npath = {}\nload_early = true\n", lit(&sc.join("nrsc.dll")));
    }
    for m in inst.mods.iter().filter(|m| m.enabled) {
        for n in &m.natives {
            t += &format!("\n[[natives]]\npath = {}\n", lit(&files.join(n)));
        }
    }
    let mut k = 0;
    let mut ids: Vec<String> = vec![];
    for m in inst.mods.iter().filter(|m| m.enabled) {
        for p in &m.packages {
            k += 1;
            let id = format!("nrd-{}-{}", m.id, k);
            t += &format!("\n[[packages]]\nid = \"{id}\"\npath = {}\n", lit(&files.join(p)));
            ids.push(id);
        }
    }
    // 几个模组带了同一份文件时，按结构合成一份放在最后，谁也不整份盖掉谁。
    // ME3 后扫描的包盖掉前面的同名文件；再声明一次排在所有包之后，不依赖它的排序细节
    let after = |ids: &[String]| ids.iter().map(|i| format!("{{ id = \"{i}\", optional = true }}")).collect::<Vec<_>>().join(", ");
    if let Some(m) = filemerge::build(&cfg.game_dir, &filemerge::inputs(inst, &files), &dir) {
        t += &format!("\n[[packages]]\nid = \"nrd-fmerge\"\npath = {}\nload_after = [{}]\n", lit(&m), after(&ids));
        ids.push("nrd-fmerge".into());
    }
    if let Some(m) = regmerge::build(&cfg.game_dir, &regulations(inst, &files), &dir) {
        t += &format!("\n[[packages]]\nid = \"nrd-merge\"\npath = {}\nload_after = [{}]\n", lit(&m), after(&ids));
    }
    let p = dir.join("profile.me3");
    fs::write(&p, t).map_err(|e| e.to_string())?;
    Ok(p)
}

/// 按加载顺序列出各启用模组包里的 regulation.bin
pub fn regulations(inst: &Instance, files: &Path) -> Vec<(String, PathBuf)> {
    let mut v = vec![];
    for m in inst.mods.iter().filter(|m| m.enabled) {
        for p in &m.packages {
            let r = files.join(p).join("regulation.bin");
            if r.is_file() {
                v.push((m.id.clone(), r));
            }
        }
    }
    v
}

/// 模组改了之后在后台先合好，启动时直接用缓存
pub fn warm_merge(cfg: &Config, inst: &Instance, done: impl FnOnce() + Send + 'static) {
    if inst.kind != Kind::Managed || cfg.game_dir.is_empty() {
        return;
    }
    let (cfg, inst) = (cfg.clone(), inst.clone());
    std::thread::spawn(move || {
        let lib = cfg.lib();
        let (files, dir) = (inst.files(&lib), inst.dir(&lib));
        let snap = |d: &Path| format!("{:?}{:?}", regmerge::state(d).map(|s| serde_json::to_string(&s).unwrap_or_default()), filemerge::state(d).map(|s| serde_json::to_string(&s).unwrap_or_default()));
        let before = snap(&dir);
        filemerge::build(&cfg.game_dir, &filemerge::inputs(&inst, &files), &dir);
        regmerge::build(&cfg.game_dir, &regulations(&inst, &files), &dir);
        let after = snap(&dir);
        if before != after {
            done();
        }
    });
}

/// 启动前：设好存档扩展名、没有存档就从原版复制、拍快照。返回给用户看的说明。
pub fn prepare_save(cfg: &Config, inst: &Instance) -> Result<Vec<String>, String> {
    let lib = cfg.lib();
    let files = inst.files(&lib);
    let mut notes = vec![];
    if inst.kind == Kind::Managed {
        if let Some(ini_p) = saves::seamless_ini(inst, &files) {
            let mut ini = Ini::load(&ini_p).unwrap_or_else(empty_ini);
            ini.set("SAVE", "save_file_extension", &saves::ext_for(inst, &inst.cur_slot().key));
            ini.save(&ini_p)?;
        }
    }
    let Some(sd) = env::save_dir() else {
        notes.push("尚未检测到存档目录，首次启动时将自动创建。".into());
        return Ok(notes);
    };
    let name = saves::save_name(inst, &files);
    if saves::ensure_exists(&sd, &name)? {
        notes.push(format!("已复制原版存档至 {name}，原版存档保持不变。"));
    }
    if cfg.backup_before_launch && saves::snapshot(&sd, &name, &inst.dir(&lib), &inst.cur_slot().key, "启动前备份")? {
        notes.push("已备份存档。".into());
    }
    Ok(notes)
}

fn empty_ini() -> Ini {
    let tmp = std::env::temp_dir().join("nrd-empty.ini");
    let _ = fs::write(&tmp, "[SCALING]\nhealth_scaling = 100\ndamage_scaling = 100\nposture_scaling = 100\n\n[SAVE]\nsave_file_extension = co2\n");
    Ini::load(&tmp).expect("ini")
}

/// 拉起游戏，返回子进程
pub fn spawn(cfg: &Config, inst: &Instance, me3: Option<&Path>) -> Result<std::process::Child, String> {
    let lib = cfg.lib();
    let files = inst.files(&lib);
    let dir = inst.dir(&lib);
    match inst.kind {
        Kind::Sealed => {
            let s = inst.sealed.as_ref().ok_or("缺少独立启动器配置信息。")?;
            let exe = files.join(&s.exe);
            if !exe.exists() {
                return Err(format!("未找到独立启动器：{}", exe.display()));
            }
            Command::new(&exe).current_dir(exe.parent().unwrap_or(&files)).spawn().map_err(|e| format!("无法打开独立启动器：{e}"))
        }
        Kind::Managed => {
            let me3 = me3.ok_or("未安装 Mod Engine 3。可在「更新」页安装，或在「设置」中指定 me3.exe。")?;
            let game = env::game_exe(&cfg.game_dir);
            if !game.exists() {
                return Err("未检测到游戏目录，请在「设置」中指定。".into());
            }
            let profile = write_profile(cfg, inst)?;
            let logs = dir.join("logs");
            fs::create_dir_all(&logs).map_err(|e| e.to_string())?;
            let log = logs.join(format!("launch-{}.log", chrono::Local::now().format("%Y%m%d-%H%M%S")));
            let out = fs::File::create(&log).map_err(|e| e.to_string())?;
            let err = out.try_clone().map_err(|e| e.to_string())?;
            Command::new(me3)
                .args(["launch", "-g", "nightreign", "-p"])
                .arg(&profile)
                .arg("-e")
                .arg(&game)
                .current_dir(&dir)
                .stdout(out)
                .stderr(err)
                .creation_flags(env::CREATE_NO_WINDOW)
                .spawn()
                .map_err(|e| format!("未能启动 Mod Engine 3：{e}"))
        }
    }
}

pub fn last_log_lines(inst_dir: &Path, n: usize) -> String {
    let logs = inst_dir.join("logs");
    let mut files: Vec<PathBuf> = fs::read_dir(&logs).map(|r| r.flatten().map(|e| e.path()).collect()).unwrap_or_default();
    files.sort();
    let Some(f) = files.last() else { return String::new() };
    let t = String::from_utf8_lossy(&fs::read(f).unwrap_or_default()).to_string();
    let lines: Vec<&str> = t.lines().filter(|l| !l.trim().is_empty()).collect();
    lines[lines.len().saturating_sub(n)..].join("\n")
}

// ---------------- 指纹 ----------------

fn seg(tag: &str, data: &str) -> String {
    let mut h = Sha256::new();
    h.update(tag.as_bytes());
    h.update(data.as_bytes());
    format!("{:02X}", h.finalize()[0])
}

pub struct Fp {
    pub segs: Vec<String>,
    /// 每段的说明行
    pub rows: Vec<Vec<(String, String)>>,
}

pub fn scaling(inst: &Instance, files: &Path) -> Option<(String, String, String)> {
    let ini = Ini::load(&saves::seamless_ini(inst, files)?)?;
    let g = |k: &str| ini.get("SCALING", k).unwrap_or_else(|| "100".into());
    Some((g("health_scaling"), g("damage_scaling"), g("posture_scaling")))
}

pub fn fingerprint(cfg: &Config, inst: &Instance, game_ver: &str, me3_ver: &str) -> Fp {
    let lib = cfg.lib();
    let files = inst.files(&lib);
    let sealed = inst.kind == Kind::Sealed;
    let mut rows = vec![];
    rows.push(vec![("ELDEN RING NIGHTREIGN".to_string(), if game_ver.is_empty() { "未找到".into() } else { game_ver.to_string() })]);
    let mver = if sealed { "整合包内置".to_string() } else if me3_ver.is_empty() { "未安装".into() } else { me3_ver.to_string() };
    rows.push(vec![("Mod Engine 3".into(), mver.clone())]);
    // 内容
    let (c_data, c_rows) = if sealed {
        (format!("{}|{}", inst.signature, inst.name), vec![(inst.name.clone(), crate::model::human_size(inst.size))])
    } else {
        let on: Vec<_> = inst.mods.iter().filter(|m| m.enabled && !m.packages.is_empty()).collect();
        (
            on.iter().map(|m| m.hash.as_str()).collect::<Vec<_>>().join("|"),
            on.iter().map(|m| (m.name.clone(), crate::model::human_size(m.size))).collect(),
        )
    };
    rows.push(if c_rows.is_empty() { vec![("无".into(), String::new())] } else { c_rows });
    // DLL
    let mut dlls: Vec<(String, String)> = vec![];
    let mut d_data = String::new();
    if sealed {
        let n = inst.sealed.as_ref().map(|s| s.dll_count).unwrap_or(0);
        dlls.push((inst.name.clone(), format!("{n} 个")));
        d_data = format!("{}|{n}", inst.signature);
    } else {
        if !inst.seamless.is_empty() {
            let sz = fs::metadata(files.join(&inst.seamless).join("nrsc.dll")).map(|m| m.len()).unwrap_or(0);
            d_data += &format!("nrsc.dll:{sz}|");
            dlls.push(("无缝联机".into(), "nrsc.dll".into()));
        }
        for m in inst.mods.iter().filter(|m| m.enabled && !m.natives.is_empty()) {
            for n in &m.natives {
                let sz = fs::metadata(files.join(n)).map(|x| x.len()).unwrap_or(0);
                let file = Path::new(n).file_name().unwrap_or_default().to_string_lossy().to_string();
                d_data += &format!("{}:{sz}|", file.to_lowercase());
            }
            dlls.push((m.name.clone(), format!("{} 个", m.natives.len())));
        }
    }
    rows.push(if dlls.is_empty() { vec![("无".into(), String::new())] } else { dlls });
    // 联机设置
    let (s_data, s_rows) = match scaling(inst, &files) {
        Some((h, d, p)) => (format!("{h}|{d}|{p}"), vec![("敌人血量".into(), format!("{h}%")), ("敌人伤害".into(), format!("{d}%")), ("敌人架势".into(), format!("{p}%"))]),
        None => ("none".into(), vec![("未启用".into(), String::new())]),
    };
    rows.push(s_rows);
    Fp { segs: vec![seg("g", game_ver), seg("m", &mver), seg("c", &c_data), seg("n", &d_data), seg("s", &s_data)], rows }
}
