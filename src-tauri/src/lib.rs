mod env;
mod assets;
mod extract;
mod filemerge;
mod gamearc;
mod ini;
mod model;
mod nlp;
mod pack;
mod regmerge;
mod run;
mod saves;
mod scan;
mod update;

use model::{human_size, now, Config, Instance, Kind, Library, Slot};
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, Manager, State};

pub struct App {
    cfg: Mutex<Config>,
    lib: Mutex<Library>,
    running: Mutex<Option<String>>,
    busy: Mutex<bool>,
    /// 这个版本第一次打开（新装或升级后）；NRD_BOOT=1 可强制，用来调试开场动画
    first_run: bool,
}

type R<T> = Result<T, String>;

fn when_text(t: i64) -> String {
    if t == 0 {
        return "从未游玩".into();
    }
    let d = now() - t;
    let today = chrono::Local::now().date_naive();
    let day = chrono::DateTime::from_timestamp(t, 0).map(|x| x.with_timezone(&chrono::Local).date_naive()).unwrap_or(today);
    let days = (today - day).num_days();
    if d < 120 {
        "刚刚".into()
    } else if d < 3600 {
        format!("{} 分钟前", d / 60)
    } else if days == 0 {
        format!("{} 小时前", d / 3600)
    } else if days == 1 {
        "昨天".into()
    } else if days < 7 {
        format!("{days} 天前")
    } else if days < 14 {
        "上周".into()
    } else if days < 31 {
        format!("{} 周前", days / 7)
    } else {
        day.format("%Y-%m-%d").to_string()
    }
}

/// 模组变了：后台先把 regulation.bin 合好，结果有变化就让界面刷新
fn warm(app: &AppHandle, id: &str) {
    let st = app.state::<App>();
    let cfg = st.cfg.lock().unwrap().clone();
    let Some(inst) = st.lib.lock().unwrap().get(id).ok().cloned() else { return };
    let (app, id) = (app.clone(), id.to_string());
    run::warm_merge(&cfg, &inst, move || {
        let _ = app.emit("merged", json!({ "id": id }));
    });
}

fn save_all(app: &App) -> R<()> {
    let cfg = app.cfg.lock().unwrap();
    app.lib.lock().unwrap().save(&cfg.lib())
}

fn inst_view(cfg: &Config, i: &Instance, game_ver: &str, me3_ver: &str, save_dir: Option<&Path>) -> Value {
    let lib = cfg.lib();
    let files = i.files(&lib);
    let fp = run::fingerprint(cfg, i, game_ver, me3_ver);
    let sealed = i.kind == Kind::Sealed;
    // 上次合并的结果（regulation.bin 按行、其他文件按结构）：两个模组改了同一处，被盖掉的那个记一笔
    let mut clashes: Vec<regmerge::Clash> = vec![];
    if !sealed {
        let d = i.dir(&lib);
        clashes.extend(regmerge::state(&d).map(|s| s.clashes).unwrap_or_default());
        clashes.extend(filemerge::state(&d).map(|s| s.clashes).unwrap_or_default());
    }
    let name_of = |id: &str| -> String { i.mods.iter().find(|m| m.id == id).map(|m| m.name.clone()).unwrap_or_else(|| id.to_string()) };
    let mods: Vec<Value> = i
        .mods
        .iter()
        .map(|m| {
            let mut d: Vec<String> = vec![];
            let sz = human_size(m.size);
            if !sz.is_empty() {
                d.push(sz.clone());
            }
            if !m.natives.is_empty() {
                d.push(format!("{} 个 DLL", m.natives.len()));
            }
            if sealed {
                d.push("由独立启动器管理".into());
            }
            let mut by: Vec<(String, usize)> = vec![];
            for c in clashes.iter().filter(|c| c.lost == m.id && m.enabled) {
                match by.iter_mut().find(|x| x.0 == c.won) {
                    Some(x) => x.1 += c.rows,
                    None => by.push((c.won.clone(), c.rows)),
                }
            }
            let clash: Vec<String> = by.iter().map(|(w, n)| format!("{n} 处被「{}」覆盖", name_of(w))).collect();
            json!({ "id": m.id, "n": m.name, "d": d.join(" · "), "size": sz, "dll": m.natives.len(), "on": m.enabled, "lock": m.locked || sealed, "tag": m.tag, "clash": clash.join("；") })
        })
        .collect();
    let scaling = run::scaling(i, &files).map(|(h, d, p)| json!({ "health": h, "damage": d, "posture": p }));
    let save_name = saves::save_name(i, &files);
    let save_exists = save_dir.map(|s| s.join(&save_name).exists()).unwrap_or(false);
    let build_warn = match (i.game_build, cfg.game_dir.is_empty()) {
        (Some((ts, sz)), false) => game_build(&cfg.game_dir).map(|(a, b)| a != ts || b != sz).unwrap_or(false),
        _ => false,
    };
    json!({
        "id": i.id, "name": i.name, "src": if i.src == "自带启动器" { "独立启动器" } else { i.src.as_str() }, "kind": if sealed { "独立启动器" } else { "标准" },
        "sealed": sealed, "size": human_size(i.size), "when": when_text(i.last_played),
        "dir": files.to_string_lossy(), "fp": fp.segs, "fpRows": fp.rows, "mods": mods,
        "seamless": !i.seamless.is_empty() || i.sealed.as_ref().is_some_and(|s| !s.ini.is_empty()),
        "scaling": scaling, "slots": i.slots, "slot": i.slot, "saveName": save_name, "saveExists": save_exists,
        "origin": i.origin, "buildWarn": build_warn,
        "mergeErr": if sealed { String::new() } else { regmerge::state(&i.dir(&lib)).map(|m| m.error).unwrap_or_default() },
        "extra": if sealed { format!("共 {} 个 DLL，由独立启动器管理", i.sealed.as_ref().map(|s| s.dll_count).unwrap_or(0)) } else { String::new() },
    })
}

fn game_build(game_dir: &str) -> Option<(u64, u64)> {
    use pelite::pe64::{Pe, PeFile};
    let map = pelite::FileMap::open(&env::game_exe(game_dir)).ok()?;
    let pe = PeFile::from_bytes(&map).ok()?;
    let nt = pe.nt_headers();
    Some((nt.FileHeader.TimeDateStamp as u64, nt.OptionalHeader.SizeOfImage as u64))
}

/// 开场只需要知道是不是第一次打开，不做任何检测，好让黑场立刻开始
#[tauri::command]
fn boot_info(st: State<App>) -> Value {
    json!({ "first": st.first_run })
}

