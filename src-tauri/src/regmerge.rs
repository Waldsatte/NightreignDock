//! regulation.bin：解密、解包、逐行三方合并、重新打包。
//!
//! 层次：AES-256-CBC（前 16 字节是 IV）→ DCX_ZSTD → BND4（每个文件一张 PARAM 表）→ PARAM（定长行）。
//! 合并以游戏自带的 regulation.bin 为底，按模组顺序把每个模组相对原版改过的地方叠上去；
//! 两个模组改了同一行的同一处、改成不一样的值，才算冲突，后加载的生效。
//! 不认识的表（行长对不上原版、格式不是 64 位偏移）整张按文件处理，同样后者生效。

use aes::cipher::{BlockCipherDecrypt, BlockCipherEncrypt, KeyInit};
use aes::{Aes256, Block};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};

type R<T> = Result<T, String>;

/// regulation.bin 的 AES-256 钥匙：各类 FromSoftware 模组工具公开通用的常量，不是游戏文件
const KEY: [u8; 32] = [
    0x9a, 0x8e, 0xe9, 0x0c, 0x4c, 0x01, 0xa4, 0x31, 0x68, 0xa1, 0x7d, 0x9d, 0x75, 0xe4, 0xa7, 0xd0, 0x21, 0x07, 0xeb, 0xcf, 0x43, 0xd5, 0xac, 0xb0,
    0x55, 0x4f, 0x94, 0x16, 0x01, 0xb5, 0x79, 0x18,
];
/// 改了合并规则就加一，旧缓存自动作废
const MERGE_VERSION: &str = "regmerge/2";

// ───────────────────────── 小工具 ─────────────────────────

fn u16le(b: &[u8], o: usize) -> R<u16> {
    b.get(o..o + 2).map(|s| u16::from_le_bytes([s[0], s[1]])).ok_or_else(|| "数据被截断".into())
}
fn u32le(b: &[u8], o: usize) -> R<u32> {
    b.get(o..o + 4).map(|s| u32::from_le_bytes(s.try_into().unwrap())).ok_or_else(|| "数据被截断".into())
}
fn i64le(b: &[u8], o: usize) -> R<i64> {
    b.get(o..o + 8).map(|s| i64::from_le_bytes(s.try_into().unwrap())).ok_or_else(|| "数据被截断".into())
}
fn u32be(b: &[u8], o: usize) -> R<u32> {
    b.get(o..o + 4).map(|s| u32::from_be_bytes(s.try_into().unwrap())).ok_or_else(|| "数据被截断".into())
}
fn put32(b: &mut [u8], o: usize, v: u32) {
    b[o..o + 4].copy_from_slice(&v.to_le_bytes());
}
fn put64(b: &mut [u8], o: usize, v: i64) {
    b[o..o + 8].copy_from_slice(&v.to_le_bytes());
}
fn pad(v: &mut Vec<u8>, a: usize) {
    while v.len() % a != 0 {
        v.push(0);
    }
}
fn utf16z(b: &[u8], o: usize) -> R<String> {
    let mut u = vec![];
    let mut i = o;
    loop {
        let c = u16le(b, i)?;
        if c == 0 {
            break;
        }
        u.push(c);
        i += 2;
    }
    Ok(String::from_utf16_lossy(&u))
}
/// 以 0 结尾的原始字节串（unicode 时按 2 字节单位），不含结尾
fn rawz(b: &[u8], o: usize, wide: bool) -> R<Vec<u8>> {
    let step = if wide { 2 } else { 1 };
    let mut i = o;
    loop {
        let s = b.get(i..i + step).ok_or("名字被截断")?;
        if s.iter().all(|&x| x == 0) {
            return Ok(b[o..i].to_vec());
        }
        i += step;
    }
}

// ───────────────────────── AES ─────────────────────────

fn decrypt(raw: &[u8]) -> R<([u8; 16], Vec<u8>)> {
    if raw.len() < 32 || raw.len() % 16 != 0 {
        return Err("不支持的 regulation.bin 格式。".into());
    }
    let c = Aes256::new_from_slice(&KEY).map_err(|e| e.to_string())?;
    let iv: [u8; 16] = raw[..16].try_into().unwrap();
    let mut prev = iv;
    let mut out = Vec::with_capacity(raw.len() - 16);
    for ch in raw[16..].chunks(16) {
        let cur: [u8; 16] = ch.try_into().unwrap();
        let mut b = Block::from(cur);
        c.decrypt_block(&mut b);
        for (x, p) in b.iter().zip(prev.iter()) {
            out.push(x ^ p);
        }
        prev = cur;
    }
    Ok((iv, out))
}

fn encrypt(iv: [u8; 16], plain: &[u8]) -> Vec<u8> {
    let c = Aes256::new_from_slice(&KEY).unwrap();
    // 原版是补零到整块（DCX 头里记着真实长度）
    let mut p = plain.to_vec();
    pad(&mut p, 16);
    let mut out = iv.to_vec();
    let mut prev = iv;
    for ch in p.chunks(16) {
        let mut x = [0u8; 16];
        for i in 0..16 {
            x[i] = ch[i] ^ prev[i];
        }
        let mut b = Block::from(x);
        c.encrypt_block(&mut b);
        prev = b.into();
        out.extend_from_slice(&prev);
    }
    out
}

