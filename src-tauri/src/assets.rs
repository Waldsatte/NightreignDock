//! 游戏资源文件的结构，以及按结构的三方合并。
//!
//! 认得的层：DCX 压缩壳（KRAK / ZSTD / DFLT）→ BND4、BHF4+BDF4 容器（按里面的文件名）
//! → TPF 贴图包（按贴图名）→ FMG 文本表（按文本 ID）。
//! 合并规则处处一样：以原版为底，每个模组只算它相对原版改了的条目；
//! 只有一个模组改、或几个模组改成一样，直接用；几个模组改成不一样，能往下拆就往下拆，
//! 拆到最底还不一样才算冲突，后加载的生效。
//! 压缩用游戏目录里自带的 Oodle（oo2core_9_win64.dll），NRD 不带。

use std::collections::{BTreeMap, HashMap};
use std::io::Read;
use std::path::Path;
use std::sync::{Mutex, OnceLock};

type R<T> = Result<T, String>;

fn u32le(b: &[u8], o: usize) -> R<u32> {
    b.get(o..o + 4).map(|s| u32::from_le_bytes(s.try_into().unwrap())).ok_or_else(|| "数据被截断".into())
}
fn i32le(b: &[u8], o: usize) -> R<i32> {
    u32le(b, o).map(|v| v as i32)
}
fn i64le(b: &[u8], o: usize) -> R<i64> {
    b.get(o..o + 8).map(|s| i64::from_le_bytes(s.try_into().unwrap())).ok_or_else(|| "数据被截断".into())
}
fn u32be(b: &[u8], o: usize) -> R<u32> {
    b.get(o..o + 4).map(|s| u32::from_be_bytes(s.try_into().unwrap())).ok_or_else(|| "数据被截断".into())
}
fn pad(v: &mut Vec<u8>, a: usize) {
    while v.len() % a != 0 {
        v.push(0);
    }
}
fn set32(v: &mut [u8], o: usize, x: u32) {
    v[o..o + 4].copy_from_slice(&x.to_le_bytes());
}
fn set64(v: &mut [u8], o: usize, x: i64) {
    v[o..o + 8].copy_from_slice(&x.to_le_bytes());
}
/// 以 0 结尾的原始字节串（宽字符按 2 字节），不含结尾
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
fn name_str(raw: &[u8], wide: bool) -> String {
    if wide {
        let u: Vec<u16> = raw.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        String::from_utf16_lossy(&u)
    } else {
        String::from_utf8_lossy(raw).into_owned()
    }
}

// ───────────────────────── Oodle ─────────────────────────

type DecFn = unsafe extern "C" fn(*const u8, i64, *mut u8, i64, i32, i32, i32, *mut u8, i64, *mut u8, *mut u8, *mut u8, i64, i32) -> i64;
type CompFn = unsafe extern "C" fn(i32, *const u8, i64, *mut u8, i32, *const u8, *const u8, *const u8, *mut u8, i64) -> i64;
type OptFn = unsafe extern "C" fn(i32, i32) -> *const u8;

/// OodleLZ_CompressOptions 的大小（2.9 版）
const OPT_LEN: usize = 88;

pub struct Oodle {
    dec: DecFn,
    comp: CompFn,
    /// Kraken Normal 档的默认参数，打开了 seekChunkReset
    opts: [u8; OPT_LEN],
}

impl Oodle {
    pub fn load(game_dir: &str) -> R<&'static Oodle> {
        static CACHE: OnceLock<Mutex<HashMap<String, &'static Oodle>>> = OnceLock::new();
        let m = CACHE.get_or_init(Default::default);
        let mut g = m.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(o) = g.get(game_dir) {
            return Ok(o);
        }
        let p = Path::new(game_dir).join("Game").join("oo2core_9_win64.dll");
        let lib = unsafe { libloading::Library::new(&p) }.map_err(|e| format!("无法加载游戏自带的 Oodle：{e}"))?;
        let lib: &'static libloading::Library = Box::leak(Box::new(lib));
        let dec = unsafe { *lib.get::<DecFn>(b"OodleLZ_Decompress\0").map_err(|e| e.to_string())? };
        let comp = unsafe { *lib.get::<CompFn>(b"OodleLZ_Compress\0").map_err(|e| e.to_string())? };
        let getopt = unsafe { *lib.get::<OptFn>(b"OodleLZ_CompressOptions_GetDefault\0").map_err(|e| e.to_string())? };
        // 游戏按 256KB 一块并行解压，每块必须能单独解开，所以要打开 seekChunkReset（偏移 8）
        let mut opts = [0u8; OPT_LEN];
        unsafe {
            let p = getopt(8, 4);
            if p.is_null() {
                return Err("读不到 Oodle 的默认参数".into());
            }
            std::ptr::copy_nonoverlapping(p, opts.as_mut_ptr(), OPT_LEN);
        }
        opts[8..12].copy_from_slice(&1i32.to_le_bytes());
        let o: &'static Oodle = Box::leak(Box::new(Oodle { dec, comp, opts }));
        g.insert(game_dir.to_string(), o);
        Ok(o)
    }

    fn decompress(&self, src: &[u8], raw_len: usize) -> R<Vec<u8>> {
        let mut out = vec![0u8; raw_len];
        let n = unsafe {
            (self.dec)(src.as_ptr(), src.len() as i64, out.as_mut_ptr(), raw_len as i64, 1, 0, 0, std::ptr::null_mut(), 0, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut(), 0, 3)
        };
        if n != raw_len as i64 {
            return Err("Oodle 解压失败".into());
        }
        Ok(out)
    }

    /// Kraken，Normal 档，每 256KB 一块可单独解压（和原版一样）
    fn compress(&self, raw: &[u8]) -> R<Vec<u8>> {
        let cap = raw.len() + raw.len() / 8 + 0x10000;
        let mut out = vec![0u8; cap];
        let n = unsafe { (self.comp)(8, raw.as_ptr(), raw.len() as i64, out.as_mut_ptr(), 4, self.opts.as_ptr(), std::ptr::null(), std::ptr::null(), std::ptr::null_mut(), 0) };
        if n <= 0 || n as usize > cap {
            return Err("Oodle 压缩失败".into());
        }
        out.truncate(n as usize);
        Ok(out)
    }
}

// ───────────────────────── DCX ─────────────────────────

pub fn is_dcx(d: &[u8]) -> bool {
    d.starts_with(b"DCX\0")
}

