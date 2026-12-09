//! 几个模组带了同一份资源文件（文本、材质、贴图、菜单……）时，启动前按结构合成一份。
//!
//! 只看文件路径，不认模组：凡是两个以上启用的模组都有、内容又不一样的文件，
//! 取游戏数据包里的原版当底，交给 assets::merge 逐层三方合并。
//! 结果放在 inst_dir/fmerge/<摘要>/，作为一个排在所有模组之后的包；输入没变就直接复用。
//! regulation.bin 另有 regmerge 按参数行合并，这里跳过。

use crate::assets::{self, Ctx};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

type R<T> = Result<T, String>;

/// 改了合并规则就加一，旧缓存自动作废
const VERSION: &str = "filemerge/6";

/// 成对出现的文件：头里登记、数据另放
fn pair_of(rel: &str) -> Option<String> {
    let l = rel.to_lowercase();
    l.strip_suffix("bhd").filter(|s| !s.is_empty()).map(|s| format!("{}bdt", &rel[..s.len()]))
}

fn is_data_half(rel: &str) -> bool {
    rel.to_lowercase().ends_with("bdt")
}

/// 一个模组包里所有文件：小写相对路径 → (原样相对路径, 绝对路径)
fn listing(dir: &Path) -> BTreeMap<String, (String, PathBuf)> {
    let mut out = BTreeMap::new();
    for e in WalkDir::new(dir).into_iter().flatten().filter(|e| e.file_type().is_file()) {
        if let Ok(r) = e.path().strip_prefix(dir) {
            let rel = r.to_string_lossy().replace('\\', "/");
            out.insert(rel.to_lowercase(), (rel, e.path().to_path_buf()));
        }
    }
    out
}

/// 有哪些文件被两个以上模组带着。inputs：(模组 id, 包目录)，按加载顺序。
/// 返回 小写相对路径 → [(模组 id, 文件)]，同一个模组的多个包里后者生效。
fn overlaps(inputs: &[(String, PathBuf)]) -> BTreeMap<String, (String, Vec<(String, PathBuf)>)> {
    let mut all: BTreeMap<String, (String, Vec<(String, PathBuf)>)> = BTreeMap::new();
    for (id, dir) in inputs {
        for (k, (rel, p)) in listing(dir) {
            let e = all.entry(k).or_insert_with(|| (rel, vec![]));
            match e.1.iter_mut().find(|(m, _)| m == id) {
                Some(x) => x.1 = p,
                None => e.1.push((id.clone(), p)),
            }
        }
    }
    all.retain(|k, (_, v)| v.len() >= 2 && k != "regulation.bin" && !is_data_half(k));
    all
}

/// 一对模组之间的冲突汇总：lost 有 rows 处被 won 盖掉，涉及 tables 这些文件
pub use crate::regmerge::Clash;

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct State {
    pub clashes: Vec<Clash>,
    /// 合并出错的文件和原因；这些文件退回「后加载的整份覆盖」
    pub errors: Vec<String>,
}

pub fn state(inst_dir: &Path) -> Option<State> {
    let b = fs::read(inst_dir.join("fmerge").join("state.json")).ok()?;
    serde_json::from_slice(&b).ok()
}

fn read_pair(p: &Path, rel: &str) -> R<(Vec<u8>, Option<Vec<u8>>)> {
    let a = fs::read(p).map_err(|e| format!("无法读取 {}：{e}", p.display()))?;
    let b = match pair_of(rel) {
        Some(_) => {
            let q = p.with_file_name(pair_of(&p.file_name().unwrap_or_default().to_string_lossy()).unwrap_or_default());
            Some(fs::read(&q).map_err(|e| format!("无法读取 {}：{e}", q.display()))?)
        }
        None => None,
    };
    Ok((a, b))
}