// ───────────────────────── DCX ─────────────────────────

const DCX_HEAD: usize = 0x4C;

fn dcx_open(d: &[u8]) -> R<(Vec<u8>, Vec<u8>)> {
    if d.get(0..4) != Some(b"DCX\0") || d.get(0x28..0x2C) != Some(b"ZSTD") {
        return Err("不支持的 regulation.bin 格式。".into());
    }
    let raw_len = u32be(d, 0x1C)? as usize;
    let z_len = u32be(d, 0x20)? as usize;
    let z = d.get(DCX_HEAD..DCX_HEAD + z_len).ok_or("DCX 被截断")?;
    let out = zstd::bulk::decompress(z, raw_len).map_err(|e| format!("解压失败：{e}"))?;
    if out.len() != raw_len {
        return Err("解压后长度不对".into());
    }
    Ok((d[..DCX_HEAD].to_vec(), out))
}

/// 游戏只认小窗口的 zstd 流：窗口 64 KB、不写内容长度，和社区工具产出的一致。
/// 默认参数（窗口 4 MB 起）压出来的文件，游戏读完约十秒后崩溃。
fn zcompress(data: &[u8]) -> std::io::Result<Vec<u8>> {
    use zstd::zstd_safe::CParameter as P;
    let mut c = zstd::bulk::Compressor::new(15)?;
    c.set_parameter(P::ContentSizeFlag(false))?;
    c.set_parameter(P::WindowLog(16))?;
    c.compress(data)
}

fn dcx_seal(head: &[u8], data: &[u8]) -> R<Vec<u8>> {
    let z = zcompress(data).map_err(|e| format!("压缩失败：{e}"))?;
    let mut out = head.to_vec();
    out[0x1C..0x20].copy_from_slice(&(data.len() as u32).to_be_bytes());
    out[0x20..0x24].copy_from_slice(&(z.len() as u32).to_be_bytes());
    out.extend_from_slice(&z);
    pad(&mut out, 0x10);
    Ok(out)
}

// ───────────────────────── BND4 ─────────────────────────

const F_COMPRESSION: u8 = 0x20;
const F_LONG: u8 = 0x10;
const F_IDS: u8 = 0x02;
const F_NAMES: u8 = 0x04 | 0x08;

struct Bnd {
    /// [0, headersEnd) 原样保留，只改每个条目的长度和偏移
    head: Vec<u8>,
    format: u8,
    entry: usize,
    files: Vec<(String, Vec<u8>)>,
}

fn rev_bits(b: u8) -> u8 {
    b.reverse_bits()
}

fn bnd_open(d: &[u8]) -> R<Bnd> {
    if d.get(0..4) != Some(b"BND4") {
        return Err("不是 BND4".into());
    }
    if d[9] != 0 {
        return Err("不支持的 regulation.bin 格式。".into());
    }
    let bit_big = d[10] == 0;
    let n = u32le(d, 0x0C)? as usize;
    let entry = i64le(d, 0x20)? as usize;
    let headers_end = i64le(d, 0x28)? as usize;
    let unicode = d[0x30] != 0;
    let raw = d[0x31];
    let reverse = bit_big || (raw & 1 != 0 && raw & 0x80 == 0);
    let format = if reverse { raw } else { rev_bits(raw) };
    let mut files = Vec::with_capacity(n);
    for i in 0..n {
        let e = 0x40 + i * entry;
        let size = i64le(d, e + 8)? as usize;
        let mut o = e + 0x10;
        if format & F_COMPRESSION != 0 {
            if i64le(d, o)? as usize != size {
                return Err("不支持的 regulation.bin 格式。".into());
            }
            o += 8;
        }
        let off = if format & F_LONG != 0 {
            let v = i64le(d, o)? as usize;
            o += 8;
            v
        } else {
            let v = u32le(d, o)? as usize;
            o += 4;
            v
        };
        if format & F_IDS != 0 {
            o += 4;
        }
        let name = if format & F_NAMES != 0 {
            let no = u32le(d, o)? as usize;
            if unicode {
                utf16z(d, no)?
            } else {
                String::from_utf8_lossy(&rawz(d, no, false)?).into_owned()
            }
        } else {
            format!("#{i}")
        };
        let data = d.get(off..off + size).ok_or("BND4 文件越界")?.to_vec();
        files.push((name, data));
    }
    Ok(Bnd { head: d.get(..headers_end).ok_or("BND4 头越界")?.to_vec(), format, entry, files })
}