#[tauri::command]
fn get_state(st: State<App>) -> R<Value> {
    let mut cfg = st.cfg.lock().unwrap().clone();
    if cfg.game_dir.is_empty() || !env::game_exe(&cfg.game_dir).exists() {
        if let Some(g) = env::detect_game_dir() {
            cfg.game_dir = g;
            let mut c = st.cfg.lock().unwrap();
            c.game_dir = cfg.game_dir.clone();
            let _ = c.save();
        }
    }
    let game_ok = !cfg.game_dir.is_empty() && env::game_exe(&cfg.game_dir).exists();
    let game_ver = if game_ok { env::game_version(&cfg.game_dir).unwrap_or_default() } else { String::new() };
    let me3 = env::find_me3(&cfg.me3_path, &cfg.lib());
    let me3_ver = me3.as_ref().and_then(|p| env::me3_version(p)).unwrap_or_default();
    let sd = env::save_dir();
    let lib = st.lib.lock().unwrap();
    let insts: Vec<Value> = lib.instances.iter().map(|i| inst_view(&cfg, i, &game_ver, &me3_ver, sd.as_deref())).collect();
    let current = if lib.instances.iter().any(|i| i.id == cfg.current) { cfg.current.clone() } else { lib.instances.first().map(|i| i.id.clone()).unwrap_or_default() };
    Ok(json!({
        "config": cfg, "current": current, "instances": insts,
        "running": *st.running.lock().unwrap(),
        "busy": *st.busy.lock().unwrap(),
        // 调试：NRD_PAGE=saves 之类，启动时直接打开那一页
        "startPage": std::env::var("NRD_PAGE").unwrap_or_default(),
        "env": {
            "gameDir": cfg.game_dir, "gameOk": game_ok, "gameVersion": game_ver,
            "me3Path": me3.map(|p| p.to_string_lossy().to_string()).unwrap_or_default(), "me3Version": me3_ver,
            "saveDir": sd.map(|p| p.to_string_lossy().to_string()).unwrap_or_default(),
            "libraryDir": cfg.library_dir, "version": update::NRD_VERSION,
        }
    }))
}

#[tauri::command]
fn set_config(st: State<App>, key: String, value: Value) -> R<()> {
    let mut c = st.cfg.lock().unwrap();
    match key.as_str() {
        "game_dir" => {
            let v = value.as_str().unwrap_or("").to_string();
            // 允许选到 Game 子目录
            let v = if Path::new(&v).join("nightreign.exe").exists() { Path::new(&v).parent().map(|p| p.to_string_lossy().to_string()).unwrap_or(v) } else { v };
            if !env::game_exe(&v).exists() {
                return Err("所选目录中未找到 Game\\nightreign.exe。".into());
            }
            c.game_dir = v;
        }
        "me3_path" => c.me3_path = value.as_str().unwrap_or("").to_string(),
        "library_dir" => {
            let v = value.as_str().unwrap_or("").to_string();
            if !v.is_ascii() {
                return Err("库目录仅支持纯英文路径。".into());
            }
            if !st.lib.lock().unwrap().instances.is_empty() {
                return Err("库中已存在整合包，请先移除后再更改库目录。".into());
            }
            c.library_dir = v;
            *st.lib.lock().unwrap() = Library::load(&c.lib());
        }
        "sound" => c.sound = value.as_bool().unwrap_or(true),
        "backup_before_launch" => c.backup_before_launch = value.as_bool().unwrap_or(true),
        "hero_art" => c.hero_art = value.as_bool().unwrap_or(true),
        "auto_update_check" => c.auto_update_check = value.as_bool().unwrap_or(true),
        "current" => c.current = value.as_str().unwrap_or("").to_string(),
        _ => return Err(format!("未知设置项：{key}")),
    }
    c.save()
}

fn unique_name(lib: &Library, name: &str, skip: &str) -> String {
    let taken = |n: &str| lib.instances.iter().any(|i| i.id != skip && i.name == n);
    if !taken(name) {
        return name.to_string();
    }
    (2..).map(|k| format!("{name} ({k})")).find(|n| !taken(n)).unwrap()
}

fn fresh_id(lib: &Library, libdir: &Path) -> String {
    loop {
        let id = model::new_id();
        if !lib.instances.iter().any(|i| i.id == id) && !libdir.join("instances").join(&id).exists() {
            return id;
        }
    }
}

/// 导入一个来源，返回 (实例, 说明)
fn import_one(app: &AppHandle, src: &Path) -> R<(Instance, Vec<String>)> {
    let st = app.state::<App>();
    let (libdir, remembered) = {
        let c = st.cfg.lock().unwrap();
        (c.lib(), c.remembered_names.clone())
    };
    if !libdir.to_string_lossy().is_ascii() {
        return Err("当前库目录包含非英文字符，请在「设置」中重新指定。".into());
    }
    let origin = src.file_name().unwrap_or_default().to_string_lossy().to_string();
    let id = fresh_id(&st.lib.lock().unwrap(), &libdir);
    // 进度节流：同一阶段每 0.2% 或每 150ms 发一次，换阶段立即发
    let last = Mutex::new((String::new(), -1f64, std::time::Instant::now()));
    let emit_b = |stage: &str, done: u64, total: u64| {
        let p = if total > 0 { done as f64 / total as f64 } else { 0.0 };
        let mut l = last.lock().unwrap();
        if l.0 == stage && p - l.1 < 0.002 && l.2.elapsed().as_millis() < 150 && p < 1.0 {
            return;
        }
        *l = (stage.to_string(), p, std::time::Instant::now());
        let _ = app.emit("import", json!({ "state": "progress", "origin": origin, "stage": stage, "p": p,
            "done": human_size(done), "total": if total > 0 { human_size(total) } else { String::new() } }));
    };
    let emit = |stage: &str, p: f64| emit_b(stage, (p * 1000.0) as u64, if p > 0.0 { 1000 } else { 0 });
    let mut scan_res: Option<scan::Scan> = None;
    // 文件夹：先原地看一眼，自带启动器的封装包不复制，直接用原位置
    if src.is_dir() {
        emit("识别中", 0.0);
        if let Ok(s) = scan::analyze(src, &origin, &remembered) {
            if s.inst.kind == Kind::Sealed {
                let mut s = s;
                s.inst.external = src.to_string_lossy().to_string();
                scan_res = Some(s);
            }
        }
    }
    let mut s = match scan_res {
        Some(s) => s,
        None => {
            let files = libdir.join("instances").join(&id).join("files");
            let _ = fs::remove_dir_all(&files);
            let r = extract::bring_in(src, &files, &|a, b| emit_b(if src.is_dir() { "复制中" } else { "解压中" }, a, b));
            if let Err(e) = r {
                let _ = fs::remove_dir_all(libdir.join("instances").join(&id));
                return Err(e);
            }
            emit("识别中", 1.0);
            match pack::restore(&files, &origin) {
                Ok(Some(mut inst)) => {
                    inst.id = id;
                    inst.size = scan::dir_size(&files);
                    return Ok((inst, vec!["已按 nrd.json 还原模组顺序、启用状态与联机设置。".into()]));
                }
                Ok(None) => {}
                Err(e) => {
                    let _ = fs::remove_dir_all(libdir.join("instances").join(&id));
                    return Err(e);
                }
            }
            match scan::analyze(&files, &origin, &remembered) {
                Ok(s) => s,
                Err(e) => {
                    let _ = fs::remove_dir_all(libdir.join("instances").join(&id));
                    return Err(e);
                }
            }
        }
    };
    s.inst.id = id;
    let files = s.inst.files(&libdir);
    s.inst.size = scan::dir_size(&files);
    Ok((s.inst, s.notes))
}