pub fn dcx_open(d: &[u8], oo: &Oodle) -> R<Vec<u8>> {
    if !is_dcx(d) {
        return Err("不是 DCX".into());
    }
    let raw = u32be(d, 0x1C)? as usize;
    let z = u32be(d, 0x20)? as usize;
    let start = u32be(d, 0x14)? as usize;
    let src = d.get(start..start + z).ok_or("DCX 被截断")?;
    let out = match d.get(0x28..0x2C) {
        Some(b"KRAK") => oo.decompress(src, raw)?,
        Some(b"ZSTD") => zstd::bulk::decompress(src, raw).map_err(|e| format!("解压失败：{e}"))?,
        Some(b"DFLT") => {
            let mut v = Vec::with_capacity(raw);
            flate2::read::ZlibDecoder::new(src).read_to_end(&mut v).map_err(|e| format!("解压失败：{e}"))?;
            v
        }
        t => return Err(format!("不认识的压缩方式 {:?}", t.map(String::from_utf8_lossy))),
    };
    if out.len() != raw {
        return Err("解压后长度不对".into());
    }
    Ok(out)
}

/// 统一压成 KRAK，和游戏原版一样
pub fn dcx_seal(raw: &[u8], oo: &Oodle) -> R<Vec<u8>> {
    let z = oo.compress(raw)?;
    let mut h: Vec<u8> = vec![];
    h.extend_from_slice(b"DCX\0");
    h.extend_from_slice(&0x11000u32.to_be_bytes());
    for x in [0x18u32, 0x24, 0x44, 0x4C] {
        h.extend_from_slice(&x.to_be_bytes());
    }
    h.extend_from_slice(b"DCS\0");
    h.extend_from_slice(&(raw.len() as u32).to_be_bytes());
    h.extend_from_slice(&(z.len() as u32).to_be_bytes());
    h.extend_from_slice(b"DCP\0KRAK");
    h.extend_from_slice(&0x20u32.to_be_bytes());
    h.extend_from_slice(&[6, 0, 0, 0]);
    h.extend_from_slice(&[0; 12]);
    h.extend_from_slice(&0x10100u32.to_be_bytes());
    h.extend_from_slice(b"DCA\0");
    h.extend_from_slice(&8u32.to_be_bytes());
    h.extend_from_slice(&z);
    pad(&mut h, 0x10);
    Ok(h)
}

// ───────────────────────── BND4 / BHF4 ─────────────────────────

const F_COMPRESSION: u8 = 0x20;
const F_LONG: u8 = 0x10;
const F_IDS: u8 = 0x02;
const F_NAMES: u8 = 0x04 | 0x08;

#[derive(Clone)]
pub struct BFile {
    flags: u8,
    id: i32,
    pub name: String,
    name_raw: Vec<u8>,
    pub data: Vec<u8>,
    /// 原样保留的「解压后大小」；数据换过就重新算
    usize_: Option<i64>,
}

impl BFile {
    /// 换数据：「解压后大小」照原来的记法重算（原来等于数据长度的仍记数据长度，否则记 DCX 里的原始长度）
    fn set(&mut self, d: Vec<u8>) {
        if d == self.data {
            return;
        }
        if let Some(u) = self.usize_ {
            self.usize_ = Some(if u == self.data.len() as i64 || !is_dcx(&d) { d.len() as i64 } else { u32be(&d, 0x1C).unwrap_or(0) as i64 });
        }
        self.data = d;
    }
}

#[derive(Clone)]
pub struct Binder {
    /// BND4 或 BHF4 的前 0x40 字节
    head: Vec<u8>,
    /// BHF4 配套的 BDF4 头（0x30 字节）
    bdf: Option<Vec<u8>>,
    format: u8,
    entry: usize,
    unicode: bool,
    pub files: Vec<BFile>,
}

fn entry_size(format: u8) -> usize {
    let mut n = 0x10;
    if format & F_COMPRESSION != 0 {
        n += 8;
    }
    n += if format & F_LONG != 0 { 8 } else { 4 };
    if format & F_IDS != 0 {
        n += 4;
    }
    if format & F_NAMES != 0 {
        n += 4;
    }
    n
}

/// 文件名哈希表用的哈希：小写、正斜杠、以 / 开头，h = h * 37 + c（按 UTF-16 码元）
fn name_hash(name: &str) -> u32 {
    let mut s = name.to_lowercase().replace('\\', "/");
    if !s.starts_with('/') {
        s.insert(0, '/');
    }
    s.encode_utf16().fold(0u32, |h, c| h.wrapping_mul(37).wrapping_add(c as u32))
}

fn is_prime(p: u32) -> bool {
    if p < 2 {
        return false;
    }
    let mut i = 2;
    while i * i <= p {
        if p % i == 0 {
            return false;
        }
        i += 1;
    }
    true
}

impl Binder {
    pub fn is(d: &[u8]) -> bool {
        d.starts_with(b"BND4") || d.starts_with(b"BHF4")
    }

    /// BND4 传 None；BHF4 传配套的 BDF4
    pub fn open(d: &[u8], bdt: Option<&[u8]>) -> R<Binder> {
        let split = d.starts_with(b"BHF4");
        if !d.starts_with(b"BND4") && !split {
            return Err("不是 BND4".into());
        }
        if split != bdt.is_some() {
            return Err("BHF4 缺少配套数据".into());
        }
        if d.get(9) != Some(&0) {
            return Err("不支持大端序容器".into());
        }
        let bit_big = d[10] == 0;
        let n = u32le(d, 0x0C)? as usize;
        let entry = i64le(d, 0x20)? as usize;
        let unicode = *d.get(0x30).ok_or("头被截断")? != 0;
        let raw = d[0x31];
        let reverse = bit_big || (raw & 1 != 0 && raw & 0x80 == 0);
        let format = if reverse { raw } else { raw.reverse_bits() };
        if entry != entry_size(format) || format == 0x04 {
            return Err("不支持的容器格式".into());
        }
        let src = bdt.unwrap_or(d);
        let mut files = Vec::with_capacity(n);
        for i in 0..n {
            let e = 0x40 + i * entry;
            let flags = *d.get(e).ok_or("头被截断")?;
            let size = i64le(d, e + 8)? as usize;
            let mut o = e + 0x10;
            let mut usize_ = None;
            if format & F_COMPRESSION != 0 {
                usize_ = Some(i64le(d, o)?);
                o += 8;
            }
            let off = if format & F_LONG != 0 {
                o += 8;
                i64le(d, o - 8)? as usize
            } else {
                o += 4;
                u32le(d, o - 4)? as usize
            };
            let mut id = -1;
            if format & F_IDS != 0 {
                id = i32le(d, o)?;
                o += 4;
            }
            let (name, name_raw) = if format & F_NAMES != 0 {
                let r = rawz(d, u32le(d, o)? as usize, unicode)?;
                (name_str(&r, unicode), r)
            } else {
                (format!("#{id}#{i}"), vec![])
            };
            let data = src.get(off..off + size).ok_or("容器里的文件越界")?.to_vec();
            files.push(BFile { flags, id, name, name_raw, data, usize_ });
        }
        Ok(Binder { head: d[..0x40].to_vec(), bdf: bdt.map(|b| b.get(..0x30).unwrap_or(b).to_vec()), format, entry, unicode, files })
    }