fn bnd_seal(b: &Bnd) -> Vec<u8> {
    let mut out = b.head.clone();
    for (i, (_, data)) in b.files.iter().enumerate() {
        if !data.is_empty() {
            pad(&mut out, 0x10);
        }
        let off = out.len() as i64;
        out.extend_from_slice(data);
        let e = 0x40 + i * b.entry;
        put64(&mut out, e + 8, data.len() as i64);
        let mut o = e + 0x10;
        if b.format & F_COMPRESSION != 0 {
            put64(&mut out, o, data.len() as i64);
            o += 8;
        }
        if b.format & F_LONG != 0 {
            put64(&mut out, o, off);
        } else {
            put32(&mut out, o, off as u32);
        }
    }
    out
}

// ───────────────────────── PARAM ─────────────────────────

const P_LONG: u8 = 0x04;
const P_OFFSET_TYPE: u8 = 0x80;

#[derive(Clone)]
struct Row {
    id: i32,
    data: Vec<u8>,
    /// 原始编码的名字，不含结尾 0；None 表示没有名字
    name: Option<Vec<u8>>,
}

#[derive(Clone)]
struct Param {
    /// 0x00..0x40 的表头，写回时修正行数和各偏移
    head: Vec<u8>,
    ptype: Vec<u8>,
    wide: bool,
    size: usize,
    rows: Vec<Row>,
    /// 读进来时的原字节；表没被改过就原样写回
    raw: Option<Vec<u8>>,
}

impl Param {
    fn offset_type(&self) -> bool {
        self.head[0x2D] & P_OFFSET_TYPE != 0
    }
}

/// 只认 64 位偏移的定长表（黑夜君临全部如此）；认不出就返回 None，整张按文件处理
fn param_open(d: &[u8]) -> Option<Param> {
    param_try(d).ok()
}

fn param_try(d: &[u8]) -> R<Param> {
    if d.len() < 0x40 || d[0x2C] != 0 {
        return Err("".into());
    }
    let f2d = d[0x2D];
    let wide = d[0x2E] & 1 != 0;
    if f2d & P_LONG == 0 {
        return Err("".into());
    }
    let n = u16le(d, 0x0A)? as usize;
    let data_start = i64le(d, 0x30)? as usize;
    let ptype = if f2d & P_OFFSET_TYPE != 0 { rawz(d, i64le(d, 0x10)? as usize, false)? } else { vec![] };
    let mut hdr = vec![];
    for i in 0..n {
        let h = 0x40 + i * 0x18;
        let id = u32le(d, h)? as i32;
        let off = i64le(d, h + 8)? as usize;
        let name = i64le(d, h + 16)? as usize;
        hdr.push((id, off, name));
    }
    let size = if n >= 2 {
        let s = hdr[1].1.checked_sub(hdr[0].1).ok_or("")?;
        if hdr.windows(2).any(|w| w[1].1 != w[0].1 + s) || hdr[0].1 != data_start {
            return Err("".into());
        }
        s
    } else if n == 1 {
        // 单行表：行数据一直延伸到字符串区开头
        let end = if f2d & P_OFFSET_TYPE != 0 { i64le(d, 0x10)? as usize } else { u32le(d, 0)? as usize };
        let s = end.checked_sub(hdr[0].1).ok_or("")?;
        if hdr[0].1 != data_start || s == 0 || s > 0x10000 {
            return Err("".into());
        }
        s
    } else {
        return Err("".into());
    };
    let mut rows = Vec::with_capacity(n);
    for (id, off, no) in hdr {
        let data = d.get(off..off + size).ok_or("")?.to_vec();
        let name = if no == 0 { None } else { Some(rawz(d, no, wide)?) };
        rows.push(Row { id, data, name });
    }
    Ok(Param { head: d[..0x40].to_vec(), ptype, wide, size, rows, raw: Some(d.to_vec()) })
}

fn param_seal(p: &Param) -> Vec<u8> {
    if let Some(r) = &p.raw {
        return r.clone();
    }
    let n = p.rows.len();
    let mut out = p.head.clone();
    out[0x0A..0x0C].copy_from_slice(&(n as u16).to_le_bytes());
    let hdr_at = out.len();
    out.resize(hdr_at + n * 0x18, 0);
    let data_start = out.len();
    put64(&mut out, 0x30, data_start as i64);
    for (i, r) in p.rows.iter().enumerate() {
        let h = hdr_at + i * 0x18;
        put32(&mut out, h, r.id as u32);
        put32(&mut out, h + 4, 0);
        let at = out.len() as i64;
        put64(&mut out, h + 8, at);
        out.extend_from_slice(&r.data);
    }
    let at = out.len() as u32;
    put32(&mut out, 0, at);
    if p.offset_type() {
        let at = out.len() as i64;
        put64(&mut out, 0x10, at);
        out.extend_from_slice(&p.ptype);
        out.push(0);
    }
    let null_at = out.len();
    out.extend_from_slice(&[0, 0]);
    let mut seen: HashMap<Vec<u8>, usize> = HashMap::new();
    for (i, r) in p.rows.iter().enumerate() {
        let no = match &r.name {
            None => 0,
            Some(nm) if nm.is_empty() => null_at,
            Some(nm) => *seen.entry(nm.clone()).or_insert_with(|| {
                let at = out.len();
                out.extend_from_slice(nm);
                out.extend_from_slice(if p.wide { &[0, 0] } else { &[0] });
                at
            }),
        };
        put64(&mut out, hdr_at + i * 0x18 + 16, no as i64);
    }
    out.extend_from_slice(&[0, 0]);
    out
}

