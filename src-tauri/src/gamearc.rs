//! 从游戏自己的数据包（Game\*.bhd / *.bdt）里取原版文件，给结构合并当底。
//!
//! 层次：BHD5 头用 RSA 公钥逐块还原（钥匙就以 PEM 明文放在 nightreign.exe 里，逐把试，开头是 BHD5 就对了）
//! → 按路径哈希找到条目 → 从 BDT 读出数据，条目标出的区段做 AES-128-ECB 解密。
//! 这一层的钥匙都从玩家本机的游戏程序里读，NRD 不附带任何游戏文件。
//! （regulation.bin 的 AES 钥匙是各类 FromSoftware 模组工具公开通用的常量，见 regmerge.rs。）

use aes::cipher::{BlockCipherDecrypt, KeyInit};
use aes::{Aes128, Block};
use base64::Engine;
use num_bigint::BigUint;
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

type R<T> = Result<T, String>;

struct Entry {
    bdt: usize,
    off: u64,
    size: u64,
    /// 去掉对齐填充后的真实长度（0 表示头里没记，DCX 自带长度）
    len: u64,
    key: Option<[u8; 16]>,
    ranges: Vec<(i64, i64)>,
}

pub struct Archive {
    bdts: Vec<PathBuf>,
    files: HashMap<u64, Entry>,
}

/// 路径哈希：小写、正斜杠、以 / 开头，h = h * 133 + c（64 位）
fn path_hash(p: &str) -> u64 {
    let mut s = p.to_lowercase().replace('\\', "/");
    if !s.starts_with('/') {
        s.insert(0, '/');
    }
    s.bytes().fold(0u64, |h, c| h.wrapping_mul(133).wrapping_add(c as u64))
}

/// PKCS#1 RSAPublicKey：SEQUENCE { INTEGER n, INTEGER e }
fn der_key(d: &[u8]) -> Option<(BigUint, BigUint)> {
    fn len(d: &[u8], i: &mut usize) -> Option<usize> {
        let l = *d.get(*i)? as usize;
        *i += 1;
        if l & 0x80 == 0 {
            return Some(l);
        }
        let n = l & 0x7f;
        let mut v = 0usize;
        for _ in 0..n {
            v = (v << 8) | *d.get(*i)? as usize;
            *i += 1;
        }
        Some(v)
    }
    let mut i = 0;
    if *d.first()? != 0x30 {
        return None;
    }
    i += 1;
    len(d, &mut i)?;
    let mut ints = vec![];
    for _ in 0..2 {
        if *d.get(i)? != 2 {
            return None;
        }
        i += 1;
        let l = len(d, &mut i)?;
        ints.push(BigUint::from_bytes_be(d.get(i..i + l)?));
        i += l;
    }
    Some((ints[0].clone(), ints[1].clone()))
}

fn exe_keys(exe: &Path) -> R<Vec<(BigUint, BigUint)>> {
    let b = fs::read(exe).map_err(|e| format!("无法读取游戏程序：{e}"))?;
    let (head, tail) = (b"-----BEGIN RSA PUBLIC KEY-----", b"-----END RSA PUBLIC KEY-----");
    let mut keys = vec![];
    let mut i = 0;
    while let Some(p) = find(&b[i..], head) {
        let s = i + p + head.len();
        let Some(q) = find(&b[s..], tail) else { break };
        let body: Vec<u8> = b[s..s + q].iter().copied().filter(|c| !c.is_ascii_whitespace()).collect();
        if let Ok(der) = base64::engine::general_purpose::STANDARD.decode(&body) {
            if let Some(k) = der_key(&der) {
                keys.push(k);
            }
        }
        i = s + q;
    }
    if keys.is_empty() {
        return Err("游戏程序里没有找到数据包钥匙。".into());
    }
    Ok(keys)
}

fn find(h: &[u8], n: &[u8]) -> Option<usize> {
    h.windows(n.len()).position(|w| w == n)
}

/// 用每把钥匙试第一块，开头是 BHD5 的那把用来还原整个头
fn rsa_open(raw: &[u8], keys: &[(BigUint, BigUint)]) -> Option<Vec<u8>> {
    for (n, e) in keys {
        let sz = ((n.bits() + 7) / 8) as usize;
        if sz < 2 || raw.len() % sz != 0 {
            continue;
        }
        let block = |c: &[u8]| -> Option<Vec<u8>> {
            let c = BigUint::from_bytes_be(c);
            if &c >= n {
                return None;
            }
            let m = c.modpow(e, n).to_bytes_be();
            if m.len() > sz - 1 {
                return None;
            }
            let mut out = vec![0u8; sz - 1 - m.len()];
            out.extend_from_slice(&m);
            Some(out)
        };
        let Some(first) = block(&raw[..sz]) else { continue };
        if !first.starts_with(b"BHD5") {
            continue;
        }
        let mut out = Vec::with_capacity(raw.len());
        let mut ok = true;
        for c in raw.chunks(sz) {
            match block(c) {
                Some(m) => out.extend_from_slice(&m),
                None => {
                    ok = false;
                    break;
                }
            }
        }
        if ok {
            return Some(out);
        }
    }
    None
}

