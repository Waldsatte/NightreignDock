//! 极简 INI 读写：保留注释和顺序，只改值。无缝联机的 nrsc_settings.ini 用。

use std::fs;
use std::path::Path;

#[derive(serde::Serialize, Clone, Debug)]
pub struct Entry {
    pub section: String,
    pub key: String,
    pub value: String,
    /// 紧挨在这一项上面的注释（去掉 ; 和 #）
    pub note: String,
}

pub struct Ini {
    lines: Vec<String>,
    crlf: bool,
}

impl Ini {
    pub fn load(p: &Path) -> Option<Ini> {
        let bytes = fs::read(p).ok()?;
        let text = String::from_utf8_lossy(bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes)).to_string();
        let crlf = text.contains("\r\n");
        Some(Ini { lines: text.lines().map(|l| l.to_string()).collect(), crlf })
    }

    pub fn save(&self, p: &Path) -> Result<(), String> {
        let nl = if self.crlf { "\r\n" } else { "\n" };
        fs::write(p, self.lines.join(nl) + nl).map_err(|e| e.to_string())
    }

    pub fn entries(&self) -> Vec<Entry> {
        let mut out = vec![];
        let mut sec = String::new();
        let mut note: Vec<String> = vec![];
        for l in &self.lines {
            let t = l.trim();
            if t.starts_with('[') && t.ends_with(']') {
                sec = t[1..t.len() - 1].trim().to_string();
                note.clear();
            } else if t.starts_with(';') || t.starts_with('#') {
                note.push(t.trim_start_matches([';', '#']).trim().to_string());
            } else if let Some((k, v)) = t.split_once('=') {
                out.push(Entry { section: sec.clone(), key: k.trim().to_string(), value: v.trim().to_string(), note: note.join(" ") });
                note.clear();
            } else if t.is_empty() {
                note.clear();
            }
        }
        out
    }

    pub fn get(&self, section: &str, key: &str) -> Option<String> {
        self.entries().into_iter().find(|e| e.section.eq_ignore_ascii_case(section) && e.key.eq_ignore_ascii_case(key)).map(|e| e.value)
    }

    /// 改值；没有这一项就加到对应小节末尾（没有小节就新建）
    pub fn set(&mut self, section: &str, key: &str, value: &str) {
        let mut sec = String::new();
        let mut sec_end: Option<usize> = None;
        for i in 0..self.lines.len() {
            let t = self.lines[i].trim().to_string();
            if t.starts_with('[') && t.ends_with(']') {
                sec = t[1..t.len() - 1].trim().to_string();
                continue;
            }
            if sec.eq_ignore_ascii_case(section) {
                if !t.is_empty() {
                    sec_end = Some(i);
                }
                if let Some((k, _)) = t.split_once('=') {
                    if k.trim().eq_ignore_ascii_case(key) && !t.starts_with(';') && !t.starts_with('#') {
                        let indent = &self.lines[i][..self.lines[i].len() - self.lines[i].trim_start().len()];
                        self.lines[i] = format!("{indent}{} = {value}", k.trim());
                        return;
                    }
                }
            }
        }
        let line = format!("{key} = {value}");
        match sec_end {
            Some(i) => self.lines.insert(i + 1, line),
            None => {
                if self.lines.last().is_some_and(|l| !l.trim().is_empty()) {
                    self.lines.push(String::new());
                }
                self.lines.push(format!("[{section}]"));
                self.lines.push(line);
            }
        }
    }
}