// ───────────────────────── 整个文件 ─────────────────────────

enum Body {
    Param(Param),
    Raw(Vec<u8>),
}

pub struct Reg {
    iv: [u8; 16],
    dcx: Vec<u8>,
    bnd: Bnd,
    body: Vec<Body>,
}

impl Reg {
    pub fn open(raw: &[u8]) -> R<Reg> {
        let (iv, plain) = decrypt(raw)?;
        let (dcx, inner) = dcx_open(&plain)?;
        let mut bnd = bnd_open(&inner)?;
        let body = bnd
            .files
            .iter_mut()
            .map(|(_, d)| match param_open(d) {
                Some(p) => Body::Param(p),
                None => Body::Raw(std::mem::take(d)),
            })
            .collect();
        Ok(Reg { iv, dcx, bnd, body })
    }

    pub fn load(p: &Path) -> R<Reg> {
        let raw = fs::read(p).map_err(|e| format!("无法读取 {}：{e}", p.display()))?;
        Reg::open(&raw).map_err(|e| format!("{}：{e}", p.display()))
    }

    pub fn seal(&self) -> R<Vec<u8>> {
        let mut bnd = Bnd { head: self.bnd.head.clone(), format: self.bnd.format, entry: self.bnd.entry, files: vec![] };
        for ((name, _), b) in self.bnd.files.iter().zip(&self.body) {
            let d = match b {
                Body::Param(p) => param_seal(p),
                Body::Raw(r) => r.clone(),
            };
            bnd.files.push((name.clone(), d));
        }
        let inner = bnd_seal(&bnd);
        Ok(encrypt(self.iv, &dcx_seal(&self.dcx, &inner)?))
    }

    fn short(name: &str) -> String {
        let n = name.rsplit(['\\', '/']).next().unwrap_or(name);
        n.trim_end_matches(".param").to_string()
    }

    fn index(&self) -> HashMap<String, usize> {
        self.bnd.files.iter().enumerate().map(|(i, (n, _))| (Self::short(n).to_lowercase(), i)).collect()
    }
}

/// 一处没法自动合的地方：两个模组把同一行改成了不同的样子
#[derive(Clone, Debug, serde::Serialize)]
pub struct Conflict {
    /// 表名，比如 EquipParamWeapon
    pub table: String,
    /// 行号；整张表冲突时为 None
    pub row: Option<i32>,
    /// 被盖掉的模组
    pub lost: String,
    /// 生效的模组
    pub won: String,
}

/// 行的键：同一 id 在表里可能出现多次，按第几次出现区分
fn keys(rows: &[Row]) -> Vec<(i32, u32)> {
    let mut seen: HashMap<i32, u32> = HashMap::new();
    rows.iter()
        .map(|r| {
            let k = seen.entry(r.id).or_insert(0);
            *k += 1;
            (r.id, *k)
        })
        .collect()
}