#[tauri::command]
fn import_paths(app: AppHandle, paths: Vec<String>) -> R<()> {
    {
        let st = app.state::<App>();
        let mut b = st.busy.lock().unwrap();
        if *b {
            return Err("上一项导入尚未完成。".into());
        }
        *b = true;
    }
    std::thread::spawn(move || {
        for p in paths {
            let src = PathBuf::from(&p);
            let origin = src.file_name().unwrap_or_default().to_string_lossy().to_string();
            match import_one(&app, &src) {
                Ok((mut inst, notes)) => {
                    let st = app.state::<App>();
                    let id = inst.id.clone();
                    {
                        let mut lib = st.lib.lock().unwrap();
                        if inst.name.trim().is_empty() {
                            let n = (1..).find(|k| !lib.instances.iter().any(|i| i.name == format!("未命名整合包 {k}"))).unwrap();
                            inst.name = format!("未命名整合包 {n}");
                        }
                        inst.name = unique_name(&lib, &inst.name, &inst.id);
                        lib.instances.push(inst.clone());
                    }
                    st.cfg.lock().unwrap().current = id.clone();
                    let _ = st.cfg.lock().unwrap().save();
                    let _ = save_all(&st);
                    let _ = app.emit("import", json!({ "state": "done", "origin": origin, "id": id, "name": inst.name, "notes": notes }));
                }
                Err(e) => {
                    let _ = app.emit("import", json!({ "state": "error", "origin": origin, "error": e }));
                }
            }
        }
        *app.state::<App>().busy.lock().unwrap() = false;
    });
    Ok(())
}

#[tauri::command]
fn import_mod(app: AppHandle, id: String, paths: Vec<String>) -> R<()> {
    std::thread::spawn(move || {
        let st = app.state::<App>();
        let libdir = st.cfg.lock().unwrap().lib();
        for p in paths {
            let src = PathBuf::from(&p);
            let origin = src.file_name().unwrap_or_default().to_string_lossy().to_string();
            let res = (|| -> R<String> {
                let (files, sealed) = {
                    let lib = st.lib.lock().unwrap();
                    let i = lib.get(&id)?;
                    (i.files(&libdir), i.kind == Kind::Sealed || !i.external.is_empty())
                };
                if sealed {
                    return Err("当前整合包使用独立启动器，不支持在此添加模组。".into());
                }
                let sub = files.join("added").join(format!("{}-{}", chrono::Local::now().format("%Y%m%d%H%M%S"), model::new_id()));
                extract::bring_in(&src, &sub, &|a, b| {
                    let _ = app.emit("import", json!({ "state": "progress", "origin": origin, "stage": "复制中", "p": if b > 0 { a as f64 / b as f64 } else { 0.0 } }));
                })?;
                let mods = match pack::mods_in(&files, &sub).and_then(|m| m.map(Ok).unwrap_or_else(|| scan::analyze_mod(&files, &sub, &origin))) {
                    Ok(m) => m,
                    Err(e) => {
                        let _ = fs::remove_dir_all(&sub);
                        return Err(e);
                    }
                };
                let mut lib = st.lib.lock().unwrap();
                let inst = lib.get_mut(&id)?;
                let mut names = vec![];
                for mut m in mods {
                    m.id = inst.new_mod_id();
                    names.push(m.name.clone());
                    inst.mods.push(m);
                }
                inst.size = scan::dir_size(&files);
                Ok(names.join("、"))
            })();
            let _ = save_all(&st);
            match res {
                Ok(n) => {
                    warm(&app, &id);
                    let _ = app.emit("import", json!({ "state": "done", "origin": origin, "id": id, "name": n, "mod": true, "notes": [] }));
                }
                Err(e) => {
                    let _ = app.emit("import", json!({ "state": "error", "origin": origin, "error": e }));
                }
            }
        }
    });
    Ok(())
}

/// 打包成 .nrpack：后台线程，进度走 "export" 事件
#[tauri::command]
fn export_pack(app: AppHandle, id: String, name: String, path: String) -> R<()> {
    let st = app.state::<App>();
    let libdir = st.cfg.lock().unwrap().lib();
    let mut inst = st.lib.lock().unwrap().get(&id)?.clone();
    if !name.trim().is_empty() {
        inst.name = name.trim().to_string();
    }
    std::thread::spawn(move || {
        let files = inst.files(&libdir);
        let out = PathBuf::from(&path);
        let last = std::sync::Mutex::new(0f64);
        let r = pack::export(&inst, &files, &out, &|a, b| {
            let p = if b > 0 { a as f64 / b as f64 } else { 0.0 };
            let mut l = last.lock().unwrap();
            if p - *l > 0.005 || p >= 1.0 {
                *l = p;
                let _ = app.emit("export", json!({ "state": "progress", "id": inst.id, "p": p }));
            }
        });
        let _ = match r {
            Ok(n) => app.emit("export", json!({ "state": "done", "id": inst.id, "path": path, "size": human_size(n) })),
            Err(e) => app.emit("export", json!({ "state": "error", "id": inst.id, "error": e })),
        };
    });
    Ok(())
}