/// 合并包目录；没有要合的就是 None
pub fn build(game_dir: &str, inputs: &[(String, PathBuf)], inst_dir: &Path) -> Option<PathBuf> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let root = inst_dir.join("fmerge");
    let ov = overlaps(inputs);
    // 内容一样的就不算
    let mut todo = vec![];
    let mut h = Sha256::new();
    h.update(VERSION);
    for (_, (rel, vers)) in &ov {
        let mut datas = vec![];
        for (m, p) in vers {
            match read_pair(p, rel) {
                Ok(d) => datas.push((m.clone(), d)),
                Err(_) => continue,
            }
        }
        if datas.len() < 2 || datas.iter().all(|(_, d)| *d == datas[0].1) {
            continue;
        }
        h.update(rel.as_bytes());
        for (m, (a, b)) in &datas {
            h.update(m.as_bytes());
            h.update(Sha256::digest(a));
            if let Some(b) = b {
                h.update(Sha256::digest(b));
            }
        }
        todo.push((rel.clone(), datas));
    }
    if todo.is_empty() {
        let _ = fs::remove_dir_all(&root);
        return None;
    }
    let key = hex::encode(&h.finalize()[..8]);
    let dir = root.join(&key);
    let done = dir.join("state.json");
    if done.is_file() {
        let _ = fs::copy(&done, root.join("state.json"));
        return Some(dir.join("mod"));
    }
    let mut st = State::default();
    let mut ctx = Ctx::new(game_dir);
    let arc = crate::gamearc::open(game_dir);
    let tmp = root.join(format!("{key}.tmp"));
    let _ = fs::remove_dir_all(&tmp);
    for (rel, datas) in todo {
        let out = tmp.join("mod").join(&rel);
        if let Some(p) = out.parent() {
            let _ = fs::create_dir_all(p);
        }
        let game_path = format!("/{rel}");
        // 游戏的 sd: 盘对应 sd 数据包，里面的路径不带 sd/
        let base = |p: &str| -> Option<Vec<u8>> {
            let a = arc.as_ref().ok()?;
            a.read(p).ok().flatten().or_else(|| p.strip_prefix("/sd/").and_then(|r| a.read(&format!("/{r}")).ok().flatten()))
        };
        let r = match pair_of(&rel) {
            Some(bdt) => {
                let (bh, bd) = (base(&game_path), base(&format!("/{bdt}")));
                let b = bh.as_deref().zip(bd.as_deref());
                let vers: Vec<(String, (Vec<u8>, Vec<u8>))> = datas.into_iter().map(|(m, (a, b))| (m, (a, b.unwrap_or_default()))).collect();
                assets::merge_split(&mut ctx, &rel, b, &vers).and_then(|(a, b)| {
                    fs::write(&out, a).map_err(|e| e.to_string())?;
                    fs::write(out.with_file_name(pair_of(&out.file_name().unwrap_or_default().to_string_lossy()).unwrap_or_default()), b).map_err(|e| e.to_string())
                })
            }
            None => {
                let b = base(&game_path);
                let vers: Vec<(String, Vec<u8>)> = datas.into_iter().map(|(m, (a, _))| (m, a)).collect();
                assets::merge(&mut ctx, &rel, "", b.as_deref(), &vers).and_then(|d| fs::write(&out, d).map_err(|e| e.to_string()))
            }
        };
        if let Err(e) = r {
            // 写不出来就不放这份，游戏照旧用最后加载的
            let _ = fs::remove_file(&out);
            st.errors.push(format!("{rel}：{e}"));
        }
    }
    // 按（被盖的，生效的）汇总
    let mut by: BTreeMap<(String, String), (usize, Vec<String>)> = BTreeMap::new();
    for x in &ctx.hits {
        let e = by.entry((x.lost.clone(), x.won.clone())).or_default();
        e.0 += 1;
        let f = x.file.rsplit('/').next().unwrap_or(&x.file).to_string();
        if !e.1.contains(&f) {
            e.1.push(f);
        }
    }
    st.clashes = by.into_iter().map(|((lost, won), (rows, tables))| Clash { lost, won, rows, tables }).collect();
    let body = serde_json::to_vec(&st).unwrap_or_default();
    let _ = fs::write(tmp.join("state.json"), &body);
    if let Ok(rd) = fs::read_dir(&root) {
        for e in rd.flatten() {
            if e.path().is_dir() && e.path() != tmp {
                let _ = fs::remove_dir_all(e.path());
            }
        }
    }
    if fs::rename(&tmp, &dir).is_err() {
        return None;
    }
    let _ = fs::write(root.join("state.json"), &body);
    Some(dir.join("mod"))
}

/// 启动用的输入：各启用模组的包，按加载顺序
pub fn inputs(inst: &crate::model::Instance, files: &Path) -> Vec<(String, PathBuf)> {
    inst.mods.iter().filter(|m| m.enabled).flat_map(|m| m.packages.iter().map(move |p| (m.id.clone(), files.join(p)))).collect()
}

/// --fmerge 调试：只做合并，打印结果
pub fn report(game_dir: &str, inputs: &[(String, PathBuf)], inst_dir: &Path) -> String {
    let ov = overlaps(inputs);
    let mut s = format!("重叠文件 {} 个\n", ov.len());
    for (_, (rel, v)) in &ov {
        s.push_str(&format!("  {rel}  ← {}\n", v.iter().map(|x| x.0.as_str()).collect::<Vec<_>>().join(", ")));
    }
    let t = std::time::Instant::now();
    let out = build(game_dir, inputs, inst_dir);
    s.push_str(&format!("用时 {:?}，结果 {:?}\n", t.elapsed(), out));
    s.push_str(&serde_json::to_string_pretty(&state(inst_dir)).unwrap_or_default());
    s
}