    /// 返回 (头, BHF4 时的数据文件)
    pub fn seal(&self) -> (Vec<u8>, Option<Vec<u8>>) {
        let split = self.bdf.is_some();
        let mut h = self.head[..0x40].to_vec();
        set32(&mut h, 0x0C, self.files.len() as u32);
        set64(&mut h, 0x20, self.entry as i64);
        set64(&mut h, 0x28, 0);
        set64(&mut h, 0x38, 0);
        let ext = h[0x32];
        let mut slots = vec![];
        for f in &self.files {
            let e = h.len();
            h.push(f.flags);
            h.extend_from_slice(&[0, 0, 0]);
            h.extend_from_slice(&(-1i32).to_le_bytes());
            h.extend_from_slice(&[0; 8]);
            if self.format & F_COMPRESSION != 0 {
                h.extend_from_slice(&[0; 8]);
            }
            h.extend_from_slice(if self.format & F_LONG != 0 { &[0u8; 8][..] } else { &[0u8; 4][..] });
            if self.format & F_IDS != 0 {
                h.extend_from_slice(&f.id.to_le_bytes());
            }
            if self.format & F_NAMES != 0 {
                h.extend_from_slice(&[0; 4]);
            }
            slots.push(e);
        }
        if self.format & F_NAMES != 0 {
            for (f, &e) in self.files.iter().zip(&slots) {
                let at = h.len() as u32;
                set32(&mut h, e + self.entry - 4, at);
                h.extend_from_slice(&f.name_raw);
                h.extend_from_slice(if self.unicode { &[0u8, 0][..] } else { &[0u8][..] });
            }
        }
        if ext == 4 {
            pad(&mut h, 8);
            let at = h.len() as i64;
            set64(&mut h, 0x38, at);
            let n = self.files.len() as u32;
            let groups = (n / 7..=100_000).find(|&p| is_prime(p)).unwrap_or(1);
            let mut lists: Vec<Vec<(u32, i32)>> = vec![vec![]; groups as usize];
            for (i, f) in self.files.iter().enumerate() {
                let hh = name_hash(&f.name);
                lists[(hh % groups) as usize].push((hh, i as i32));
            }
            for l in &mut lists {
                l.sort_by_key(|x| x.0);
            }
            let hp = h.len();
            h.extend_from_slice(&[0; 8]);
            h.extend_from_slice(&groups.to_le_bytes());
            h.extend_from_slice(&[0x10, 8, 8, 0]);
            let mut idx = 0i32;
            for l in &lists {
                h.extend_from_slice(&(l.len() as i32).to_le_bytes());
                h.extend_from_slice(&idx.to_le_bytes());
                idx += l.len() as i32;
            }
            let hashes_at = h.len() as i64;
            set64(&mut h, hp, hashes_at);
            for l in &lists {
                for (hh, i) in l {
                    h.extend_from_slice(&hh.to_le_bytes());
                    h.extend_from_slice(&i.to_le_bytes());
                }
            }
        }
        if !split {
            let end = h.len() as i64;
            set64(&mut h, 0x28, end);
        }
        let mut data = if split { self.bdf.clone().unwrap() } else { vec![] };
        let base = if split { 0 } else { h.len() };
        for (f, &e) in self.files.iter().zip(&slots) {
            if !f.data.is_empty() {
                while (base + data.len()) % 0x10 != 0 {
                    data.push(0);
                }
            }
            let off = (base + data.len()) as i64;
            data.extend_from_slice(&f.data);
            set64(&mut h, e + 8, f.data.len() as i64);
            let mut o = e + 0x10;
            if self.format & F_COMPRESSION != 0 {
                let us = f.usize_.unwrap_or_else(|| if is_dcx(&f.data) { u32be(&f.data, 0x1C).unwrap_or(0) as i64 } else { f.data.len() as i64 });
                set64(&mut h, o, us);
                o += 8;
            }
            if self.format & F_LONG != 0 {
                set64(&mut h, o, off);
            } else {
                set32(&mut h, o, off as u32);
            }
        }
        if split {
            (h, Some(data))
        } else {
            h.extend_from_slice(&data);
            (h, None)
        }
    }
}

// ───────────────────────── TPF ─────────────────────────

#[derive(Clone)]
pub struct Tex {
    pub name: String,
    name_raw: Vec<u8>,
    meta: [u8; 4],
    float: Option<Vec<u8>>,
    pub data: Vec<u8>,
}

#[derive(Clone)]
pub struct Tpf {
    head: [u8; 4],
    pub texs: Vec<Tex>,
}

impl Tpf {
    pub fn is(d: &[u8]) -> bool {
        d.starts_with(b"TPF\0")
    }

    pub fn open(d: &[u8]) -> R<Tpf> {
        if !Tpf::is(d) {
            return Err("不是 TPF".into());
        }
        let n = u32le(d, 8)? as usize;
        let head: [u8; 4] = d.get(0x0C..0x10).ok_or("TPF 被截断")?.try_into().unwrap();
        if head[0] != 0 {
            return Err("只支持 PC 版贴图包".into());
        }
        let wide = head[2] == 1;
        let mut texs = vec![];
        let mut o = 0x10;
        for _ in 0..n {
            let off = u32le(d, o)? as usize;
            let size = u32le(d, o + 4)? as usize;
            let meta: [u8; 4] = d.get(o + 8..o + 12).ok_or("TPF 被截断")?.try_into().unwrap();
            let name_raw = rawz(d, u32le(d, o + 12)? as usize, wide)?;
            let has_float = i32le(d, o + 16)?;
            o += 20;
            let mut float = None;
            if has_float == 1 {
                let len = u32le(d, o + 4)? as usize;
                float = Some(d.get(o..o + 8 + len).ok_or("TPF 被截断")?.to_vec());
                o += 8 + len;
            }
            let data = d.get(off..off + size).ok_or("TPF 贴图越界")?.to_vec();
            texs.push(Tex { name: name_str(&name_raw, wide), name_raw, meta, float, data });
        }
        Ok(Tpf { head, texs })
    }

