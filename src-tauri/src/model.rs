//! 数据模型：全局配置（%APPDATA%\NightreignDock\config.json）与库（<库目录>\library.json）。

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

pub fn now() -> i64 {
    chrono::Local::now().timestamp()
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Config {
    pub library_dir: String,
    pub game_dir: String,
    pub me3_path: String,
    pub sound: bool,
    pub backup_before_launch: bool,
    pub hero_art: bool,
    pub auto_update_check: bool,
    /// 用户起过的名字：包结构签名 → 名字。同一个包更新后再导入沿用。
    pub remembered_names: BTreeMap<String, String>,
    pub current: String,
    /// 开场动画播过的 NRD 版本；和当前版本不同（新装或升级后）就再播一次
    pub boot_seen: String,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            library_dir: default_library_dir(),
            game_dir: String::new(),
            me3_path: String::new(),
            sound: true,
            backup_before_launch: true,
            hero_art: true,
            auto_update_check: true,
            remembered_names: BTreeMap::new(),
            current: String::new(),
            boot_seen: String::new(),
        }
    }
}

fn default_library_dir() -> String {
    // 库需要纯 ASCII 路径（见 run::ascii_seamless），默认放在本程序所在盘的根目录下
    let drive = std::env::current_exe()
        .ok()
        .and_then(|p| p.components().next().map(|c| c.as_os_str().to_string_lossy().to_string()))
        .unwrap_or_else(|| "C:".into());
    format!("{}\\NRDLibrary", drive.trim_end_matches('\\'))
}

pub fn config_path() -> PathBuf {
    dirs::config_dir().unwrap_or_else(|| PathBuf::from(".")).join("NightreignDock").join("config.json")
}

impl Config {
    pub fn load() -> Config {
        fs::read_to_string(config_path()).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
    }
    pub fn save(&self) -> Result<(), String> {
        write_json(&config_path(), self)
    }
    pub fn lib(&self) -> PathBuf {
        PathBuf::from(&self.library_dir)
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Managed,
    Sealed,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Mod {
    pub id: String,
    pub name: String,
    /// 资源包目录（相对实例 files/）
    pub packages: Vec<String>,
    /// 原生 DLL（相对实例 files/），按加载顺序
    pub natives: Vec<String>,
    pub enabled: bool,
    pub locked: bool,
    pub size: u64,
    /// 内容摘要：相对路径 + 大小 + regulation.bin 全文，指纹「内容」段用
    pub hash: String,
    /// NightlordPlus 组件代号（F/L/H…），普通模组为空
    pub tag: String,
}

impl Default for Mod {
    fn default() -> Self {
        Mod { id: String::new(), name: String::new(), packages: vec![], natives: vec![], enabled: true, locked: false, size: 0, hash: String::new(), tag: String::new() }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct Sealed {
    /// 自带启动器（相对 files/）
    pub exe: String,
    pub dll_count: usize,
    /// 它自己的 nrsc_settings.ini（相对 files/），没有则为空
    pub ini: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Slot {
    pub name: String,
    pub key: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Instance {
    pub id: String,
    pub name: String,
    /// 名字从哪来：manifest / exe / profile / folder / file / user
    pub name_source: String,
    /// 导入时的原文件名或文件夹名
    pub origin: String,
    /// 包结构签名（记住用户起的名字用）
    pub signature: String,
    pub kind: Kind,
    pub src: String,
    pub created: i64,
    pub last_played: i64,
    pub mods: Vec<Mod>,
    /// 无缝联机所在目录（相对 files/，里面有 nrsc.dll 和 nrsc_settings.ini）
    pub seamless: String,
    pub sealed: Option<Sealed>,
    pub slots: Vec<Slot>,
    pub slot: usize,
    pub size: u64,
    pub next_mod: u32,
    /// 原地使用的外部目录（封装包不复制，直接用它所在的位置）；空 = 内容在库里
    pub external: String,
    /// NightlordPlus 清单（相对 files/），有它就按组合装合并补丁
    pub nlp_manifest: String,
    /// 清单里记录的游戏版本 (timeDateStamp, sizeOfImage)
    pub game_build: Option<(u64, u64)>,
}

impl Default for Instance {
    fn default() -> Self {
        Instance {
            id: String::new(),
            name: String::new(),
            name_source: String::new(),
            origin: String::new(),
            signature: String::new(),
            kind: Kind::Managed,
            src: String::new(),
            created: now(),
            last_played: 0,
            mods: vec![],
            seamless: String::new(),
            sealed: None,
            slots: vec![Slot { name: "主存档".into(), key: "a".into() }],
            slot: 0,
            size: 0,
            next_mod: 1,
            external: String::new(),
            nlp_manifest: String::new(),
            game_build: None,
        }
    }
}

impl Instance {
    pub fn dir(&self, lib: &Path) -> PathBuf {
        lib.join("instances").join(&self.id)
    }
    pub fn files(&self, lib: &Path) -> PathBuf {
        if !self.external.is_empty() {
            return PathBuf::from(&self.external);
        }
        self.dir(lib).join("files")
    }
    pub fn new_mod_id(&mut self) -> String {
        let id = format!("m{}", self.next_mod);
        self.next_mod += 1;
        id
    }
    pub fn cur_slot(&self) -> &Slot {
        &self.slots[self.slot.min(self.slots.len().saturating_sub(1))]
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct Library {
    pub version: u32,
    pub instances: Vec<Instance>,
}

impl Library {
    pub fn load(lib: &Path) -> Library {
        fs::read_to_string(lib.join("library.json")).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or(Library { version: 1, instances: vec![] })
    }
    pub fn save(&self, lib: &Path) -> Result<(), String> {
        write_json(&lib.join("library.json"), self)
    }
    pub fn get(&self, id: &str) -> Result<&Instance, String> {
        self.instances.iter().find(|i| i.id == id).ok_or_else(|| "未找到该整合包。".to_string())
    }
    pub fn get_mut(&mut self, id: &str) -> Result<&mut Instance, String> {
        self.instances.iter_mut().find(|i| i.id == id).ok_or_else(|| "未找到该整合包。".to_string())
    }
}

pub fn write_json<T: Serialize>(path: &Path, v: &T) -> Result<(), String> {
    if let Some(p) = path.parent() {
        fs::create_dir_all(p).map_err(|e| e.to_string())?;
    }
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, serde_json::to_vec_pretty(v).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    fs::rename(&tmp, path).map_err(|e| e.to_string())
}

pub fn new_id() -> String {
    use rand::Rng;
    const A: &[u8] = b"abcdefghjkmnpqrstuvwxyz23456789";
    let mut r = rand::thread_rng();
    (0..6).map(|_| A[r.gen_range(0..A.len())] as char).collect()
}

pub fn human_size(b: u64) -> String {
    let f = b as f64;
    if f >= 1024.0 * 1024.0 * 1024.0 {
        format!("{:.1} GB", f / 1073741824.0)
    } else if f >= 1024.0 * 1024.0 {
        format!("{:.0} MB", (f / 1048576.0).max(1.0))
    } else if b > 0 {
        format!("{:.0} KB", (f / 1024.0).max(1.0))
    } else {
        String::new()
    }
}