/// 库里现成的无缝联机（各整合包里带的 nrsc.dll），新建整合包时可以直接拿来用。同一个版本只列一次
#[tauri::command]
fn seamless_sources(st: State<App>) -> Vec<Value> {
    let libdir = st.cfg.lock().unwrap().lib();
    let lib = st.lib.lock().unwrap();
    let mut seen = std::collections::HashSet::new();
    let mut out = vec![];
    for i in &lib.instances {
        if i.seamless.is_empty() {
            continue;
        }
        let dir = i.files(&libdir).join(&i.seamless);
        let dll = dir.join("nrsc.dll");
        let Ok(m) = fs::metadata(&dll) else { continue };
        let ver = env::pe_version(&dll).map(|v| v.1).unwrap_or_default();
        if seen.insert((m.len(), ver.clone())) {
            out.push(json!({ "from": i.name, "path": dir.to_string_lossy(), "version": ver }));
        }
    }
    out
}

/// RevenantFix（RogoShum，MIT）：无缝联机的补丁层，断线重连和 4 人以上的修复。
/// 和无缝联机一样，只从已导入的整合包里取；同一版本只列一次
const REVENANT: &str = "RevenantFix.dll";
pub const REVENANT_NAME: &str = "重连与多人修复";

fn find_revenant(root: &Path) -> Option<PathBuf> {
    walkdir::WalkDir::new(root).max_depth(12).into_iter().flatten()
        .find(|e| e.file_type().is_file() && e.file_name().to_string_lossy().eq_ignore_ascii_case(REVENANT))
        .map(|e| e.path().to_path_buf())
}

#[tauri::command]
async fn revenant_sources(st: State<'_, App>) -> R<Vec<Value>> {
    let libdir = st.cfg.lock().unwrap().lib();
    let list: Vec<(String, PathBuf)> = st.lib.lock().unwrap().instances.iter().map(|i| (i.name.clone(), i.files(&libdir))).collect();
    let mut seen = std::collections::HashSet::new();
    let mut out = vec![];
    for (name, files) in list {
        let Some(dll) = find_revenant(&files) else { continue };
        let Ok(m) = fs::metadata(&dll) else { continue };
        let ver = env::pe_version(&dll).map(|v| v.1).unwrap_or_default();
        if seen.insert((m.len(), ver.clone())) {
            out.push(json!({ "from": name, "path": dll.parent().unwrap().to_string_lossy(), "version": ver }));
        }
    }
    Ok(out)
}

/// 把 RevenantFix 所在文件夹（dll + ini + 许可）复制进整合包，作为一个模组放在最前面（紧跟无缝联机加载）
fn put_revenant(libdir: &Path, lib: &mut Library, id: &str, src: &Path) -> R<()> {
    let inst = lib.get_mut(id)?;
    if inst.kind == Kind::Sealed || !inst.external.is_empty() {
        return Err("当前整合包使用独立启动器，无法修改。".into());
    }
    if !src.join(REVENANT).exists() {
        return Err("未找到 RevenantFix.dll。".into());
    }
    let files = inst.files(libdir);
    let dst = files.join("RevenantFix");
    let _ = fs::remove_dir_all(&dst);
    fs::create_dir_all(&dst).map_err(|e| e.to_string())?;
    for e in fs::read_dir(src).map_err(|e| e.to_string())?.flatten() {
        if e.path().is_file() {
            fs::copy(e.path(), dst.join(e.file_name())).map_err(|e| e.to_string())?;
        }
    }
    let low = REVENANT.to_ascii_lowercase();
    inst.mods.retain(|m| !m.natives.iter().any(|n| n.to_ascii_lowercase().ends_with(&low)));
    let mid = inst.new_mod_id();
    inst.mods.insert(0, model::Mod { id: mid, name: REVENANT_NAME.into(), natives: vec![format!("RevenantFix\\{REVENANT}")], ..Default::default() });
    scan::finish_mods(&files, inst);
    inst.size = scan::dir_size(&files);
    Ok(())
}

#[tauri::command]
fn add_revenant(st: State<App>, id: String, path: String) -> R<()> {
    let libdir = st.cfg.lock().unwrap().lib();
    put_revenant(&libdir, &mut st.lib.lock().unwrap(), &id, Path::new(&path))?;
    save_all(&st)
}

/// 维护：给已有的整合包补上 RevenantFix（从库里别的整合包取）。不开窗口
pub fn debug_add_revenant(id: &str) {
    let cfg = Config::load();
    let libdir = cfg.lib();
    let mut lib = Library::load(&libdir);
    let src = lib.instances.iter().filter(|i| i.id != id).find_map(|i| find_revenant(&i.files(&libdir)));
    let Some(src) = src else { return println!("库中未找到 RevenantFix") };
    let r = put_revenant(&libdir, &mut lib, id, src.parent().unwrap()).and_then(|_| lib.save(&libdir));
    println!("{:?} <- {}", r, src.display());
}

#[tauri::command]
fn create_instance(st: State<App>, name: String) -> R<String> {
    let libdir = st.cfg.lock().unwrap().lib();
    let id = {
        let mut lib = st.lib.lock().unwrap();
        let id = fresh_id(&lib, &libdir);
        let mut i = Instance { id: id.clone(), src: "空白整合包".into(), name_source: "user".into(), ..Default::default() };
        i.name = unique_name(&lib, if name.trim().is_empty() { "新建整合包" } else { name.trim() }, &id);
        fs::create_dir_all(i.files(&libdir)).map_err(|e| e.to_string())?;
        lib.instances.push(i);
        id
    };
    st.cfg.lock().unwrap().current = id.clone();
    let _ = st.cfg.lock().unwrap().save();
    save_all(&st)?;
    Ok(id)
}

#[tauri::command]
fn rename_instance(st: State<App>, id: String, name: String) -> R<()> {
    let name = name.trim().to_string();
    if name.is_empty() {
        return Err("名称不能为空。".into());
    }
    let sig = {
        let mut lib = st.lib.lock().unwrap();
        let n = unique_name(&lib, &name, &id);
        let i = lib.get_mut(&id)?;
        i.name = n;
        i.name_source = "user".into();
        i.signature.clone()
    };
    if !sig.is_empty() {
        let mut c = st.cfg.lock().unwrap();
        c.remembered_names.insert(sig, name);
        c.save()?;
    }
    save_all(&st)
}

#[tauri::command]
fn remove_instance(st: State<App>, id: String) -> R<()> {
    if st.running.lock().unwrap().as_deref() == Some(id.as_str()) {
        return Err("游戏正在运行，请先退出游戏。".into());
    }
    let libdir = st.cfg.lock().unwrap().lib();
    let inst = {
        let mut lib = st.lib.lock().unwrap();
        let pos = lib.instances.iter().position(|i| i.id == id).ok_or("未找到该整合包。")?;
        lib.instances.remove(pos)
    };
    // 只删库里的副本、备份和日志；原地使用的外部文件夹和游戏存档目录里的存档都不动
    let dir = inst.dir(&libdir);
    if dir.starts_with(libdir.join("instances")) {
        let _ = fs::remove_dir_all(&dir);
    }
    save_all(&st)
}