    pub fn seal(&self) -> Vec<u8> {
        let wide = self.head[2] == 1;
        let mut h = b"TPF\0".to_vec();
        h.extend_from_slice(&[0; 4]);
        h.extend_from_slice(&(self.texs.len() as u32).to_le_bytes());
        h.extend_from_slice(&self.head);
        let mut slots = vec![];
        for t in &self.texs {
            slots.push(h.len());
            h.extend_from_slice(&[0; 8]);
            h.extend_from_slice(&t.meta);
            h.extend_from_slice(&[0; 4]);
            h.extend_from_slice(&(t.float.is_some() as i32).to_le_bytes());
            if let Some(f) = &t.float {
                h.extend_from_slice(f);
            }
        }
        for (t, &s) in self.texs.iter().zip(&slots) {
            let at = h.len() as u32;
            set32(&mut h, s + 12, at);
            h.extend_from_slice(&t.name_raw);
            h.extend_from_slice(if wide { &[0u8, 0][..] } else { &[0u8][..] });
        }
        let start = h.len();
        for (t, &s) in self.texs.iter().zip(&slots) {
            let at = h.len() as u32;
            set32(&mut h, s, at);
            set32(&mut h, s + 4, t.data.len() as u32);
            h.extend_from_slice(&t.data);
        }
        let size = (h.len() - start) as u32;
        set32(&mut h, 4, size);
        h
    }
}

// ───────────────────────── FMG ─────────────────────────

#[derive(Clone)]
pub struct Fmg {
    head: [u8; 4],
    /// id → 文本（UTF-16 码元，None 表示空条目）
    pub entries: BTreeMap<i32, Option<Vec<u16>>>,
}

impl Fmg {
    pub fn open(d: &[u8]) -> R<Fmg> {
        if d.len() < 0x28 || d[0] != 0 || d[1] != 0 || d[2] != 2 {
            return Err("只支持新版文本表".into());
        }
        let groups = u32le(d, 0x0C)? as usize;
        let offs = i64le(d, 0x18)? as usize;
        let mut entries = BTreeMap::new();
        for g in 0..groups {
            let o = 0x28 + g * 16;
            let idx = u32le(d, o)? as usize;
            let (first, last) = (i32le(d, o + 4)?, i32le(d, o + 8)?);
            for (j, id) in (first..=last).enumerate() {
                let so = i64le(d, offs + (idx + j) * 8)? as usize;
                let text = if so == 0 {
                    None
                } else {
                    let r = rawz(d, so, true)?;
                    Some(r.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect())
                };
                entries.insert(id, text);
            }
        }
        Ok(Fmg { head: d[..4].try_into().unwrap(), entries })
    }

    pub fn seal(&self) -> Vec<u8> {
        let ids: Vec<i32> = self.entries.keys().copied().collect();
        let mut groups = vec![];
        let mut i = 0;
        while i < ids.len() {
            let s = i;
            while i + 1 < ids.len() && ids[i + 1] == ids[i] + 1 {
                i += 1;
            }
            groups.push((s, ids[s], ids[i]));
            i += 1;
        }
        let mut h = self.head.to_vec();
        h.extend_from_slice(&[0; 4]);
        h.extend_from_slice(&[1, 0, 0, 0]);
        h.extend_from_slice(&(groups.len() as u32).to_le_bytes());
        h.extend_from_slice(&(ids.len() as u32).to_le_bytes());
        h.extend_from_slice(&0xFFu32.to_le_bytes());
        h.extend_from_slice(&[0; 16]);
        for (s, a, b) in &groups {
            h.extend_from_slice(&(*s as i32).to_le_bytes());
            h.extend_from_slice(&a.to_le_bytes());
            h.extend_from_slice(&b.to_le_bytes());
            h.extend_from_slice(&[0; 4]);
        }
        let offs = h.len();
        set64(&mut h, 0x18, offs as i64);
        h.resize(offs + ids.len() * 8, 0);
        for (k, t) in self.entries.values().enumerate() {
            if let Some(t) = t {
                let at = h.len() as i64;
                set64(&mut h, offs + k * 8, at);
                for c in t {
                    h.extend_from_slice(&c.to_le_bytes());
                }
                h.extend_from_slice(&[0, 0]);
            }
        }
        let size = h.len() as u32;
        set32(&mut h, 4, size);
        h
    }
}

// ───────────────────────── Wwise 音效库 BNK ─────────────────────────

/// 一个条目：id 加上它原样的字节（HIRC 对象含类型和长度，音频是数据本身，STID 是一条名字）
#[derive(Clone)]
struct Item {
    id: u32,
    raw: Vec<u8>,
}

#[derive(Clone)]
pub struct Bnk {
    /// 所有块按原顺序；HIRC / DIDX / DATA / STID 的内容封回时重新生成
    chunks: Vec<([u8; 4], Vec<u8>)>,
    objs: Vec<Item>,
    media: Vec<Item>,
    stid_kind: u32,
    names: Vec<Item>,
}

impl Bnk {
    pub fn is(d: &[u8]) -> bool {
        d.starts_with(b"BKHD")
    }

    pub fn open(d: &[u8]) -> R<Bnk> {
        let mut chunks = vec![];
        let mut o = 0;
        while o < d.len() {
            let tag: [u8; 4] = d.get(o..o + 4).ok_or("数据被截断")?.try_into().unwrap();
            let n = u32le(d, o + 4)? as usize;
            chunks.push((tag, d.get(o + 8..o + 8 + n).ok_or("数据被截断")?.to_vec()));
            o += 8 + n;
        }
        let get = |t: &[u8; 4]| chunks.iter().find(|(x, _)| x == t).map(|(_, p)| p.as_slice());
        let mut objs = vec![];
        if let Some(h) = get(b"HIRC") {
            let n = u32le(h, 0)? as usize;
            let mut o = 4;
            for _ in 0..n {
                let sz = u32le(h, o + 1)? as usize;
                if sz < 4 {
                    return Err("HIRC 对象太短".into());
                }
                objs.push(Item { id: u32le(h, o + 5)?, raw: h.get(o..o + 5 + sz).ok_or("数据被截断")?.to_vec() });
                o += 5 + sz;
            }
            if o != h.len() {
                return Err("HIRC 长度对不上".into());
            }
        }
        let mut media = vec![];
        if let Some(x) = get(b"DIDX") {
            let data = get(b"DATA").ok_or("有 DIDX 没有 DATA")?;
            for e in x.chunks(12) {
                let (id, off, sz) = (u32le(e, 0)?, u32le(e, 4)? as usize, u32le(e, 8)? as usize);
                media.push(Item { id, raw: data.get(off..off + sz).ok_or("音频越界")?.to_vec() });
            }
        }
        let (mut stid_kind, mut names) = (1, vec![]);
        if let Some(s) = get(b"STID") {
            stid_kind = u32le(s, 0)?;
            let n = u32le(s, 4)? as usize;
            let mut o = 8;
            for _ in 0..n {
                let l = *s.get(o + 4).ok_or("数据被截断")? as usize;
                names.push(Item { id: u32le(s, o)?, raw: s.get(o..o + 5 + l).ok_or("数据被截断")?.to_vec() });
                o += 5 + l;
            }
        }
        Ok(Bnk { chunks, objs, media, stid_kind, names })
    }