/// 以 base 为底，按顺序叠上各模组相对原版的改动，后者生效。返回合并结果和冲突。
pub fn merge(base: &Reg, mods: &[(String, Reg)]) -> (Reg, Vec<Conflict>) {
    let idx = base.index();
    let mut conflicts = vec![];
    // 每张表：键 → (当前数据, 名字, 每 4 字节是谁改的)
    struct Table {
        order: Vec<(i32, u32)>,
        rows: HashMap<(i32, u32), (Vec<u8>, Option<Vec<u8>>, Vec<Option<usize>>)>,
        whole: Option<usize>,
    }
    let mut tables: BTreeMap<usize, Table> = BTreeMap::new();
    let mut raws: BTreeMap<usize, (Vec<u8>, usize)> = BTreeMap::new();
    let mut extra: Vec<(String, Body, usize)> = vec![];

    for (mi, (label, m)) in mods.iter().enumerate() {
        for ((name, _), body) in m.bnd.files.iter().zip(&m.body) {
            let short = Reg::short(name);
            let Some(&bi) = idx.get(&short.to_lowercase()) else {
                // 原版没有的新文件：后者生效
                if let Some(pos) = extra.iter().position(|(n, _, _)| n.eq_ignore_ascii_case(name)) {
                    let prev = extra[pos].2;
                    conflicts.push(Conflict { table: short.clone(), row: None, lost: mods[prev].0.clone(), won: label.clone() });
                    extra.remove(pos);
                }
                extra.push((name.clone(), clone_body(body), mi));
                continue;
            };
            match (&base.body[bi], body) {
                (Body::Param(bp), Body::Param(mp)) if bp.size == mp.size => {
                    let t = tables.entry(bi).or_insert_with(|| {
                        let ks = keys(&bp.rows);
                        let rows = ks.iter().zip(&bp.rows).map(|(k, r)| (*k, (r.data.clone(), r.name.clone(), vec![None; bp.size.div_ceil(4)]))).collect();
                        Table { order: ks, rows, whole: None }
                    });
                    if let Some(w) = t.whole {
                        // 前面有模组整张替换了这张表（行长不同），行级改动没法叠上去
                        conflicts.push(Conflict { table: short.clone(), row: None, lost: mods[w].0.clone(), won: label.clone() });
                        t.whole = None;
                    }
                    let base_rows: HashMap<(i32, u32), &Row> = keys(&bp.rows).into_iter().zip(&bp.rows).collect();
                    for (k, r) in keys(&mp.rows).into_iter().zip(&mp.rows) {
                        match base_rows.get(&k) {
                            Some(orig) => {
                                if orig.data == r.data {
                                    continue;
                                }
                                let cur = t.rows.get_mut(&k).unwrap();
                                let mut lost: Option<usize> = None;
                                for (w, ch) in r.data.chunks(4).enumerate() {
                                    let a = w * 4;
                                    let b = a + ch.len();
                                    if orig.data[a..b] == *ch {
                                        continue;
                                    }
                                    if let Some(prev) = cur.2[w] {
                                        if cur.0[a..b] != *ch && prev != mi {
                                            lost.get_or_insert(prev);
                                        }
                                    }
                                    cur.0[a..b].copy_from_slice(ch);
                                    cur.2[w] = Some(mi);
                                }
                                if r.name.is_some() {
                                    cur.1 = r.name.clone();
                                }
                                if let Some(p) = lost {
                                    conflicts.push(Conflict { table: short.clone(), row: Some(k.0), lost: mods[p].0.clone(), won: label.clone() });
                                }
                            }
                            None => {
                                // 新增的行
                                let owners = vec![Some(mi); bp.size.div_ceil(4)];
                                if let Some(cur) = t.rows.get(&k) {
                                    if cur.0 != r.data {
                                        if let Some(p) = cur.2.iter().flatten().next() {
                                            conflicts.push(Conflict { table: short.clone(), row: Some(k.0), lost: mods[*p].0.clone(), won: label.clone() });
                                        }
                                    }
                                } else {
                                    t.order.push(k);
                                }
                                t.rows.insert(k, (r.data.clone(), r.name.clone(), owners));
                            }
                        }
                    }
                }
                (b0, b1) => {
                    // 认不出行结构，或者行长和原版不同：整个文件比较
                    let (a, b) = (body_bytes(b0), body_bytes(b1));
                    if a == b {
                        continue;
                    }
                    if let Some((_, prev)) = raws.get(&bi) {
                        if *prev != mi {
                            conflicts.push(Conflict { table: short.clone(), row: None, lost: mods[*prev].0.clone(), won: label.clone() });
                        }
                    } else if let Some(t) = tables.get(&bi) {
                        if let Some(p) = t.rows.values().flat_map(|r| r.2.iter().flatten()).next() {
                            conflicts.push(Conflict { table: short.clone(), row: None, lost: mods[*p].0.clone(), won: label.clone() });
                        }
                    }
                    tables.remove(&bi);
                    raws.insert(bi, (b, mi));
                }
            }
        }
    }

    // 拼出结果
    let mut body: Vec<Body> = base.body.iter().map(clone_body).collect();
    let mut bnd = Bnd { head: base.bnd.head.clone(), format: base.bnd.format, entry: base.bnd.entry, files: base.bnd.files.iter().map(|(n, _)| (n.clone(), vec![])).collect() };
    for (bi, mut t) in tables {
        let Body::Param(bp) = &base.body[bi] else { continue };
        // 游戏按 id 二分查找，行必须有序；稳定排序保住同 id 的先后
        t.order.sort_by_key(|k| *k);
        let rows = t.order.iter().map(|k| {
            let (data, name, _) = t.rows.remove(k).unwrap();
            Row { id: k.0, data, name }
        });
        body[bi] = Body::Param(Param { rows: rows.collect(), raw: None, ..bp.clone() });
    }
    for (bi, (b, _)) in raws {
        body[bi] = match param_open(&b) {
            Some(p) => Body::Param(p),
            None => Body::Raw(b),
        };
    }
    if !extra.is_empty() {
        // 新文件要在 BND4 头里多占条目，头部得重建；这种情况极少，先不支持
        for (n, _, mi) in &extra {
            conflicts.push(Conflict { table: Reg::short(n), row: None, lost: mods[*mi].0.clone(), won: String::new() });
        }
    }
    bnd.files.truncate(body.len());
    (Reg { iv: base.iv, dcx: base.dcx.clone(), bnd, body }, conflicts)
}

fn clone_body(b: &Body) -> Body {
    match b {
        Body::Param(p) => Body::Param(p.clone()),
        Body::Raw(r) => Body::Raw(r.clone()),
    }
}

