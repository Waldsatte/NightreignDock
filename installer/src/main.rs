//! Nightreign Dock 安装与卸载程序。
//!
//! 同一个 exe 两种模式：
//! - 安装：把内嵌的 NRD 写到安装路径，复制自身为 uninstall.exe，建快捷方式，登记到「应用和功能」。
//! - 卸载：以 uninstall.exe 名字运行或带 --uninstall。先把自己复制到临时目录再重开，
//!   这样才能删掉安装目录里的 uninstall.exe；退出时临时副本自删。
//!
//! 全部写在当前用户名下（%LOCALAPPDATA%、HKCU），不需要管理员权限。
//! 卸载从不碰库目录、存档与 %APPDATA%\NightreignDock\config.json。

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use serde::Serialize;
use std::fs;
use std::io::{Read, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_dialog::DialogExt;
use winreg::enums::HKEY_CURRENT_USER;
use winreg::RegKey;

const PAYLOAD: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/payload.zst"));
const PAYLOAD_SIZE: u64 = include!(concat!(env!("OUT_DIR"), "/payload_size.rs"));
const VERSION: &str = env!("NRD_VERSION");

const APP_NAME: &str = "Nightreign Dock";
const APP_EXE: &str = "nightreign-dock.exe";
const GAME_EXE: &str = "nightreign.exe";
const UNINST_EXE: &str = "uninstall.exe";
const PART: &str = "nightreign-dock.exe.part";
const UNINST_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\NightreignDock";
const LNK: &str = "Nightreign Dock.lnk";
/// NRD 本体的 WebView 缓存目录名（= 本体 identifier）
const APP_WEBVIEW_DIR: &str = "app.nightreigndock";

const NO_WINDOW: u32 = 0x0800_0000;
const CANCELLED: &str = "__cancelled";

// 控制位：0 运行，1 暂停（等待「取消安装？」的答复），2 取消
const RUN: u8 = 0;
const PAUSE: u8 = 1;
const STOP: u8 = 2;

struct Ctx {
    uninstall: bool,
    /// 卸载模式：要卸载的安装目录
    target_dir: PathBuf,
    ctl: Arc<AtomicU8>,
    /// 退出时交给 cmd 延迟删除的路径（临时副本、本程序的 WebView 缓存）
    cleanup: Mutex<Vec<(PathBuf, bool)>>,
}

#[derive(Serialize)]
struct Info {
    mode: &'static str,
    version: &'static str,
    /// 安装：默认安装路径；卸载：要卸载的目录
    dir: String,
    /// 已安装的版本（仅安装模式）
    installed_version: Option<String>,
    /// 已安装同版本或更新版本
    same_or_newer: bool,
    /// 库目录（仅卸载模式，存在时）
    library: Option<String>,
}

#[derive(Serialize, Clone)]
struct Progress {
    stage: &'static str,
    pct: f64,
}

#[derive(Serialize, Clone)]
struct Finished {
    ok: bool,
    cancelled: bool,
    error: Option<String>,
}

// ───────────────────────── 工具

fn uninst_key() -> Option<RegKey> {
    RegKey::predef(HKEY_CURRENT_USER).open_subkey(UNINST_KEY).ok()
}

fn installed() -> Option<(PathBuf, String)> {
    let k = uninst_key()?;
    let loc: String = k.get_value("InstallLocation").ok()?;
    let ver: String = k.get_value("DisplayVersion").unwrap_or_default();
    Some((PathBuf::from(loc), ver))
}

fn cmp_ver(a: &str, b: &str) -> std::cmp::Ordering {
    let p = |s: &str| s.split('.').map(|x| x.parse::<u64>().unwrap_or(0)).collect::<Vec<_>>();
    p(a).cmp(&p(b))
}

fn default_install_dir() -> PathBuf {
    dirs::data_local_dir().unwrap_or_else(|| PathBuf::from(r"C:\")).join("Programs").join(APP_NAME)
}

fn library_dir() -> Option<PathBuf> {
    let cfg = dirs::config_dir()?.join("NightreignDock").join("config.json");
    let v: serde_json::Value = serde_json::from_str(&fs::read_to_string(cfg).ok()?).ok()?;
    let p = v.get("library_dir")?.as_str()?.trim();
    if p.is_empty() {
        return None;
    }
    let p = PathBuf::from(p);
    p.is_dir().then_some(p)
}

/// 是否有进程正在运行：exe 为 `path` 的那一个，或名字是 `names` 之一的
fn running(path: Option<&Path>, names: &[&str]) -> bool {
    use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
    let mut sys = System::new();
    sys.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::new().with_exe(UpdateKind::Always));
    let me = std::process::id();
    let want = path.map(|p| p.to_string_lossy().to_lowercase());
    sys.processes().iter().any(|(pid, p)| {
        pid.as_u32() != me
            && (names.iter().any(|n| p.name().to_string_lossy().eq_ignore_ascii_case(n))
                || want.as_ref().map_or(false, |w| p.exe().map_or(false, |e| &e.to_string_lossy().to_lowercase() == w)))
    })
}

fn free_space(dir: &Path) -> Option<u64> {
    let disks = sysinfo::Disks::new_with_refreshed_list();
    let d = dir.to_string_lossy().to_lowercase();
    disks
        .list()
        .iter()
        .filter(|k| d.starts_with(&k.mount_point().to_string_lossy().to_lowercase()))
        .max_by_key(|k| k.mount_point().as_os_str().len())
        .map(|k| k.available_space())
}

fn size_text(b: u64) -> String {
    let b = b as f64;
    if b >= 1024.0 * 1024.0 * 1024.0 {
        format!("{:.1} GB", b / 1024.0 / 1024.0 / 1024.0)
    } else {
        format!("{:.1} MB", b / 1024.0 / 1024.0)
    }
}

fn lnk_paths() -> Vec<PathBuf> {
    let mut v = vec![];
    if let Some(d) = dirs::desktop_dir() {
        v.push(d.join(LNK));
    }
    if let Some(d) = dirs::data_dir() {
        v.push(d.join(r"Microsoft\Windows\Start Menu\Programs").join(LNK));
    }
    v
}

/// 进度回调：界面里发事件，命令行自测时写日志
type Sink<'a> = &'a dyn Fn(&'static str, f64);

/// 暂停时在这里等；被取消时返回 Err
fn gate(ctl: &AtomicU8) -> Result<(), String> {
    loop {
        match ctl.load(Ordering::SeqCst) {
            PAUSE => std::thread::sleep(Duration::from_millis(50)),
            STOP => return Err(CANCELLED.into()),
            _ => return Ok(()),
        }
    }
}

fn pause(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}

fn unwritable(dir: &Path) -> String {
    format!("当前目录缺少写入权限，无法写入「{}」，请选择其他目录。", dir.display())
}

fn remove_retry(p: &Path) -> std::io::Result<()> {
    let mut last = Ok(());
    for _ in 0..10 {
        last = fs::remove_file(p);
        if last.is_ok() || !p.exists() {
            return Ok(());
        }
        pause(200);
    }
    last
}

// ───────────────────────── 安装

fn create_shortcuts(exe: &Path, dir: &Path, links: &[PathBuf]) -> Result<(), String> {
    for l in links {
        if let Some(p) = l.parent() {
            let _ = fs::create_dir_all(p);
        }
    }
    // 路径经环境变量传入，避开引号与编码问题
    let script = "$s=New-Object -ComObject WScript.Shell;\
        foreach($p in $env:NRD_LNKS.Split([char]10)){if($p){\
        $l=$s.CreateShortcut($p);$l.TargetPath=$env:NRD_TARGET;$l.WorkingDirectory=$env:NRD_WD;\
        $l.IconLocation=$env:NRD_TARGET+',0';$l.Save()}}";
    let joined = links.iter().map(|p| p.to_string_lossy().to_string()).collect::<Vec<_>>().join("\n");
    let ok = Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", script])
        .env("NRD_LNKS", joined)
        .env("NRD_TARGET", exe)
        .env("NRD_WD", dir)
        .creation_flags(NO_WINDOW)
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    if ok && links.iter().all(|l| l.exists()) {
        Ok(())
    } else {
        Err("无法创建快捷方式。".into())
    }
}

fn register(dir: &Path) -> Result<(), String> {
    let (k, _) = RegKey::predef(HKEY_CURRENT_USER)
        .create_subkey(UNINST_KEY)
        .map_err(|e| format!("无法写入注册信息：{e}"))?;
    let exe = dir.join(APP_EXE);
    let un = dir.join(UNINST_EXE);
    let size_kb = ((PAYLOAD_SIZE + fs::metadata(&un).map(|m| m.len()).unwrap_or(0)) / 1024) as u32;
    let strs = [
        ("DisplayName", APP_NAME.to_string()),
        ("DisplayVersion", VERSION.to_string()),
        ("Publisher", APP_NAME.to_string()),
        ("InstallLocation", dir.to_string_lossy().to_string()),
        ("DisplayIcon", format!("{},0", exe.display())),
        ("UninstallString", format!("\"{}\"", un.display())),
    ];
    for (n, v) in strs {
        k.set_value(n, &v).map_err(|e| format!("无法写入注册信息：{e}"))?;
    }
    for (n, v) in [("NoModify", 1u32), ("NoRepair", 1u32), ("EstimatedSize", size_kb)] {
        k.set_value(n, &v).map_err(|e| format!("无法写入注册信息：{e}"))?;
    }
    Ok(())
}

fn install_steps(p: Sink, dir: &Path, ctl: &AtomicU8, created: &mut Vec<PathBuf>) -> Result<(), String> {
    p("正在检查运行环境", 0.0);
    // 只拦安装目录里那一份；别处的副本不影响覆盖
    if running(Some(&dir.join(APP_EXE)), &[]) {
        return Err("Nightreign Dock 正在运行，请先关闭后再安装。".into());
    }
    fs::create_dir_all(dir).map_err(|_| unwritable(dir))?;
    let probe = dir.join(".nrd-write-test");
    fs::write(&probe, b"").map_err(|_| unwritable(dir))?;
    let _ = fs::remove_file(&probe);
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    let need = PAYLOAD_SIZE + fs::metadata(&me).map(|m| m.len()).unwrap_or(0);
    if let Some(avail) = free_space(dir) {
        if avail < need {
            return Err(format!("磁盘空间不足：需要 {}，当前可用 {}。", size_text(need), size_text(avail)));
        }
    }
    pause(300);
    gate(ctl)?;

    // 复制文件：先解到 .part，写完再替换，覆盖安装中途失败不会留下半个 exe
    p("正在复制文件", 5.0);
    let exe = dir.join(APP_EXE);
    let part = dir.join(PART);
    if !exe.exists() {
        created.push(exe.clone());
    }
    created.push(part.clone());
    {
        let mut dec = zstd::stream::read::Decoder::new(PAYLOAD).map_err(|e| e.to_string())?;
        let mut out = fs::File::create(&part).map_err(|_| unwritable(dir))?;
        let mut buf = vec![0u8; 256 * 1024];
        let mut done = 0u64;
        let mut last = Instant::now();
        loop {
            let n = dec.read(&mut buf).map_err(|e| format!("安装包已损坏：{e}"))?;
            if n == 0 {
                break;
            }
            out.write_all(&buf[..n]).map_err(|e| format!("无法写入「{}」：{e}", part.display()))?;
            done += n as u64;
            if last.elapsed() > Duration::from_millis(40) {
                p("正在复制文件", 5.0 + 75.0 * done as f64 / PAYLOAD_SIZE as f64);
                last = Instant::now();
                // 解压很快；放慢一点，进度条才看得清
                pause(15);
            }
            gate(ctl)?;
        }
        out.sync_all().map_err(|e| e.to_string())?;
    }
    fs::rename(&part, &exe).map_err(|_| "无法替换程序文件，请先关闭 Nightreign Dock 后重试。".to_string())?;
    created.retain(|p| p != &part);
    let un = dir.join(UNINST_EXE);
    if !un.exists() {
        created.push(un.clone());
    }
    fs::copy(&me, &un).map_err(|e| format!("无法写入「{}」：{e}", un.display()))?;
    p("正在复制文件", 80.0);
    pause(200);
    gate(ctl)?;

    p("正在创建快捷方式", 85.0);
    let links = lnk_paths();
    for l in &links {
        if !l.exists() {
            created.push(l.clone());
        }
    }
    create_shortcuts(&exe, dir, &links)?;
    pause(200);
    gate(ctl)?;

    // 登记之后不再响应取消
    p("正在完成安装", 95.0);
    register(dir)?;
    pause(250);
    p("正在完成安装", 100.0);
    pause(250);
    Ok(())
}

fn do_install(p: Sink, dir: &Path, ctl: &AtomicU8) -> Result<(), String> {
    let existed = dir.exists();
    let mut created = vec![];
    let r = install_steps(p, dir, ctl, &mut created);
    if r.is_err() {
        for p in &created {
            let _ = fs::remove_file(p);
        }
        if !existed {
            let _ = fs::remove_dir(dir);
        }
    }
    r
}

// ───────────────────────── 卸载

fn do_uninstall(p: Sink, dir: &Path, cleanup: &Mutex<Vec<(PathBuf, bool)>>) -> Result<(), String> {
    p("正在删除程序文件", 10.0);
    pause(250);
    let me = std::env::current_exe().ok();
    for f in [APP_EXE, PART, UNINST_EXE] {
        let f_path = dir.join(f);
        if !f_path.exists() {
            continue;
        }
        // 没能挪到临时目录运行时，自己这份留给退出后删
        if me.as_deref().map_or(false, |m| same_file(m, &f_path)) {
            cleanup.lock().unwrap().push((f_path, false));
            continue;
        }
        remove_retry(&f_path).map_err(|_| format!("部分文件无法删除：{}", f_path.display()))?;
    }
    let _ = fs::remove_dir(dir); // 只删空目录；用户自己放进去的东西不动
    p("正在删除程序文件", 45.0);
    pause(200);

    p("正在移除快捷方式", 55.0);
    for l in lnk_paths() {
        if l.exists() {
            let _ = fs::remove_file(&l);
        }
    }
    pause(200);

    p("正在完成卸载", 80.0);
    let _ = RegKey::predef(HKEY_CURRENT_USER).delete_subkey_all(UNINST_KEY);
    // 本体的 WebView 缓存；不含任何整合包数据。别处还有 NRD 在跑（共用这份缓存）时不动
    if let Some(l) = dirs::data_local_dir().filter(|_| !running(None, &[APP_EXE])) {
        let _ = fs::remove_dir_all(l.join(APP_WEBVIEW_DIR));
    }
    pause(250);
    p("正在完成卸载", 100.0);
    pause(250);
    Ok(())
}

fn same_file(a: &Path, b: &Path) -> bool {
    match (fs::canonicalize(a), fs::canonicalize(b)) {
        (Ok(x), Ok(y)) => x == y,
        _ => false,
    }
}

// ───────────────────────── 命令

#[tauri::command]
fn info(ctx: State<Ctx>) -> Info {
    if ctx.uninstall {
        Info {
            mode: "uninstall",
            version: VERSION,
            dir: ctx.target_dir.to_string_lossy().to_string(),
            installed_version: None,
            same_or_newer: false,
            library: library_dir().map(|p| p.to_string_lossy().to_string()),
        }
    } else {
        let inst = installed();
        let dir = inst.as_ref().map(|(p, _)| p.clone()).unwrap_or_else(default_install_dir);
        let ver = inst.map(|(_, v)| v).filter(|v| !v.is_empty());
        Info {
            mode: "install",
            version: VERSION,
            dir: dir.to_string_lossy().to_string(),
            same_or_newer: ver.as_deref().map_or(false, |v| cmp_ver(v, VERSION) != std::cmp::Ordering::Less),
            installed_version: ver,
            library: None,
        }
    }
}

/// 选的是上级目录时，自动在下面建「Nightreign Dock」文件夹
#[tauri::command]
async fn pick_dir(app: AppHandle, current: String) -> Option<String> {
    let mut start = PathBuf::from(&current);
    while !start.is_dir() {
        if !start.pop() {
            break;
        }
    }
    let mut dlg = app.dialog().file().set_title("选择安装路径");
    if start.is_dir() {
        dlg = dlg.set_directory(&start);
    }
    let picked = dlg.blocking_pick_folder()?.into_path().ok()?;
    let named = picked.file_name().map_or(false, |n| n.to_string_lossy().eq_ignore_ascii_case(APP_NAME));
    let dir = if named { picked } else { picked.join(APP_NAME) };
    Some(dir.to_string_lossy().to_string())
}

#[tauri::command]
fn start_install(app: AppHandle, ctx: State<Ctx>, dir: String) {
    ctx.ctl.store(RUN, Ordering::SeqCst);
    let ctl = ctx.ctl.clone();
    std::thread::spawn(move || {
        let a = app.clone();
        let sink = move |stage: &'static str, pct: f64| {
            let _ = a.emit("progress", Progress { stage, pct });
        };
        let r = do_install(&sink, Path::new(&dir), &ctl);
        let cancelled = matches!(&r, Err(e) if e == CANCELLED);
        let _ = app.emit("finished", Finished { ok: r.is_ok(), cancelled, error: r.err().filter(|_| !cancelled) });
    });
}

#[tauri::command]
fn start_uninstall(app: AppHandle) {
    std::thread::spawn(move || {
        let ctx = app.state::<Ctx>();
        let a = app.clone();
        let sink = move |stage: &'static str, pct: f64| {
            let _ = a.emit("progress", Progress { stage, pct });
        };
        let r = do_uninstall(&sink, &ctx.target_dir.clone(), &ctx.cleanup);
        let _ = app.emit("finished", Finished { ok: r.is_ok(), cancelled: false, error: r.err() });
    });
}

#[tauri::command]
fn set_ctl(ctx: State<Ctx>, value: u8) {
    ctx.ctl.store(value.min(STOP), Ordering::SeqCst);
}

#[tauri::command]
fn app_running(ctx: State<Ctx>) -> bool {
    running(Some(&ctx.target_dir.join(APP_EXE)), &[GAME_EXE])
}

#[tauri::command]
fn open_dir(path: String) {
    let _ = Command::new("explorer").arg(path).spawn();
}

#[tauri::command]
fn launch(app: AppHandle, dir: String) {
    let dir = PathBuf::from(dir);
    let _ = Command::new(dir.join(APP_EXE)).current_dir(&dir).spawn();
    app.exit(0);
}

#[tauri::command]
fn quit(app: AppHandle) {
    app.exit(0);
}

// ───────────────────────── 启动

fn arg_value(args: &[String], key: &str) -> Option<String> {
    args.iter().position(|a| a == key).and_then(|i| args.get(i + 1).cloned())
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let me = std::env::current_exe().unwrap_or_default();
    let named_uninst = me.file_name().map_or(false, |n| n.to_string_lossy().eq_ignore_ascii_case(UNINST_EXE));
    let uninstall = named_uninst || args.iter().any(|a| a == "--uninstall");
    let relocated = args.iter().any(|a| a == "--relocated");

    let target_dir = arg_value(&args, "--dir")
        .map(PathBuf::from)
        .or_else(|| installed().map(|(p, _)| p))
        .or_else(|| me.parent().map(Path::to_path_buf))
        .unwrap_or_default();

    // 命令行自测：--cli-install <目录> / --cli-uninstall [--dir <目录>]，结果写到 --log <文件>
    let cli_install = arg_value(&args, "--cli-install");
    if cli_install.is_some() || args.iter().any(|a| a == "--cli-uninstall") {
        let log = Mutex::new(String::new());
        let sink = |stage: &'static str, pct: f64| log.lock().unwrap().push_str(&format!("{pct:.0}% {stage}\n"));
        let cleanup = Mutex::new(vec![]);
        let r = match &cli_install {
            Some(d) => do_install(&sink, Path::new(d), &AtomicU8::new(RUN)),
            None => do_uninstall(&sink, &target_dir, &cleanup),
        };
        let mut text = log.into_inner().unwrap();
        text.push_str(&match &r {
            Ok(()) => "OK\n".to_string(),
            Err(e) => format!("ERR {e}\n"),
        });
        if let Some(l) = arg_value(&args, "--log") {
            let _ = fs::write(l, text);
        }
        let mut items = cleanup.into_inner().unwrap();
        if cli_install.is_none() && !items.is_empty() {
            items.push((target_dir.clone(), false));
        }
        run_cleanup(&items);
        std::process::exit(if r.is_ok() { 0 } else { 1 });
    }

    // 卸载：先挪到临时目录再跑，才能删掉安装目录里的自己
    if uninstall && !relocated {
        let tmp = std::env::temp_dir().join(format!("nrd-uninstall-{}.exe", std::process::id()));
        if fs::copy(&me, &tmp).is_ok() {
            let spawned = Command::new(&tmp)
                .arg("--uninstall")
                .arg("--relocated")
                .arg("--dir")
                .arg(&target_dir)
                .spawn()
                .is_ok();
            if spawned {
                return;
            }
            let _ = fs::remove_file(&tmp);
        }
    }

    let webview_dir = std::env::temp_dir().join(format!("nrd-setup-webview-{}", std::process::id()));
    let mut cleanup = vec![(webview_dir.clone(), true)];
    if relocated {
        cleanup.push((me.clone(), false));
    }

    let ctx = Ctx {
        uninstall,
        target_dir: target_dir.clone(),
        ctl: Arc::new(AtomicU8::new(RUN)),
        cleanup: Mutex::new(cleanup),
    };

    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(ctx)
        .invoke_handler(tauri::generate_handler![
            info,
            pick_dir,
            start_install,
            start_uninstall,
            set_ctl,
            app_running,
            open_dir,
            launch,
            quit
        ])
        .setup(move |app| {
            let title = if uninstall { "Nightreign Dock 卸载程序" } else { "Nightreign Dock 安装程序" };
            let win = tauri::WebviewWindowBuilder::new(app, "main", tauri::WebviewUrl::App("index.html".into()))
                .title(title)
                .inner_size(520.0, 256.0)
                .resizable(false)
                .maximizable(false)
                .decorations(false)
                .shadow(true)
                .center()
                .theme(Some(tauri::Theme::Light))
                .background_color(tauri::window::Color(236, 233, 227, 255))
                .data_directory(webview_dir.clone())
                .build()?;
            // Alt+F4 等系统关闭交给界面决定（安装中要先问一句）
            let w = win.clone();
            win.on_window_event(move |e| {
                if let tauri::WindowEvent::CloseRequested { api, .. } = e {
                    api.prevent_close();
                    let _ = w.emit("close-requested", ());
                }
            });
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("启动安装程序失败");

    app.run(|app, event| {
        if let tauri::RunEvent::Exit = event {
            let ctx = app.state::<Ctx>();
            let mut items = ctx.cleanup.lock().unwrap().clone();
            // 卸载后若安装目录已空（只剩被延迟删除的 uninstall.exe），一并移除
            if ctx.uninstall {
                let un = ctx.target_dir.join(UNINST_EXE);
                if items.iter().any(|(p, _)| p == &un) {
                    items.push((ctx.target_dir.clone(), false));
                }
            }
            run_cleanup(&items);
        }
    });
}

/// 退出后由 cmd 删掉：临时副本、本程序的 WebView 缓存；标记为 false 的目录只在已空时删
fn run_cleanup(items: &[(PathBuf, bool)]) {
    let mut fixed = vec![];
    let mut empty_dirs = vec![];
    for (p, is_dir) in items {
        if !*is_dir && p.is_dir() {
            empty_dirs.push(p.clone());
        } else {
            fixed.push((p.clone(), *is_dir));
        }
    }
    if fixed.is_empty() && empty_dirs.is_empty() {
        return;
    }
    let mut script = String::from("ping 127.0.0.1 -n 3 > nul");
    for (p, is_dir) in &fixed {
        let p = p.display();
        if *is_dir {
            script.push_str(&format!(" & rd /s /q \"{p}\""));
        } else {
            script.push_str(&format!(" & del /f /q \"{p}\""));
        }
    }
    for d in &empty_dirs {
        script.push_str(&format!(" & rd \"{}\"", d.display()));
    }
    let _ = Command::new("cmd").raw_arg(format!("/c {script}")).creation_flags(NO_WINDOW).spawn();
}