    pub fn seal(&self) -> Vec<u8> {
        let mut ms: Vec<&Item> = self.media.iter().collect();
        ms.sort_by_key(|m| m.id);
        let (mut data, mut didx) = (vec![], vec![]);
        for m in ms {
            pad(&mut data, 16);
            didx.extend_from_slice(&m.id.to_le_bytes());
            didx.extend_from_slice(&(data.len() as u32).to_le_bytes());
            didx.extend_from_slice(&(m.raw.len() as u32).to_le_bytes());
            data.extend_from_slice(&m.raw);
        }
        let mut hirc = (self.objs.len() as u32).to_le_bytes().to_vec();
        for o in &self.objs {
            hirc.extend_from_slice(&o.raw);
        }
        let mut stid = self.stid_kind.to_le_bytes().to_vec();
        stid.extend_from_slice(&(self.names.len() as u32).to_le_bytes());
        for n in &self.names {
            stid.extend_from_slice(&n.raw);
        }
        let mut body: Vec<([u8; 4], Vec<u8>)> = self
            .chunks
            .iter()
            .map(|(t, p)| {
                let p = match t {
                    b"HIRC" => hirc.clone(),
                    b"DIDX" => didx.clone(),
                    b"DATA" => data.clone(),
                    b"STID" => stid.clone(),
                    _ => p.clone(),
                };
                (*t, p)
            })
            .collect();
        // BKHD 的固定字段后面补零，让 DATA 的内容落在 16 字节边界上
        let bk = body.iter().position(|(t, _)| t == b"BKHD");
        let dt = body.iter().position(|(t, _)| t == b"DATA");
        if let (Some(bk), Some(dt)) = (bk, dt) {
            if bk < dt && body[bk].1.len() >= 20 {
                let between: usize = body[bk + 1..dt].iter().map(|(_, p)| 8 + p.len()).sum();
                let fixed = body[..bk].iter().map(|(_, p)| 8 + p.len()).sum::<usize>() + 8 + 20;
                let padn = (16 - (fixed + between + 8) % 16) % 16;
                body[bk].1.truncate(20);
                body[bk].1.resize(20 + padn, 0);
            }
        }
        let mut out = vec![];
        for (t, p) in body {
            out.extend_from_slice(&t);
            out.extend_from_slice(&(p.len() as u32).to_le_bytes());
            out.extend_from_slice(&p);
        }
        out
    }
}

/// 排出合并后的先后顺序。顺序本身也按三方合并：
/// 哪个模组把原版条目重新排过，就用它的顺序当骨架（几个都排过，后加载的生效）；
/// 其余新加的条目，放在它在自己模组里前一个条目的后面，排第一的就放最前面。
fn place<T>(merged: Vec<T>, base: &[T], mods: &[Vec<T>], key: impl Fn(&T) -> String) -> Vec<T> {
    use std::collections::HashSet;
    let want: HashSet<String> = merged.iter().map(&key).collect();
    let bk: Vec<String> = base.iter().map(&key).collect();
    let bset: HashSet<&String> = bk.iter().collect();
    let keys = |m: &Vec<T>| m.iter().map(&key).collect::<Vec<String>>();
    let reordered = |mk: &Vec<String>| {
        let mine: HashSet<&String> = mk.iter().collect();
        let a: Vec<&String> = mk.iter().filter(|k| bset.contains(k)).collect();
        let b: Vec<&String> = bk.iter().filter(|k| mine.contains(k)).collect();
        a != b
    };
    let mks: Vec<Vec<String>> = mods.iter().map(keys).collect();
    let skel = mks.iter().rev().find(|mk| reordered(mk));
    let mut order: Vec<String> = vec![];
    let mut placed: HashSet<String> = HashSet::new();
    let put = |order: &mut Vec<String>, placed: &mut HashSet<String>, seq: &[String], i: usize| {
        let k = &seq[i];
        if placed.contains(k) || !want.contains(k) {
            return;
        }
        let at = match i.checked_sub(1) {
            None => 0,
            Some(p) => (0..=p).rev().find_map(|q| order.iter().position(|o| *o == seq[q])).map(|x| x + 1).unwrap_or(0),
        };
        order.insert(at, k.clone());
        placed.insert(k.clone());
    };
    match skel {
        Some(sk) => {
            for k in sk.iter().filter(|k| want.contains(*k)) {
                order.push(k.clone());
                placed.insert(k.clone());
            }
            for i in 0..bk.len() {
                put(&mut order, &mut placed, &bk, i);
            }
        }
        None => {
            order = bk.clone();
            placed = bk.iter().cloned().collect();
        }
    }
    for mk in &mks {
        for i in 0..mk.len() {
            put(&mut order, &mut placed, mk, i);
        }
    }
    let mut by: HashMap<String, T> = merged.into_iter().map(|x| (key(&x), x)).collect();
    order.into_iter().filter_map(|k| by.remove(&k)).collect()
}