#[tauri::command]
fn toggle_mod(app: AppHandle, st: State<App>, id: String, mod_id: String, on: bool) -> R<()> {
    {
        let mut lib = st.lib.lock().unwrap();
        let i = lib.get_mut(&id)?;
        let m = i.mods.iter_mut().find(|m| m.id == mod_id).ok_or("未找到该模组。")?;
        if m.locked || i.kind == Kind::Sealed {
            return Err("该模组已锁定。".into());
        }
        m.enabled = on;
    }
    save_all(&st)?;
    warm(&app, &id);
    Ok(())
}

#[tauri::command]
fn reorder_mods(app: AppHandle, st: State<App>, id: String, order: Vec<String>) -> R<()> {
    {
        let mut lib = st.lib.lock().unwrap();
        let i = lib.get_mut(&id)?;
        let mut v = vec![];
        for oid in &order {
            if let Some(p) = i.mods.iter().position(|m| &m.id == oid) {
                v.push(i.mods.remove(p));
            }
        }
        v.append(&mut i.mods);
        i.mods = v;
    }
    save_all(&st)?;
    warm(&app, &id);
    Ok(())
}

#[tauri::command]
fn remove_mod(app: AppHandle, st: State<App>, id: String, mod_id: String) -> R<()> {
    {
        let libdir = st.cfg.lock().unwrap().lib();
        let mut lib = st.lib.lock().unwrap();
        let i = lib.get_mut(&id)?;
        if i.kind == Kind::Sealed {
            return Err("当前整合包使用独立启动器，不支持在此移除模组。".into());
        }
        let p = i.mods.iter().position(|m| m.id == mod_id).ok_or("未找到该模组。")?;
        let m = i.mods.remove(p);
        // 只删后来加进来的（added\…）；整合包自带的留着，以后可能还要
        let files = i.files(&libdir);
        for d in m.packages.iter().chain(m.natives.iter()) {
            if d.starts_with("added\\") {
                let top: PathBuf = Path::new(d).components().take(2).collect();
                let _ = fs::remove_dir_all(files.join(top));
            }
        }
    }
    save_all(&st)?;
    warm(&app, &id);
    Ok(())
}

#[tauri::command]
fn open_path(path: String) {
    env::open_in_explorer(Path::new(&path));
}

#[tauri::command]
fn open_logs(st: State<App>, id: String) -> R<()> {
    let libdir = st.cfg.lock().unwrap().lib();
    let lib = st.lib.lock().unwrap();
    let d = lib.get(&id)?.dir(&libdir).join("logs");
    let _ = fs::create_dir_all(&d);
    env::open_in_explorer(&d);
    Ok(())
}

#[tauri::command]
fn launch(app: AppHandle, id: String) -> R<Vec<String>> {
    let st = app.state::<App>();
    if st.running.lock().unwrap().is_some() || env::is_game_running() {
        return Err("游戏已在运行中。".into());
    }
    let cfg = st.cfg.lock().unwrap().clone();
    let inst = st.lib.lock().unwrap().get(&id)?.clone();
    if !cfg.game_dir.is_empty() && !env::game_exe(&cfg.game_dir).exists() && inst.kind == Kind::Managed {
        return Err("游戏目录中未找到 nightreign.exe，请在「设置」中重新指定。".into());
    }
    let me3 = env::find_me3(&cfg.me3_path, &cfg.lib());
    let notes = run::prepare_save(&cfg, &inst)?;
    let mut child = run::spawn(&cfg, &inst, me3.as_deref())?;
    *st.running.lock().unwrap() = Some(id.clone());
    let _ = app.emit("run", json!({ "id": id, "state": "starting" }));
    let app2 = app.clone();
    std::thread::spawn(move || {
        let st = app2.state::<App>();
        let sealed = inst.kind == Kind::Sealed;
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(if sealed { 1800 } else { 150 });
        let mut started = false;
        let mut failed: Option<String> = None;
        while std::time::Instant::now() < deadline {
            if env::is_game_running() {
                started = true;
                break;
            }
            if let Ok(Some(status)) = child.try_wait() {
                // ME3 结束了但游戏没起来 → 失败；封装包的启动器自己关了 → 用户没开游戏
                if !sealed {
                    std::thread::sleep(std::time::Duration::from_secs(3));
                    if env::is_game_running() {
                        started = true;
                        break;
                    }
                    let tail = run::last_log_lines(&inst.dir(&cfg.lib()), 12);
                    failed = Some(format!("Mod Engine 3 异常退出（{status}），游戏未能启动。\n{tail}"));
                } else {
                    failed = Some(String::new());
                }
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(800));
        }
        if started {
            {
                let mut lib = st.lib.lock().unwrap();
                if let Ok(i) = lib.get_mut(&inst.id) {
                    i.last_played = now();
                }
            }
            let _ = save_all(&st);
            let _ = app2.emit("run", json!({ "id": inst.id, "state": "running" }));
            while env::is_game_running() {
                std::thread::sleep(std::time::Duration::from_secs(2));
            }
            if let Some(sd) = env::save_dir() {
                let name = saves::save_name(&inst, &inst.files(&cfg.lib()));
                let _ = saves::snapshot(&sd, &name, &inst.dir(&cfg.lib()), &inst.cur_slot().key, "退出后备份");
            }
            *st.running.lock().unwrap() = None;
            let _ = app2.emit("run", json!({ "id": inst.id, "state": "exited" }));
        } else {
            *st.running.lock().unwrap() = None;
            let msg = failed.unwrap_or_else(|| "启动超时，未检测到游戏进程。".into());
            let _ = app2.emit("run", json!({ "id": inst.id, "state": if msg.is_empty() { "closed" } else { "failed" }, "error": msg }));
        }
    });
    Ok(notes)
}

// ---------------- 联机设定 ----------------

#[tauri::command]
fn coop_get(st: State<App>, id: String) -> R<Value> {
    let libdir = st.cfg.lock().unwrap().lib();
    let lib = st.lib.lock().unwrap();
    let i = lib.get(&id)?;
    let files = i.files(&libdir);
    let Some(p) = saves::seamless_ini(i, &files) else { return Ok(json!({ "has": false })) };
    let ini = ini::Ini::load(&p);
    let g = |s: &str, k: &str, d: &str| ini.as_ref().and_then(|x| x.get(s, k)).unwrap_or_else(|| d.to_string());
    Ok(json!({
        "has": true, "file": p.to_string_lossy(), "readonly": i.kind == Kind::Sealed,
        "health": g("SCALING", "health_scaling", "100"), "damage": g("SCALING", "damage_scaling", "100"), "posture": g("SCALING", "posture_scaling", "100"),
        "ext": g("SAVE", "save_file_extension", "co2"),
        "entries": ini.map(|x| x.entries()).unwrap_or_default(),
    }))
}

