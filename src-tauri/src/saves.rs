//! 存档：每个实例、每个存档位一份独立文件。原版 NR0000.sl2 只读，永不写入。
//! 有无缝联机：无缝联机的 save_file_extension → NR0000.<扩展名>
//! 没有无缝联机：ME3 的 savefile → NRD-<id>-<位>.sl2
//! 封装实例：沿用它自己 ini 里的扩展名。

use crate::ini::Ini;
use crate::model::{Instance, Kind};
use serde::Serialize;
use std::fs;
use std::path::{Path, PathBuf};

pub const VANILLA: &str = "NR0000.sl2";

pub fn seamless_ini(inst: &Instance, files: &Path) -> Option<PathBuf> {
    if inst.kind == Kind::Sealed {
        let s = inst.sealed.as_ref()?;
        if s.ini.is_empty() {
            return None;
        }
        return Some(files.join(&s.ini));
    }
    if inst.seamless.is_empty() {
        return None;
    }
    Some(files.join(&inst.seamless).join("nrsc_settings.ini"))
}

/// 存档文件名（不含目录）
pub fn save_name(inst: &Instance, files: &Path) -> String {
    let slot = inst.cur_slot();
    if inst.kind == Kind::Sealed {
        let ext = seamless_ini(inst, files)
            .and_then(|p| Ini::load(&p))
            .and_then(|i| i.get("SAVE", "save_file_extension"))
            .filter(|e| !e.is_empty())
            .unwrap_or_else(|| "sl2".into());
        return format!("NR0000.{}", ext.trim_start_matches('.'));
    }
    if !inst.seamless.is_empty() {
        format!("NR0000.{}", ext_for(inst, &slot.key))
    } else {
        format!("NRD-{}-{}.sl2", inst.id, slot.key)
    }
}

pub fn ext_for(inst: &Instance, slot_key: &str) -> String {
    format!("nrd{}{}", inst.id, slot_key)
}

#[derive(Serialize)]
pub struct Backup {
    pub file: String,
    pub time: String,
    pub reason: String,
    pub size: u64,
}

pub fn backups_dir(inst_dir: &Path, slot_key: &str) -> PathBuf {
    inst_dir.join("backups").join(slot_key)
}

pub fn list_backups(inst_dir: &Path, slot_key: &str) -> Vec<Backup> {
    let mut v: Vec<Backup> = fs::read_dir(backups_dir(inst_dir, slot_key))
        .map(|r| {
            r.flatten()
                .filter(|e| e.path().is_file())
                .map(|e| {
                    let f = e.file_name().to_string_lossy().to_string();
                    // 20261207-005812-退出游戏后.bak
                    let stem = f.trim_end_matches(".bak");
                    let mut parts = stem.splitn(3, '-');
                    let d = parts.next().unwrap_or("");
                    let t = parts.next().unwrap_or("");
                    // 旧版本写下的原因，换成现在的说法
                    let reason = match parts.next().unwrap_or("") {
                        "启动游戏前" => "启动前备份",
                        "退出游戏后" => "退出后备份",
                        "导入原版前" => "覆盖原版前",
                        "还原前" => "恢复前备份",
                        r => r,
                    }
                    .to_string();
                    let time = if d.len() == 8 && t.len() >= 4 { format!("{}-{} {}:{}", &d[4..6], &d[6..8], &t[0..2], &t[2..4]) } else { stem.to_string() };
                    Backup { file: f, time, reason, size: e.metadata().map(|m| m.len()).unwrap_or(0) }
                })
                .collect()
        })
        .unwrap_or_default();
    v.sort_by(|a, b| b.file.cmp(&a.file));
    v
}

/// 拍一份快照；文件不存在就什么也不做。保留：最近 10 份 + 30 天内每天最后一份。
pub fn snapshot(save_dir: &Path, name: &str, inst_dir: &Path, slot_key: &str, reason: &str) -> Result<bool, String> {
    let src = save_dir.join(name);
    if !src.exists() {
        return Ok(false);
    }
    let dir = backups_dir(inst_dir, slot_key);
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
    fs::copy(&src, dir.join(format!("{stamp}-{reason}.bak"))).map_err(|e| e.to_string())?;
    prune(&dir);
    Ok(true)
}

fn prune(dir: &Path) {
    let mut files: Vec<String> = fs::read_dir(dir).map(|r| r.flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect()).unwrap_or_default();
    files.sort_by(|a, b| b.cmp(a));
    let today = chrono::Local::now().date_naive();
    let mut keep_days: Vec<String> = vec![];
    for (i, f) in files.iter().enumerate() {
        if i < 10 {
            continue;
        }
        let day = &f[..8.min(f.len())];
        let recent = chrono::NaiveDate::parse_from_str(day, "%Y%m%d").map(|d| (today - d).num_days() <= 30).unwrap_or(false);
        if recent && !keep_days.iter().any(|k| k == day) {
            keep_days.push(day.to_string());
            continue;
        }
        let _ = fs::remove_file(dir.join(f));
    }
}

/// 实例还没有存档时，从原版存档复制一份作为起点（只读原版，不写）。返回是否复制了。
pub fn ensure_exists(save_dir: &Path, name: &str) -> Result<bool, String> {
    let dst = save_dir.join(name);
    if dst.exists() || name == VANILLA {
        return Ok(false);
    }
    let src = save_dir.join(VANILLA);
    if !src.exists() {
        return Ok(false);
    }
    fs::copy(&src, &dst).map_err(|e| e.to_string())?;
    Ok(true)
}

/// 从原版导入：先给现有存档拍快照，再用原版覆盖
pub fn import_vanilla(save_dir: &Path, name: &str, inst_dir: &Path, slot_key: &str) -> Result<(), String> {
    if name == VANILLA {
        return Err("该整合包直接使用原版存档，无需导入。".into());
    }
    let src = save_dir.join(VANILLA);
    if !src.exists() {
        return Err("未找到原版存档 NR0000.sl2。".into());
    }
    snapshot(save_dir, name, inst_dir, slot_key, "覆盖原版前")?;
    fs::copy(&src, save_dir.join(name)).map_err(|e| e.to_string())?;
    Ok(())
}

pub fn restore(save_dir: &Path, name: &str, inst_dir: &Path, slot_key: &str, file: &str) -> Result<(), String> {
    if name == VANILLA {
        return Err("无法覆盖原版存档。".into());
    }
    let src = backups_dir(inst_dir, slot_key).join(file);
    if !src.exists() || file.contains("..") || file.contains('\\') || file.contains('/') {
        return Err("该备份文件已不存在。".into());
    }
    snapshot(save_dir, name, inst_dir, slot_key, "恢复前备份")?;
    fs::copy(&src, save_dir.join(name)).map_err(|e| e.to_string())?;
    Ok(())
}