fn merge_bnk(ctx: &mut Ctx, file: &str, what: &str, base: Option<&[u8]>, ch: &[&(String, Vec<u8>)]) -> R<Vec<u8>> {
    let b = match base {
        Some(b) if Bnk::is(b) => Some(Bnk::open(b)?),
        _ => None,
    };
    let mut mods = vec![];
    for (m, v) in ch {
        mods.push((m.clone(), Bnk::open(v)?));
    }
    let mut out = b.clone().unwrap_or_else(|| mods.last().unwrap().1.clone());
    // 模组没带的条目照原版留着：没人用的对象无害，缺了被引用的才会出事
    let part = |ctx: &mut Ctx, tag: &str, pick: fn(&Bnk) -> &Vec<Item>| -> R<Vec<Item>> {
        let bv = b.as_ref().map(|x| pick(x).clone()).unwrap_or_default();
        let mv: Vec<(String, Vec<Item>)> = mods.iter().map(|(m, x)| (m.clone(), pick(x).clone())).collect();
        let merged = keyed(
            ctx,
            file,
            &if what.is_empty() { tag.to_string() } else { format!("{what}/{tag}") },
            bv.clone(),
            mv.clone(),
            |x: &Item| format!("{:08x}", x.id),
            |x: &Item| x.raw.as_slice(),
            |x: &mut Item, d| x.raw = d,
        )?;
        Ok(place(merged, &bv, &mv.into_iter().map(|(_, v)| v).collect::<Vec<_>>(), |x: &Item| format!("{:08x}", x.id)))
    };
    out.objs = part(ctx, "HIRC", |x| &x.objs)?;
    out.media = part(ctx, "DATA", |x| &x.media)?;
    out.names = part(ctx, "STID", |x| &x.names)?;
    // 其余的块整块三方合并
    for i in 0..out.chunks.len() {
        let t = out.chunks[i].0;
        if matches!(&t, b"HIRC" | b"DIDX" | b"DATA" | b"STID") {
            continue;
        }
        let bp = b.as_ref().and_then(|x| x.chunks.iter().find(|c| c.0 == t)).map(|c| c.1.clone());
        let vs: Vec<(String, Vec<u8>)> = mods.iter().filter_map(|(m, x)| x.chunks.iter().find(|c| c.0 == t).map(|c| (m.clone(), c.1.clone()))).collect();
        if vs.is_empty() {
            continue;
        }
        let sub = format!("{what}/{}", String::from_utf8_lossy(&t));
        out.chunks[i].1 = if &t == b"BKHD" {
            // 只比固定字段，补齐用的零不算改动
            let cut = |p: &[u8]| p[..p.len().min(20)].to_vec();
            let vs: Vec<(String, Vec<u8>)> = vs.iter().map(|(m, p)| (m.clone(), cut(p))).collect();
            merge(ctx, file, &sub, bp.as_deref().map(cut).as_deref(), &vs)?
        } else {
            merge(ctx, file, &sub, bp.as_deref(), &vs)?
        };
    }
    Ok(out.seal())
}

// ───────────────────────── 三方合并 ─────────────────────────

/// 一处真冲突：lost 的改动被 won 盖掉；what 是文件路径（必要时带里面的条目）
#[derive(Clone, Debug)]
pub struct Hit {
    pub lost: String,
    pub won: String,
    pub file: String,
    /// 文件里的具体条目，排查用
    #[allow(dead_code)]
    pub what: String,
}

pub struct Ctx<'a> {
    pub game_dir: &'a str,
    pub hits: Vec<Hit>,
    oo: Option<&'static Oodle>,
}

impl<'a> Ctx<'a> {
    pub fn new(game_dir: &'a str) -> Self {
        Ctx { game_dir, hits: vec![], oo: None }
    }
    fn oodle(&mut self) -> R<&'static Oodle> {
        if self.oo.is_none() {
            self.oo = Some(Oodle::load(self.game_dir)?);
        }
        Ok(self.oo.unwrap())
    }
}

/// 相对原版改了的版本（按加载顺序）；去掉和原版一样的
fn changed<'v>(base: Option<&[u8]>, vers: &'v [(String, Vec<u8>)]) -> Vec<&'v (String, Vec<u8>)> {
    vers.iter().filter(|(_, v)| Some(v.as_slice()) != base).collect()
}

/// 改动都一样（或只有一个模组改）就不用拆
fn agreed<'v>(ch: &[&'v (String, Vec<u8>)]) -> Option<&'v Vec<u8>> {
    let last = &ch.last()?.1;
    ch.iter().all(|(_, v)| v == last).then_some(last)
}

/// 拆不下去了：后加载的生效，和它不一样的都记一笔
fn whole(ctx: &mut Ctx, file: &str, what: &str, ch: &[&(String, Vec<u8>)]) -> Vec<u8> {
    let (won, last) = ch.last().map(|(m, v)| (m.clone(), v.clone())).unwrap();
    for (m, v) in &ch[..ch.len() - 1] {
        if *v != last && *m != won {
            ctx.hits.push(Hit { lost: m.clone(), won: won.clone(), file: file.into(), what: what.into() });
        }
    }
    last
}

/// 一份文件的三方合并。file 是给人看的路径，what 是文件里的位置。
pub fn merge(ctx: &mut Ctx, file: &str, what: &str, base: Option<&[u8]>, vers: &[(String, Vec<u8>)]) -> R<Vec<u8>> {
    let ch = changed(base, vers);
    if ch.is_empty() {
        return Ok(base.map(|b| b.to_vec()).or_else(|| vers.last().map(|v| v.1.clone())).unwrap_or_default());
    }
    if let Some(v) = agreed(&ch) {
        return Ok(v.clone());
    }
    let first = &ch[0].1;
    let hits_before = ctx.hits.len();
    let r = if is_dcx(first) {
        merge_dcx(ctx, file, what, base, &ch)
    } else if Binder::is(first) && first.starts_with(b"BND4") {
        merge_binder(ctx, file, what, base, &ch)
    } else if Tpf::is(first) {
        merge_tpf(ctx, file, what, base, &ch)
    } else if Bnk::is(first) {
        merge_bnk(ctx, file, what, base, &ch)
    } else if what.to_lowercase().ends_with(".fmg") || file.to_lowercase().ends_with(".fmg") {
        merge_fmg(ctx, file, what, base, &ch)
    } else {
        return Ok(whole(ctx, file, what, &ch));
    };
    match r {
        Ok(v) => Ok(v),
        // 结构不认识：退回整份，后者生效
        Err(_) => {
            ctx.hits.truncate(hits_before);
            Ok(whole(ctx, file, what, &ch))
        }
    }
}

fn merge_dcx(ctx: &mut Ctx, file: &str, what: &str, base: Option<&[u8]>, ch: &[&(String, Vec<u8>)]) -> R<Vec<u8>> {
    let oo = ctx.oodle()?;
    let b = match base {
        Some(b) if is_dcx(b) => Some(dcx_open(b, oo)?),
        _ => None,
    };
    let mut vs = vec![];
    for (m, v) in ch {
        vs.push((m.clone(), dcx_open(v, oo)?));
    }
    let inner = merge(ctx, file, what, b.as_deref(), &vs)?;
    dcx_seal(&inner, oo)
}