#[tauri::command]
fn coop_set(st: State<App>, id: String, values: serde_json::Map<String, Value>) -> R<()> {
    let libdir = st.cfg.lock().unwrap().lib();
    let lib = st.lib.lock().unwrap();
    let i = lib.get(&id)?;
    if i.kind == Kind::Sealed {
        return Err("当前整合包使用独立启动器，请在其中修改联机设置。".into());
    }
    let p = saves::seamless_ini(i, &i.files(&libdir)).ok_or("该整合包未包含无缝联机。")?;
    let mut ini = ini::Ini::load(&p).ok_or("无法读取 nrsc_settings.ini。")?;
    for (k, v) in values {
        let key = match k.as_str() {
            "health" => "health_scaling",
            "damage" => "damage_scaling",
            "posture" => "posture_scaling",
            _ => return Err(format!("未知设置项：{k}")),
        };
        let n = v.as_str().map(|s| s.to_string()).or_else(|| v.as_i64().map(|x| x.to_string())).unwrap_or_default();
        let x: i64 = n.parse().map_err(|_| "倍率必须为整数。".to_string())?;
        if !(0..=1000).contains(&x) {
            return Err("倍率须为 0 至 1000 之间的整数。".into());
        }
        ini.set("SCALING", key, &x.to_string());
    }
    ini.save(&p)
}

/// 给没有无缝联机的整合包加上：选 nrsc.dll、它所在的文件夹或 zip
#[tauri::command]
fn add_seamless(st: State<App>, id: String, path: String) -> R<()> {
    let libdir = st.cfg.lock().unwrap().lib();
    let files = {
        let lib = st.lib.lock().unwrap();
        let i = lib.get(&id)?;
        if i.kind == Kind::Sealed {
            return Err("当前整合包使用独立启动器，无法修改。".into());
        }
        i.files(&libdir)
    };
    let src = PathBuf::from(&path);
    let tmp = files.join("_seamless_in");
    let _ = fs::remove_dir_all(&tmp);
    let from = if src.is_file() && src.extension().is_some_and(|e| e.eq_ignore_ascii_case("dll")) { src.parent().unwrap().to_path_buf() } else { src.clone() };
    extract::bring_in(&from, &tmp, &|_, _| {})?;
    let dll = walkdir::WalkDir::new(&tmp).into_iter().flatten().find(|e| e.file_name().to_string_lossy().eq_ignore_ascii_case("nrsc.dll")).map(|e| e.path().to_path_buf());
    let Some(dll) = dll else {
        let _ = fs::remove_dir_all(&tmp);
        return Err("未找到 nrsc.dll。".into());
    };
    let dst = files.join("SeamlessCoop");
    let _ = fs::remove_dir_all(&dst);
    fs::rename(dll.parent().unwrap(), &dst).map_err(|e| e.to_string())?;
    let _ = fs::remove_dir_all(&tmp);
    if !dst.join("nrsc_settings.ini").exists() {
        fs::write(dst.join("nrsc_settings.ini"), "[GAMEPLAY]\n\n[SCALING]\n\nhealth_scaling = 100\n\ndamage_scaling = 100\n\nposture_scaling = 100\n\n[SAVE]\n\nsave_file_extension = co2\n").map_err(|e| e.to_string())?;
    }
    {
        let mut lib = st.lib.lock().unwrap();
        lib.get_mut(&id)?.seamless = "SeamlessCoop".into();
    }
    save_all(&st)
}

// ---------------- 存档 ----------------

#[tauri::command]
fn saves_get(st: State<App>, id: String) -> R<Value> {
    let libdir = st.cfg.lock().unwrap().lib();
    let lib = st.lib.lock().unwrap();
    let i = lib.get(&id)?;
    let files = i.files(&libdir);
    let sd = env::save_dir();
    let name = saves::save_name(i, &files);
    let (exists, size, modified) = sd
        .as_ref()
        .and_then(|d| fs::metadata(d.join(&name)).ok())
        .map(|m| {
            let t = m.modified().ok().map(|t| chrono::DateTime::<chrono::Local>::from(t).format("%m-%d %H:%M").to_string()).unwrap_or_default();
            (true, m.len(), t)
        })
        .unwrap_or((false, 0, String::new()));
    Ok(json!({
        "saveDir": sd.as_ref().map(|p| p.to_string_lossy().to_string()).unwrap_or_default(),
        "name": name, "exists": exists, "size": human_size(size), "modified": modified,
        "vanilla": sd.as_ref().is_some_and(|d| d.join(saves::VANILLA).exists()),
        "slots": i.slots.iter().enumerate().map(|(k, sl)| {
            let mut c = i.clone();
            c.slot = k;
            let n = saves::save_name(&c, &files);
            let m = sd.as_ref().and_then(|d| fs::metadata(d.join(&n)).ok());
            let bk = saves::list_backups(&i.dir(&libdir), &sl.key);
            json!({
                "name": sl.name, "key": sl.key, "file": n, "exists": m.is_some(),
                "size": m.as_ref().map(|m| human_size(m.len())).unwrap_or_default(),
                "modified": m.and_then(|m| m.modified().ok()).map(|t| chrono::DateTime::<chrono::Local>::from(t).format("%m-%d %H:%M").to_string()).unwrap_or_default(),
                "backups": bk.len(),
            })
        }).collect::<Vec<_>>(),
        "slot": i.slot, "sealed": i.kind == Kind::Sealed,
        "backups": saves::list_backups(&i.dir(&libdir), &i.cur_slot().key),
    }))
}

fn save_ctx(st: &State<App>, id: &str) -> R<(PathBuf, String, PathBuf, String)> {
    let libdir = st.cfg.lock().unwrap().lib();
    let lib = st.lib.lock().unwrap();
    let i = lib.get(id)?;
    let sd = env::save_dir().ok_or("未检测到存档目录，请先运行一次游戏。")?;
    Ok((sd, saves::save_name(i, &i.files(&libdir)), i.dir(&libdir), i.cur_slot().key.clone()))
}