fn rd32(b: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(o..o + 4)?.try_into().ok()?))
}
fn rd64(b: &[u8], o: usize) -> Option<i64> {
    Some(i64::from_le_bytes(b.get(o..o + 8)?.try_into().ok()?))
}

impl Archive {
    fn load(game: &Path) -> R<Archive> {
        let keys = exe_keys(&game.join("nightreign.exe"))?;
        let mut bhds: Vec<PathBuf> = vec![];
        for d in [game.to_path_buf(), game.join("sd")] {
            if let Ok(rd) = fs::read_dir(&d) {
                for e in rd.flatten() {
                    let p = e.path();
                    if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("bhd")) && p.with_extension("bdt").is_file() {
                        bhds.push(p);
                    }
                }
            }
        }
        // data0…data3 在前，dlc 在后，同一路径后者生效
        bhds.sort_by_key(|p| {
            let n = p.file_name().map(|x| x.to_string_lossy().to_lowercase()).unwrap_or_default();
            (n.starts_with("dlc") || n.starts_with("sd_dlc"), n)
        });
        let mut a = Archive { bdts: vec![], files: HashMap::new() };
        for bhd in bhds {
            let raw = fs::read(&bhd).map_err(|e| e.to_string())?;
            let Some(b) = rsa_open(&raw, &keys) else { continue };
            let idx = a.bdts.len();
            a.bdts.push(bhd.with_extension("bdt"));
            let bad = || format!("数据包头损坏：{}", bhd.display());
            let nb = rd32(&b, 0x10).ok_or_else(bad)? as usize;
            let bo = rd32(&b, 0x14).ok_or_else(bad)? as usize;
            for i in 0..nb {
                let cnt = rd32(&b, bo + i * 8).ok_or_else(bad)? as usize;
                let off = rd32(&b, bo + i * 8 + 4).ok_or_else(bad)? as usize;
                for j in 0..cnt {
                    let e = off + j * 40;
                    let hash = rd64(&b, e).ok_or_else(bad)? as u64;
                    let padded = rd32(&b, e + 8).ok_or_else(bad)? as u64;
                    let unpadded = rd32(&b, e + 12).ok_or_else(bad)? as u64;
                    let fo = rd64(&b, e + 16).ok_or_else(bad)? as u64;
                    let aes = rd64(&b, e + 32).ok_or_else(bad)? as usize;
                    let (mut key, mut ranges) = (None, vec![]);
                    if aes != 0 {
                        key = Some(b.get(aes..aes + 16).ok_or_else(bad)?.try_into().unwrap());
                        let rc = rd32(&b, aes + 16).ok_or_else(bad)? as usize;
                        for r in 0..rc {
                            let s = rd64(&b, aes + 20 + r * 16).ok_or_else(bad)?;
                            let t = rd64(&b, aes + 28 + r * 16).ok_or_else(bad)?;
                            if s >= 0 && t > s {
                                ranges.push((s, t));
                            }
                        }
                    }
                    a.files.insert(hash, Entry { bdt: idx, off: fo, size: padded, len: unpadded, key, ranges });
                }
            }
        }
        if a.files.is_empty() {
            return Err("无法打开游戏数据包。".into());
        }
        Ok(a)
    }

    /// 按游戏内路径（如 /msg/engus/item_dlc01.msgbnd.dcx）取原版文件；原版没有就是 None
    pub fn read(&self, path: &str) -> R<Option<Vec<u8>>> {
        let Some(e) = self.files.get(&path_hash(path)) else { return Ok(None) };
        let mut f = File::open(&self.bdts[e.bdt]).map_err(|x| x.to_string())?;
        f.seek(SeekFrom::Start(e.off)).map_err(|x| x.to_string())?;
        let mut d = vec![0u8; e.size as usize];
        f.read_exact(&mut d).map_err(|x| format!("读取原版 {path} 失败：{x}"))?;
        if let Some(k) = e.key {
            let c = Aes128::new_from_slice(&k).map_err(|x| x.to_string())?;
            for &(s, t) in &e.ranges {
                let (s, t) = (s as usize, (t as usize).min(d.len()));
                for ch in d[s..t].chunks_exact_mut(16) {
                    let mut b = Block::from(<[u8; 16]>::try_from(&*ch).unwrap());
                    c.decrypt_block(&mut b);
                    ch.copy_from_slice(&b);
                }
            }
        }
        if e.len > 0 && (e.len as usize) < d.len() {
            d.truncate(e.len as usize);
        }
        Ok(Some(d))
    }
}

/// 每个游戏目录只解析一次
pub fn open(game_dir: &str) -> R<Arc<Archive>> {
    static CACHE: OnceLock<Mutex<HashMap<String, Arc<Archive>>>> = OnceLock::new();
    let m = CACHE.get_or_init(Default::default);
    let mut g = m.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(a) = g.get(game_dir) {
        return Ok(a.clone());
    }
    let a = Arc::new(Archive::load(&Path::new(game_dir).join("Game"))?);
    g.insert(game_dir.to_string(), a.clone());
    Ok(a)
}