/// 按键三方合并一组条目。data 取条目的字节，sub 把多份改动合成一份。
fn keyed<T: Clone>(
    ctx: &mut Ctx,
    file: &str,
    what: &str,
    base: Vec<T>,
    mods: Vec<(String, Vec<T>)>,
    key: impl Fn(&T) -> String,
    data: impl Fn(&T) -> &[u8],
    set: impl Fn(&mut T, Vec<u8>),
) -> R<Vec<T>> {
    let mut order: Vec<String> = vec![];
    let mut cur: HashMap<String, T> = HashMap::new();
    let mut base_of: HashMap<String, Vec<u8>> = HashMap::new();
    for t in base {
        let k = key(&t).to_lowercase();
        base_of.insert(k.clone(), data(&t).to_vec());
        order.push(k.clone());
        cur.insert(k, t);
    }
    // 每个键：改了它的模组和改成的样子
    let mut edits: BTreeMap<String, Vec<(String, T)>> = BTreeMap::new();
    for (m, items) in mods {
        for t in items {
            let k = key(&t).to_lowercase();
            if base_of.get(&k).map(|b| b.as_slice()) == Some(data(&t)) {
                continue;
            }
            if !cur.contains_key(&k) && !edits.contains_key(&k) {
                order.push(k.clone());
            }
            edits.entry(k).or_default().push((m.clone(), t));
        }
    }
    for (k, es) in edits {
        let last = es.last().unwrap().1.clone();
        let vers: Vec<(String, Vec<u8>)> = es.iter().map(|(m, t)| (m.clone(), data(t).to_vec())).collect();
        let sub = if what.is_empty() { key(&last) } else { format!("{what}/{}", key(&last)) };
        let merged = merge(ctx, file, &sub, base_of.get(&k).map(|b| b.as_slice()), &vers)?;
        let mut t = last;
        set(&mut t, merged);
        cur.insert(k, t);
    }
    Ok(order.into_iter().filter_map(|k| cur.remove(&k)).collect())
}

/// 每个文件属于哪一段编号：编号断开的地方另起一段，段名就是起点编号
fn id_runs(fs: &[BFile]) -> HashMap<String, i32> {
    let mut g = HashMap::new();
    let (mut start, mut prev) = (0, None::<i32>);
    for f in fs {
        if prev.map(|p| f.id != p + 1).unwrap_or(true) {
            start = f.id;
        }
        g.insert(f.name.to_lowercase(), start);
        prev = Some(f.id);
    }
    g
}

/// 按段顺着往下编：每段从起点开始，按排好的先后依次 +1
fn by_runs(order: &[String], runs: &HashMap<String, i32>) -> Option<Vec<i32>> {
    let mut next: HashMap<i32, i32> = HashMap::new();
    order
        .iter()
        .map(|k| {
            let g = *runs.get(k)?;
            let c = *next.get(&g).unwrap_or(&g);
            next.insert(g, c + 1);
            Some(c)
        })
        .collect()
}

/// 容器里文件的编号：多数容器是「每段从一个起点往后连着编」，模组新加的文件接在所在段后面。
/// 几个模组往同一段里加，编号会撞，所以合并后按段重新编。
/// 只有原版和每个模组自己都符合这个规律才重编；文本表那种有含义的编号自然会原样保留。
fn binder_files(ctx: &mut Ctx, file: &str, what: &str, base: Option<&Binder>, mods: Vec<(String, Binder)>) -> R<Vec<BFile>> {
    let bf = base.map(|b| b.files.clone()).unwrap_or_default();
    let mf: Vec<Vec<BFile>> = mods.iter().map(|(_, m)| m.files.clone()).collect();
    let merged = keyed(
        ctx,
        file,
        what,
        bf.clone(),
        mods.into_iter().map(|(m, x)| (m, x.files)).collect(),
        |f: &BFile| f.name.clone(),
        |f: &BFile| f.data.as_slice(),
        |f: &mut BFile, d| f.set(d),
    )?;
    let mut files = place(merged, &bf, &mf, |f: &BFile| f.name.to_lowercase());
    let names = |fs: &[BFile]| fs.iter().map(|f| f.name.to_lowercase()).collect::<Vec<_>>();
    let ids = |fs: &[BFile]| fs.iter().map(|f| f.id).collect::<Vec<_>>();
    // 原版的分段优先，其次是先加载的模组
    let with_base = |m: &[BFile]| {
        let mut r = id_runs(m);
        r.extend(id_runs(&bf));
        r
    };
    let fits = std::iter::once(&bf).chain(mf.iter()).all(|m| by_runs(&names(m), &with_base(m)).as_deref() == Some(ids(m).as_slice()));
    if fits {
        let mut runs = HashMap::new();
        for m in mf.iter().rev() {
            runs.extend(id_runs(m));
        }
        runs.extend(id_runs(&bf));
        if let Some(new) = by_runs(&names(&files), &runs) {
            if new.iter().collect::<std::collections::HashSet<_>>().len() == new.len() {
                for (f, id) in files.iter_mut().zip(new) {
                    f.id = id;
                }
                if ids(&bf).windows(2).all(|w| w[0] < w[1]) {
                    files.sort_by_key(|f| f.id);
                }
            }
        }
    }
    Ok(files)
}

fn merge_binder(ctx: &mut Ctx, file: &str, what: &str, base: Option<&[u8]>, ch: &[&(String, Vec<u8>)]) -> R<Vec<u8>> {
    let b = match base {
        Some(b) if b.starts_with(b"BND4") => Some(Binder::open(b, None)?),
        _ => None,
    };
    let mut mods = vec![];
    for (m, v) in ch {
        mods.push((m.clone(), Binder::open(v, None)?));
    }
    let mut out = b.clone().unwrap_or_else(|| mods.last().unwrap().1.clone());
    out.files = binder_files(ctx, file, what, b.as_ref(), mods)?;
    Ok(out.seal().0)
}

/// BHF4 + BDF4 成对合并。base/vers 都是 (头, 数据)
pub fn merge_split(ctx: &mut Ctx, file: &str, base: Option<(&[u8], &[u8])>, vers: &[(String, (Vec<u8>, Vec<u8>))]) -> R<(Vec<u8>, Vec<u8>)> {
    let same = |a: &(Vec<u8>, Vec<u8>), b: (&[u8], &[u8])| a.0 == b.0 && a.1 == b.1;
    let ch: Vec<&(String, (Vec<u8>, Vec<u8>))> = vers.iter().filter(|(_, v)| base.map(|b| !same(v, b)).unwrap_or(true)).collect();
    if ch.is_empty() {
        let v = &vers.last().ok_or("没有输入")?.1;
        return Ok(base.map(|(a, b)| (a.to_vec(), b.to_vec())).unwrap_or_else(|| v.clone()));
    }
    let last = &ch.last().unwrap().1;
    if ch.iter().all(|(_, v)| v == last) {
        return Ok(last.clone());
    }
    let parsed = (|| -> R<_> {
        let b = match base {
            Some((h, d)) => Some(Binder::open(h, Some(d))?),
            None => None,
        };
        let mut mods = vec![];
        for (m, (h, d)) in &ch {
            mods.push((m.clone(), Binder::open(h, Some(d))?));
        }
        Ok((b, mods))
    })();
    let Ok((b, mods)) = parsed else {
        // 认不出来就整对按后者
        let won = ch.last().unwrap().0.clone();
        for (m, v) in &ch[..ch.len() - 1] {
            if v != last && *m != won {
                ctx.hits.push(Hit { lost: m.clone(), won: won.clone(), file: file.into(), what: String::new() });
            }
        }
        return Ok(last.clone());
    };
    let mut out = b.clone().unwrap_or_else(|| mods.last().unwrap().1.clone());
    out.files = binder_files(ctx, file, "", b.as_ref(), mods)?;
    let (h, d) = out.seal();
    Ok((h, d.unwrap_or_default()))
}