fn not_running(st: &State<App>) -> R<()> {
    if st.running.lock().unwrap().is_some() || env::is_game_running() {
        return Err("游戏正在运行，请先退出游戏。".into());
    }
    Ok(())
}

#[tauri::command]
fn backup_now(st: State<App>, id: String) -> R<bool> {
    let (sd, name, dir, key) = save_ctx(&st, &id)?;
    saves::snapshot(&sd, &name, &dir, &key, "手动备份")
}

#[tauri::command]
fn backup_restore(st: State<App>, id: String, file: String) -> R<()> {
    not_running(&st)?;
    let (sd, name, dir, key) = save_ctx(&st, &id)?;
    saves::restore(&sd, &name, &dir, &key, &file)
}

#[tauri::command]
fn save_import_vanilla(st: State<App>, id: String) -> R<()> {
    not_running(&st)?;
    let (sd, name, dir, key) = save_ctx(&st, &id)?;
    saves::import_vanilla(&sd, &name, &dir, &key)
}

#[tauri::command]
fn slot_select(st: State<App>, id: String, index: usize) -> R<()> {
    not_running(&st)?;
    {
        let mut lib = st.lib.lock().unwrap();
        let i = lib.get_mut(&id)?;
        if index >= i.slots.len() {
            return Err("未找到该存档位。".into());
        }
        i.slot = index;
    }
    save_all(&st)
}

#[tauri::command]
fn slot_add(st: State<App>, id: String, name: String) -> R<usize> {
    let idx = {
        let mut lib = st.lib.lock().unwrap();
        let i = lib.get_mut(&id)?;
        if i.kind == Kind::Sealed {
            return Err("当前整合包使用独立启动器，仅使用其独立存档。".into());
        }
        if i.slots.len() >= 8 {
            return Err("最多支持 8 个存档位。".into());
        }
        let key = (b'a'..=b'z').map(|c| (c as char).to_string()).find(|k| !i.slots.iter().any(|s| &s.key == k)).unwrap();
        let n = if name.trim().is_empty() { format!("存档 {}", i.slots.len() + 1) } else { name.trim().to_string() };
        i.slots.push(Slot { name: n, key });
        i.slots.len() - 1
    };
    save_all(&st)?;
    Ok(idx)
}

#[tauri::command]
fn slot_rename(st: State<App>, id: String, index: usize, name: String) -> R<()> {
    {
        let mut lib = st.lib.lock().unwrap();
        let i = lib.get_mut(&id)?;
        let s = i.slots.get_mut(index).ok_or("未找到该存档位。")?;
        if !name.trim().is_empty() {
            s.name = name.trim().to_string();
        }
    }
    save_all(&st)
}

// ---------------- 更新 ----------------

#[tauri::command]
async fn update_check(app: AppHandle) -> R<Value> {
    let st = app.state::<App>();
    let (me3p, libdir) = {
        let c = st.cfg.lock().unwrap();
        (c.me3_path.clone(), c.lib())
    };
    let me3 = env::find_me3(&me3p, &libdir);
    let cur = me3.as_ref().and_then(|p| env::me3_version(p)).unwrap_or_default();
    let (latest, nrd) = tauri::async_runtime::spawn_blocking(|| (update::me3_latest(), update::nrd_latest())).await.map_err(|e| e.to_string())?;
    let latest = latest?;
    let nrd = nrd.unwrap_or(None);
    Ok(json!({
        "nrd": { "current": update::NRD_VERSION, "latest": nrd.as_ref().map(|l| l.version.clone()), "channel": !update::NRD_REPO.is_empty(),
                 "page": format!("https://github.com/{}/releases/latest", update::NRD_REPO),
                 "newer": nrd.as_ref().is_some_and(|l| update::newer(&l.version, update::NRD_VERSION)) },
        "me3": { "current": cur, "path": me3.map(|p| p.to_string_lossy().to_string()).unwrap_or_default(), "latest": latest.version,
                 "size": human_size(latest.size), "newer": cur.is_empty() || update::newer(&latest.version, &cur), "notes": latest.notes },
    }))
}

#[tauri::command]
fn me3_install(app: AppHandle) -> R<()> {
    std::thread::spawn(move || {
        let res = (|| -> R<String> {
            let st = app.state::<App>();
            if env::is_game_running() {
                return Err("游戏正在运行，请先退出游戏。".into());
            }
            let libdir = st.cfg.lock().unwrap().lib();
            let l = update::me3_latest()?;
            let exe = update::install_me3(&libdir, &l, |a, b| {
                let _ = app.emit("update", json!({ "state": "progress", "p": if b > 0 { a as f64 / b as f64 } else { 0.0 } }));
            })?;
            let mut c = st.cfg.lock().unwrap();
            c.me3_path = exe.to_string_lossy().to_string();
            c.save()?;
            Ok(l.version)
        })();
        let _ = match res {
            Ok(v) => app.emit("update", json!({ "state": "done", "version": v })),
            Err(e) => app.emit("update", json!({ "state": "error", "error": e })),
        };
    });
    Ok(())
}

#[tauri::command]
async fn hero_art(app: AppHandle) -> Option<String> {
    let cache = app.state::<App>().cfg.lock().unwrap().lib().join("cache");
    tauri::async_runtime::spawn_blocking(move || env::hero_art(&cache)).await.ok().flatten()
}

/// 启动时后台删掉导入到一半被打断留下的目录（不在库清单里的 instances/<id>）。
/// 保护：library.json 读不出来就整个跳过；目录名不像 NRD 的 id 不碰；里面有存档备份的不碰。
fn clean_orphans(libdir: &Path) {
    let Ok(text) = fs::read_to_string(libdir.join("library.json")) else { return };
    let Ok(lib) = serde_json::from_str::<Library>(&text) else { return };
    let keep: Vec<String> = lib.instances.iter().map(|i| i.id.clone()).collect();
    let dir = libdir.join("instances");
    std::thread::spawn(move || {
        for e in fs::read_dir(&dir).into_iter().flatten().flatten() {
            let n = e.file_name().to_string_lossy().to_string();
            let like_id = n.len() == 6 && n.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit());
            let has_backups = fs::read_dir(e.path().join("backups")).is_ok_and(|mut d| d.next().is_some());
            if e.path().is_dir() && like_id && !keep.contains(&n) && !has_backups {
                let _ = fs::remove_dir_all(e.path());
            }
        }
    });
}