fn body_bytes(b: &Body) -> Vec<u8> {
    match b {
        Body::Param(p) => param_seal(p),
        Body::Raw(r) => r.clone(),
    }
}

// ───────────────────────── 接到启动流程 ─────────────────────────

/// 一对模组之间的冲突汇总：lost 有 rows 行被 won 盖掉
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Clash {
    pub lost: String,
    pub won: String,
    pub rows: usize,
    pub tables: Vec<String>,
}

/// 上一次合并的结果，模组页据此提示
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct State {
    /// 参与合并的模组（id），按加载顺序；不足两个时为空
    pub inputs: Vec<String>,
    pub clashes: Vec<Clash>,
    /// 合不了（格式不认识之类）时的原因；这时退回「后加载的整份覆盖」
    pub error: String,
}

fn summarize(c: &[Conflict]) -> Vec<Clash> {
    let mut by: BTreeMap<(String, String), (usize, Vec<String>)> = BTreeMap::new();
    for x in c {
        let e = by.entry((x.lost.clone(), x.won.clone())).or_default();
        e.0 += 1;
        if !e.1.contains(&x.table) {
            e.1.push(x.table.clone());
        }
    }
    by.into_iter().map(|((lost, won), (rows, tables))| Clash { lost, won, rows, tables }).collect()
}

pub fn state(inst_dir: &Path) -> Option<State> {
    let b = fs::read(inst_dir.join("merge").join("state.json")).ok()?;
    serde_json::from_slice(&b).ok()
}

fn save_state(root: &Path, s: &State) {
    let _ = fs::create_dir_all(root);
    let _ = fs::write(root.join("state.json"), serde_json::to_vec(s).unwrap_or_default());
}

/// inputs：(模组 id, 它的 regulation.bin)，按加载顺序。不足两个不用合并，返回 None。
/// 合并好的 regulation.bin 放在 inst_dir/merge/<摘要>/，当作最后加载的包；输入没变就直接复用。
/// 合不了也不拦着启动：记下原因，返回 None，游戏照旧用最后加载的那份。
pub fn build(game_dir: &str, inputs: &[(String, PathBuf)], inst_dir: &Path) -> Option<PathBuf> {
    // 启动和后台预热可能同时来，排个队
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let root = inst_dir.join("merge");
    if inputs.len() < 2 {
        let _ = fs::remove_dir_all(&root);
        return None;
    }
    let ids: Vec<String> = inputs.iter().map(|(n, _)| n.clone()).collect();
    match build_inner(game_dir, inputs, &root) {
        Ok((dir, clashes)) => {
            save_state(&root, &State { inputs: ids, clashes, error: String::new() });
            Some(dir)
        }
        Err(e) => {
            save_state(&root, &State { inputs: ids, clashes: vec![], error: e });
            None
        }
    }
}

fn build_inner(game_dir: &str, inputs: &[(String, PathBuf)], root: &Path) -> R<(PathBuf, Vec<Clash>)> {
    let vanilla = Path::new(game_dir).join("Game").join("regulation.bin");
    let base_raw = fs::read(&vanilla).map_err(|e| format!("无法读取游戏原版 regulation.bin：{e}"))?;
    let mut h = Sha256::new();
    h.update(MERGE_VERSION);
    h.update(&base_raw);
    let mut raws = vec![];
    let mut paths = std::collections::HashMap::new();
    for (id, p) in inputs {
        paths.insert(id.clone(), p.clone());
        let r = fs::read(p).map_err(|e| format!("无法读取 {}：{e}", p.display()))?;
        h.update(id.as_bytes());
        h.update((r.len() as u64).to_le_bytes());
        h.update(&r);
        raws.push((id.clone(), r));
    }
    let key = hex::encode(&h.finalize()[..8]);
    let dir = root.join(&key);
    let out = dir.join("regulation.bin");
    let report = dir.join("clashes.json");
    if out.exists() {
        if let Some(c) = fs::read(&report).ok().and_then(|b| serde_json::from_slice::<Vec<Clash>>(&b).ok()) {
            return Ok((dir, c));
        }
    }
    let base = Reg::open(&base_raw).map_err(|e| format!("无法解析游戏原版 regulation.bin：{e}"))?;
    let mut mods = vec![];
    for (id, r) in raws {
        let reg = Reg::open(&r).map_err(|e| format!("无法解析 {}：{e}", paths[&id].display()))?;
        mods.push((id, reg));
    }
    let (merged, conflicts) = merge(&base, &mods);
    let bytes = merged.seal()?;
    let clashes = summarize(&conflicts);
    // 旧缓存清掉，只留这一份
    if let Ok(rd) = fs::read_dir(root) {
        for e in rd.flatten() {
            if e.path().is_dir() {
                let _ = fs::remove_dir_all(e.path());
            }
        }
    }
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let tmp = dir.join("regulation.bin.tmp");
    fs::write(&tmp, &bytes).map_err(|e| e.to_string())?;
    fs::rename(&tmp, &out).map_err(|e| e.to_string())?;
    fs::write(&report, serde_json::to_vec(&clashes).unwrap_or_default()).map_err(|e| e.to_string())?;
    Ok((dir, clashes))
}