fn merge_tpf(ctx: &mut Ctx, file: &str, what: &str, base: Option<&[u8]>, ch: &[&(String, Vec<u8>)]) -> R<Vec<u8>> {
    let b = match base {
        Some(b) if Tpf::is(b) => Some(Tpf::open(b)?),
        _ => None,
    };
    let mut mods = vec![];
    for (m, v) in ch {
        mods.push((m.clone(), Tpf::open(v)?));
    }
    let mut out = b.clone().unwrap_or_else(|| mods.last().unwrap().1.clone());
    out.texs = keyed(
        ctx,
        file,
        what,
        b.map(|x| x.texs).unwrap_or_default(),
        mods.into_iter().map(|(m, x)| (m, x.texs)).collect(),
        |t: &Tex| t.name.clone(),
        |t: &Tex| t.data.as_slice(),
        |t: &mut Tex, d| t.data = d,
    )?;
    Ok(out.seal())
}

fn merge_fmg(ctx: &mut Ctx, file: &str, what: &str, base: Option<&[u8]>, ch: &[&(String, Vec<u8>)]) -> R<Vec<u8>> {
    let b = match base {
        Some(b) => Some(Fmg::open(b)?),
        None => None,
    };
    let mut mods = vec![];
    for (m, v) in ch {
        mods.push((m.clone(), Fmg::open(v)?));
    }
    let mut out = b.clone().unwrap_or_else(|| mods.last().unwrap().1.clone());
    let empty = BTreeMap::new();
    let be = b.as_ref().map(|x| &x.entries).unwrap_or(&empty);
    // 每个 id：谁改成了什么
    let mut edits: BTreeMap<i32, Vec<(String, Option<Vec<u16>>)>> = BTreeMap::new();
    for (m, f) in &mods {
        for (id, t) in &f.entries {
            if be.get(id) != Some(t) {
                edits.entry(*id).or_default().push((m.clone(), t.clone()));
            }
        }
    }
    for (id, es) in edits {
        let (won, last) = es.last().cloned().unwrap();
        for (m, t) in &es[..es.len() - 1] {
            if *t != last && *m != won {
                ctx.hits.push(Hit { lost: m.clone(), won: won.clone(), file: file.into(), what: format!("{what}#{id}") });
            }
        }
        out.entries.insert(id, last);
    }
    Ok(out.seal())
}

// ───────────────────────── 调试 ─────────────────────────

/// --regtest asset <游戏内路径>…：取原版文件，逐层解开再封回，比较字节
pub fn selftest(game_dir: &str, paths: &[String]) -> R<String> {
    let arc = crate::gamearc::open(game_dir)?;
    let oo = Oodle::load(game_dir)?;
    let mut s = String::new();
    fn walk(s: &mut String, d: &[u8], name: &str, oo: &Oodle, depth: usize) -> R<()> {
        let pad = "  ".repeat(depth);
        if is_dcx(d) {
            let raw = dcx_open(d, oo)?;
            let back = dcx_open(&dcx_seal(&raw, oo)?, oo)?;
            s.push_str(&format!("{pad}DCX {name} {} 字节，重压后{}\n", raw.len(), if back == raw { "一致" } else { "不一致！" }));
            return walk(s, &raw, name, oo, depth + 1);
        }
        if d.starts_with(b"BND4") {
            let b = Binder::open(d, None)?;
            let (h, _) = b.seal();
            s.push_str(&format!("{pad}BND4 {} 个文件，封回{}\n", b.files.len(), if h == d { "逐字节一致" } else { "有差异" }));
            if h != d {
                let at = h.iter().zip(d).position(|(a, b)| a != b).unwrap_or(h.len().min(d.len()));
                s.push_str(&format!("{pad}  首个差异 @0x{at:X}，长度 {} vs {}\n", h.len(), d.len()));
            }
            let mut shown = 0;
            for f in &b.files {
                if f.name.to_lowercase().ends_with(".fmg") {
                    let m = Fmg::open(&f.data)?;
                    let back = Fmg::open(&m.seal())?;
                    if back.entries != m.entries || shown < 1 {
                        s.push_str(&format!("{pad}  FMG {} 条，{}\n", m.entries.len(), if back.entries == m.entries { if m.seal() == f.data { "逐字节一致" } else { "内容一致" } } else { "内容不一致！" }));
                        shown += 1;
                    }
                } else if shown < 2 && (is_dcx(&f.data) || Tpf::is(&f.data)) {
                    walk(s, &f.data, &f.name, oo, depth + 1)?;
                    shown += 1;
                }
            }
            return Ok(());
        }
        if Tpf::is(d) {
            let t = Tpf::open(d)?;
            let h = t.seal();
            s.push_str(&format!("{pad}TPF {} 张贴图，封回{}\n", t.texs.len(), if h == d { "逐字节一致" } else { "有差异" }));
            if h != d {
                let at = h.iter().zip(d).position(|(a, b)| a != b).unwrap_or(h.len().min(d.len()));
                s.push_str(&format!("{pad}  首个差异 @0x{at:X}，长度 {} vs {}\n", h.len(), d.len()));
            }
        }
        Ok(())
    }
    for p in paths {
        let Some(d) = arc.read(p)? else {
            s.push_str(&format!("{p}：原版没有\n"));
            continue;
        };
        s.push_str(&format!("{p}：{} 字节\n", d.len()));
        if d.starts_with(b"BHF4") {
            let bdt_path = format!("{}bdt", p.trim_end_matches("bhd"));
            let bdt = arc.read(&bdt_path)?.ok_or("原版缺 bdt")?;
            let b = Binder::open(&d, Some(&bdt))?;
            let (h, dd) = b.seal();
            let dd = dd.unwrap();
            s.push_str(&format!("  BHF4 {} 个文件，头{}，数据{}\n", b.files.len(), if h == d { "一致" } else { "有差异" }, if dd == bdt { "一致" } else { "有差异" }));
            if let Some(f) = b.files.first() {
                walk(&mut s, &f.data, &f.name, oo, 2)?;
            }
            continue;
        }
        walk(&mut s, &d, p, oo, 1)?;
    }
    Ok(s)
}