pub fn run() {
    let mut cfg = Config::load();
    let first_run = cfg.boot_seen != update::NRD_VERSION || std::env::var("NRD_BOOT").is_ok_and(|v| v == "1");
    if cfg.boot_seen != update::NRD_VERSION {
        // 立刻记下：这个版本播过了，下次打开不再播（被点掉也算）
        cfg.boot_seen = update::NRD_VERSION.into();
        let _ = cfg.save();
    }
    let mut lib = Library::load(&cfg.lib());
    clean_orphans(&cfg.lib());
    // 旧库里还是 32 位 id 的模组名，按它旁边的清单换成真名字
    {
        let libdir = cfg.lib();
        let mut changed = false;
        for i in lib.instances.iter_mut() {
            let files = i.files(&libdir);
            for m in i.mods.iter_mut() {
                if let Some(n) = scan::id_name(&files, m) {
                    m.name = n;
                    changed = true;
                }
            }
            // 旧库里 NightlordPlus 的组件靠代号按组合挑补丁，改成各自带自己的共用文件
            changed |= nlp::migrate(&files, i);
        }
        if changed {
            let _ = lib.save(&libdir);
        }
    }
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(App { cfg: Mutex::new(cfg), lib: Mutex::new(lib), running: Mutex::new(None), busy: Mutex::new(false), first_run })
        .invoke_handler(tauri::generate_handler![
            boot_info, get_state, set_config, import_paths, import_mod, create_instance, rename_instance, remove_instance,
            toggle_mod, reorder_mods, remove_mod, open_path, open_logs, launch, coop_get, coop_set, add_seamless,
            saves_get, backup_now, backup_restore, save_import_vanilla, slot_select, slot_add, slot_rename,
            update_check, me3_install, hero_art, export_pack, seamless_sources, revenant_sources, add_revenant
        ])
        .run(tauri::generate_context!())
        .expect("failed to run Nightreign Dock");
}

/// 调试：只读识别一个文件夹，打印结果（不复制、不写库）
pub fn debug_scan(path: &str) {
    let p = Path::new(path);
    match pack::restore(p, &p.file_name().unwrap_or_default().to_string_lossy()) {
        Ok(Some(i)) => {
            println!("nrd.json: name={} src={} seamless={} nlp={}", i.name, i.src, i.seamless, i.nlp_manifest);
            for m in &i.mods {
                println!("  - {} on={} lock={} pk={:?} nat={:?} size={}", m.name, m.enabled, m.locked, m.packages, m.natives, human_size(m.size));
            }
            return;
        }
        Err(e) => {
            println!("nrd.json 出错：{e}");
            return;
        }
        Ok(None) => {}
    }
    match scan::analyze(p, &p.file_name().unwrap_or_default().to_string_lossy(), &Default::default()) {
        Ok(s) => {
            let i = &s.inst;
            println!("name={} [{}] kind={:?} src={} seamless={} nlp={} sealed={:?}", i.name, i.name_source, i.kind, i.src, i.seamless, i.nlp_manifest, i.sealed);
            for m in i.mods.iter().take(30) {
                println!("  - {} tag={} pk={:?} nat={:?} size={}", m.name, m.tag, m.packages, m.natives, human_size(m.size));
            }
            println!("  ({} mods) notes={:?}", i.mods.len(), s.notes);
            let cfg = Config::load();
            let fp = run::fingerprint(&cfg, &Instance { external: path.into(), ..i.clone() }, "1.0", "0.13.0");
            println!("  fp={:?} save={}", fp.segs, saves::save_name(i, p));
        }
        Err(e) => println!("ERR {e}"),
    }
}

pub fn debug_regtest(args: &[String]) {
    let r = if args[0] == "asset" {
        assets::selftest(&Config::load().game_dir, &args[1..])
    } else if args[0] == "dump" {
        regmerge::dump(&args[1..])
    } else if args[0] == "export" {
        regmerge::export(&args[1], &args[2])
    } else if args[0] == "reseal" {
        regmerge::reseal(&args[1], &args[2], args.len() > 3)
    } else if args.len() == 1 { regmerge::selftest(std::path::Path::new(&args[0])) } else { regmerge::mergetest(args) };
    match r {
        Ok(s) => println!("{s}"),
        Err(e) => println!("出错：{e}"),
    }
}

/// --fmerge <输出目录> <模组名=包目录>…：不碰库，只把这几个包按结构合并到输出目录
pub fn debug_fmerge(args: &[String]) {
    let cfg = Config::load();
    let out = std::path::PathBuf::from(&args[0]);
    let inputs: Vec<(String, std::path::PathBuf)> = args[1..].iter().filter_map(|a| a.split_once('=')).map(|(n, p)| (n.to_string(), p.into())).collect();
    println!("{}", filemerge::report(&cfg.game_dir, &inputs, &out));
}

/// --merge <实例 id>：照启动时的做法合并 regulation.bin，打印结果
pub fn debug_merge(id: &str) {
    let cfg = Config::load();
    let lib = Library::load(&cfg.lib());
    let Ok(inst) = lib.get(id) else {
        println!("没有这个整合包");
        return;
    };
    let (files, dir) = (inst.files(&cfg.lib()), inst.dir(&cfg.lib()));
    println!("{}", filemerge::report(&cfg.game_dir, &filemerge::inputs(inst, &files), &dir));
    let regs = run::regulations(inst, &files);
    for (m, p) in &regs {
        println!("  {m}  {}", p.display());
    }
    let t = std::time::Instant::now();
    let out = regmerge::build(&cfg.game_dir, &regs, &dir);
    println!("用时 {:?}，结果 {:?}", t.elapsed(), out);
    println!("{}", serde_json::to_string_pretty(&regmerge::state(&dir)).unwrap_or_default());
    match run::write_profile(&cfg, inst) {
        Ok(p) => println!("{}", fs::read_to_string(p).unwrap_or_default()),
        Err(e) => println!("profile 出错：{e}"),
    }
}

/// --adopt <实例 id>：库里 instances/<id>/files 已经摆好、根上有 nrd.json，照它登记成整合包
pub fn debug_adopt(id: &str) {
    let cfg = Config::load();
    let libdir = cfg.lib();
    let mut lib = Library::load(&libdir);
    let files = libdir.join("instances").join(id).join("files");
    match pack::restore(&files, "拆包测试") {
        Ok(Some(mut inst)) => {
            inst.id = id.to_string();
            inst.size = scan::dir_size(&files);
            println!("{} 个模组，{}", inst.mods.len(), human_size(inst.size));
            lib.instances.push(inst);
            match lib.save(&libdir) {
                Ok(()) => println!("已登记"),
                Err(e) => println!("保存失败：{e}"),
            }
        }
        Ok(None) => println!("没有 nrd.json"),
        Err(e) => println!("nrd.json 出错：{e}"),
    }
}