// ───────────────────────── 调试 ─────────────────────────

/// --regtest：解开、重打包、再解开，逐表逐行比较
pub fn selftest(p: &Path) -> R<String> {
    let raw = fs::read(p).map_err(|e| e.to_string())?;
    let t0 = std::time::Instant::now();
    let a = Reg::open(&raw)?;
    let t1 = t0.elapsed();
    let sealed = a.seal()?;
    let t2 = t0.elapsed() - t1;
    let b = Reg::open(&sealed)?;
    let mut s = String::new();
    let (mut np, mut nr, mut rows) = (0, 0, 0);
    for (i, (x, y)) in a.body.iter().zip(&b.body).enumerate() {
        match (x, y) {
            (Body::Param(x), Body::Param(y)) => {
                np += 1;
                rows += x.rows.len();
                if x.rows.len() != y.rows.len() || x.rows.iter().zip(&y.rows).any(|(r, q)| r.id != q.id || r.data != q.data || r.name != q.name) {
                    s += &format!("不一致：{}\n", a.bnd.files[i].0);
                }
            }
            (Body::Raw(x), Body::Raw(y)) => {
                nr += 1;
                if x != y {
                    s += &format!("不一致（原样文件）：{}\n", a.bnd.files[i].0);
                }
            }
            _ => s += &format!("类型变了：{}\n", a.bnd.files[i].0),
        }
    }
    // 原版表重新写出来，和原字节比一比
    let inner = dcx_open(&decrypt(&raw)?.1)?.1;
    let orig = bnd_open(&inner)?;
    let mut same = 0;
    let mut raws = vec![];
    for (i, x) in a.body.iter().enumerate() {
        match x {
            Body::Param(p) => {
                let p = &Param { raw: None, ..p.clone() };
                if param_seal(p) == orig.files[i].1 {
                    same += 1;
                } else if param_seal(p)[8..] != orig.files[i].1[8..] {
                    let (x, y) = (param_seal(p), &orig.files[i].1);
                    let d = x.iter().zip(y.iter()).position(|(a, b)| a != b).unwrap_or(x.len().min(y.len()));
                    s += &format!("字节不同：{} 新{} 原{} 首差@{:#x} 行{} 数据起{:#x} 串起{:#x} 新[{:02x?}] 原[{:02x?}]
", Reg::short(&orig.files[i].0), x.len(), y.len(), d, p.rows.len(), i64le(y,0x30).unwrap_or(0), u32le(y,0).unwrap_or(0), &x[d..(d+16).min(x.len())], &y[d..(d+16).min(y.len())]);
                }
            }
            Body::Raw(r) => raws.push(format!("{}({}B,{:02x}{:02x}{:02x}{:02x},rows={})", Reg::short(&orig.files[i].0), r.len(), r.get(0x2C).copied().unwrap_or(0), r.get(0x2D).copied().unwrap_or(0), r.get(0x2E).copied().unwrap_or(0), r.get(0x2F).copied().unwrap_or(0), u16le(r, 0x0A).unwrap_or(0))),
        }
    }
    s += &format!("原样文件：{}
", raws.join(" "));
    let dec = decrypt(&raw)?.1;
    let dlen = 0x4C + u32be(&dec, 0x20)? as usize;
    let tail = &dec[dlen..];
    s = format!(
        "{}\n表 {np} 张（共 {rows} 行），原样文件 {nr} 个；解开 {:?}，打包 {:?}；原大小 {}，新大小 {}\n逐字节一致的表：{same}\n加密尾部填充：{:?}\n{}",
        p.display(),
        t1,
        t2,
        raw.len(),
        sealed.len(),
        tail,
        if s.is_empty() { "往返一致".to_string() } else { s }
    );
    Ok(s)
}

/// --regmerge a b c…：第一个是原版，其余按顺序合并，打印冲突
pub fn mergetest(paths: &[String]) -> R<String> {
    let base = Reg::load(Path::new(&paths[0]))?;
    let mods: Vec<(String, Reg)> = paths[1..].iter().map(|p| Ok((p.clone(), Reg::load(Path::new(p))?))).collect::<R<_>>()?;
    let t0 = std::time::Instant::now();
    let (m, c) = merge(&base, &mods);
    let bytes = m.seal()?;
    let el = t0.elapsed();
    let back = Reg::open(&bytes)?;
    let mut s = format!("合并 {} 个，用时 {el:?}，结果 {} 字节，冲突 {} 处\n", mods.len(), bytes.len(), c.len());
    let mut by: BTreeMap<(String, String, String), usize> = BTreeMap::new();
    for x in &c {
        *by.entry((x.table.clone(), x.lost.clone(), x.won.clone())).or_default() += 1;
    }
    for ((t, l, w), n) in by {
        s += &format!("  {t}: {n} 行  {l} → {w}\n");
    }
    // 抽查：最后一个模组改过的每 4 字节，结果里必须是它的值（后者生效）
    let (idx, bidx) = (back.index(), base.index());
    let mut bad = 0;
    let rowmap = |p: &Param| -> HashMap<(i32, u32), Vec<u8>> { keys(&p.rows).into_iter().zip(&p.rows).map(|(k, r)| (k, r.data.clone())).collect() };
    if let Some(last) = mods.last() {
        for ((name, _), b) in last.1.bnd.files.iter().zip(&last.1.body) {
            let k = Reg::short(name).to_lowercase();
            let (Body::Param(mp), Some(&ri), Some(&oi)) = (b, idx.get(&k), bidx.get(&k)) else { continue };
            let (Body::Param(rp), Body::Param(op)) = (&back.body[ri], &base.body[oi]) else { continue };
            if rp.size != mp.size || op.size != mp.size {
                continue;
            }
            let (got, orig) = (rowmap(rp), rowmap(op));
            for (key, r) in keys(&mp.rows).into_iter().zip(&mp.rows) {
                let g = &got[&key];
                match orig.get(&key) {
                    Some(o) => {
                        if r.data.chunks(4).zip(o.chunks(4)).zip(g.chunks(4)).any(|((m, o), g)| m != o && m != g) {
                            bad += 1;
                        }
                    }
                    None => {
                        if *g != r.data {
                            bad += 1;
                        }
                    }
                }
            }
        }
    }
    s += &format!("最后一个模组的改动没生效的行：{bad}\n");
    Ok(s)
}

/// --regtest dump a b…：逐个文件列出 BND 里的每个条目
pub fn dump(paths: &[String]) -> R<String> {
    let mut s = String::new();
    for p in paths {
        let raw = fs::read(p).map_err(|e| e.to_string())?;
        let r = Reg::open(&raw)?;
        let inner = dcx_open(&decrypt(&raw)?.1)?.1;
        s += &format!("== {p}\nbnd head {} format {:#x} entry {} files {} ver {:?} b04..0c {:02x?} 0x30..0x40 {:02x?}\n", r.bnd.head.len(), r.bnd.format, r.bnd.entry, r.bnd.files.len(), String::from_utf8_lossy(&inner[0x18..0x20]), &inner[4..0xC], &inner[0x30..0x40]);
        for ((name, _), b) in r.bnd.files.iter().zip(&r.body) {
            match b {
                Body::Param(q) => {
                    let named = q.rows.iter().filter(|x| x.name.as_ref().is_some_and(|n| !n.is_empty())).count();
                    s += &format!("{}\tP\trows={}\tsize={}\tnamed={}\thead={:02x?}\tptype={}\n", Reg::short(name), q.rows.len(), q.size, named, &q.head[0x2C..0x30], String::from_utf8_lossy(&q.ptype));
                }
                Body::Raw(d) => s += &format!("{}\tR\tlen={}\n", Reg::short(name), d.len()),
            }
        }
    }
    Ok(s)
}

/// --regtest export <输出目录> <regulation>：每张表写成「行号	十六进制」一行一行，调试用
pub fn export(out: &str, src: &str) -> R<String> {
    let r = Reg::load(Path::new(src))?;
    fs::create_dir_all(out).map_err(|e| e.to_string())?;
    let mut n = 0;
    for ((name, _), b) in r.bnd.files.iter().zip(&r.body) {
        if let Body::Param(q) = b {
            let mut t = String::new();
            for row in &q.rows {
                t += &format!("{}	", row.id);
                for x in &row.data {
                    t += &format!("{x:02x}");
                }
                t += "
";
            }
            fs::write(Path::new(out).join(format!("{}.tsv", Reg::short(name))), t).map_err(|e| e.to_string())?;
            n += 1;
        }
    }
    Ok(format!("导出 {n} 张表"))
}

/// --regtest reseal in out [all]：原样重新封装；带 all 时每张表都重写
pub fn reseal(src: &str, dst: &str, all: bool) -> R<String> {
    if std::env::var("NRD_RECOMP").is_ok() {
        let raw = fs::read(src).map_err(|e| e.to_string())?;
        let (iv, plain) = decrypt(&raw)?;
        if std::env::var("NRD_RECOMP").as_deref() == Ok("enc") {
            let out = encrypt(iv, &plain);
            fs::write(dst, &out).map_err(|e| e.to_string())?;
            return Ok(format!("enc {} 字节 same={}", out.len(), out == raw));
        }
        let (head, inner) = dcx_open(&plain)?;
        let out = encrypt(iv, &dcx_seal(&head, &inner)?);
        fs::write(dst, &out).map_err(|e| e.to_string())?;
        return Ok(format!("recomp {} 字节", out.len()));
    }
    let mut r = Reg::load(Path::new(src))?;
    if all {
        for b in r.body.iter_mut() {
            if let Body::Param(p) = b {
                p.raw = None;
            }
        }
    }
    let out = r.seal()?;
    fs::write(dst, &out).map_err(|e| e.to_string())?;
    Ok(format!("{} 字节", out.len()))
}
