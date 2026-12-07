//! Logika murni File Manager — FASE 8.
//!
//! Cermin persis `FileManagerActivity.kt` (bagian yang tidak menyentuh
//! View / Context / ContentResolver):
//! - [`zip_create`]: `zipFiles` + `addToZip` — buat ZIP dari daftar
//!   file/folder (rekursi, nama entri relatif, deflate).
//! - [`unzip`]: `unzipFile` — ekstrak ZIP dengan batas audit
//!   (total 100 MB, per file 50 MB, maks 1000 entri), anti Zip-Slip,
//!   nama unik (tidak pernah menimpa), folder parsial dihapus bila
//!   folder tujuan baru dibuat run ini.
//! - [`paste`]: `pasteClipboard` — tempel (salin/pindah) daftar file
//!   ke folder tujuan dengan nama unik, hitung yang berhasil.
//!
//! ZIP dibaca/ditulis langsung (local header + central directory +
//! EOCD) supaya tidak bergantung pada `java.util.zip`; inflate/
//! deflate lewat `flate2`, CRC-32 lewat tabel sendiri. Byte hasil
//! TIDAK dijamin identik dengan `ZipOutputStream` Java (level
//! kompresi/waktu bisa beda) — yang dijamin: ZIP valid + isi hasil
//! ekstrak identik.

use crate::file_store;
use flate2::read::DeflateDecoder;
use flate2::write::DeflateEncoder;
use flate2::Compression;
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};

// ---------- CRC-32 (IEEE, polinomial 0xEDB88320) ----------

const fn crc_table() -> [u32; 256] {
    let mut table = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        let mut c = i as u32;
        let mut k = 0;
        while k < 8 {
            c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
            k += 1;
        }
        table[i] = c;
        i += 1;
    }
    table
}

static CRC_TABLE: [u32; 256] = crc_table();

fn crc32(data: &[u8]) -> u32 {
    let mut c = 0xFFFF_FFFFu32;
    for &b in data {
        c = CRC_TABLE[((c ^ b as u32) & 0xFF) as usize] ^ (c >> 8);
    }
    c ^ 0xFFFF_FFFF
}

struct CrcWriter {
    crc: u32,
}

impl CrcWriter {
    fn new() -> Self {
        Self { crc: 0xFFFF_FFFF }
    }

    fn update(&mut self, data: &[u8]) {
        for &b in data {
            self.crc = CRC_TABLE[((self.crc ^ b as u32) & 0xFF) as usize] ^ (self.crc >> 8);
        }
    }

    fn sum(&self) -> u32 {
        self.crc ^ 0xFFFF_FFFF
    }
}

// ---------- Waktu DOS (dari SystemTime) ----------

/// Ubah UNIX detik -> (tanggal DOS, waktu DOS). Algoritma civil-date
/// (Howard Hinnant); di luar rentang 1980..2107 dijepit.
fn dos_datetime(secs: u64) -> (u16, u16) {
    let days = (secs / 86_400) as i64;
    let tod = (secs % 86_400) as u32;
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u16;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u16;
    let y = if m <= 2 { y + 1 } else { y };
    let year = y.clamp(1980, 2107) as u16;
    let dos_date = ((year - 1980) << 9) | (m << 5) | d;
    let dos_time = (((tod / 3600) << 11 | ((tod % 3600) / 60) << 5 | (tod % 60) / 2) & 0xFFFF) as u16;
    (dos_date, dos_time)
}

fn file_dos_datetime(path: &Path) -> (u16, u16) {
    let secs = std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    dos_datetime(secs)
}

// ---------- util ----------

fn read_u16(b: &[u8], off: usize) -> u16 {
    u16::from_le_bytes([b[off], b[off + 1]])
}

fn read_u32(b: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]])
}

/// Normalisasi leksikal path relatif (buang `.`, selesaikan `..`
/// tanpa keluar dari akar); `None` bila `..` keluar dari akar.
/// Backslash TIDAK diterjemahkan: di Android itu karakter nama
/// file biasa (persis `java.io.File`), bukan pemisah.
fn normalize_rel(name: &str) -> Option<String> {
    let mut parts: Vec<&str> = Vec::new();
    for comp in name.split('/') {
        match comp {
            "" | "." => {}
            ".." => {
                if parts.pop().is_none() {
                    return None;
                }
            }
            c => parts.push(c),
        }
    }
    Some(parts.join("/"))
}

/// `true` bila ada komponen path yang symlink (anti Zip-Slip lanjutan).
fn has_symlink_component(path: &Path) -> bool {
    let mut cur = PathBuf::new();
    for comp in path.components() {
        if let Component::Normal(c) = comp {
            cur.push(c);
            if let Ok(m) = std::fs::symlink_metadata(&cur) {
                if m.file_type().is_symlink() {
                    return true;
                }
            }
        } else if let Component::RootDir = comp {
            cur.push("/");
        }
    }
    false
}

fn copy_recursive(src: &Path, dest: &Path) -> std::io::Result<()> {
    // Cermin file_store::copy_dir_recursive (symlink tidak diikuti
    // sebagai direktori).
    std::fs::create_dir_all(dest)?;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let src_path = entry.path();
        let dest_path = dest.join(entry.file_name());
        let sm = std::fs::symlink_metadata(&src_path)?;
        if sm.is_dir() {
            copy_recursive(&src_path, &dest_path)?;
        } else if sm.file_type().is_symlink() {
            match std::fs::metadata(&src_path) {
                Ok(m) if m.is_dir() => {
                    std::fs::create_dir_all(&dest_path)?;
                }
                _ => {
                    std::fs::copy(&src_path, &dest_path)?;
                }
            }
        } else {
            std::fs::copy(&src_path, &dest_path)?;
        }
    }
    Ok(())
}

// ---------- ZIP: tulis ----------

struct CentralEntry {
    name: String,
    method: u16,
    dos_time: u16,
    dos_date: u16,
    crc: u32,
    comp_size: u32,
    uncomp_size: u32,
    local_offset: u32,
}

fn zip_write_entry<W: Write>(
    out: &mut W,
    path: &Path,
    entry_name: &str,
    central: &mut Vec<CentralEntry>,
    local_offset: &mut u64,
) -> Result<(), String> {
    let (dos_date, dos_time) = file_dos_datetime(path);
    let mut src = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut crc = CrcWriter::new();
    let mut encoder = DeflateEncoder::new(Vec::new(), Compression::default());
    let mut buf = [0u8; 8192];
    let mut uncomp: u64 = 0;
    loop {
        let n = src.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        crc.update(&buf[..n]);
        encoder.write_all(&buf[..n]).map_err(|e| e.to_string())?;
        uncomp += n as u64;
    }
    let comp = encoder.finish().map_err(|e| e.to_string())?;
    let comp_size = comp.len() as u64;
    if uncomp > u32::MAX as u64 || comp_size > u32::MAX as u64 {
        return Err(format!("file terlalu besar untuk ZIP: {}", entry_name));
    }
    let name_bytes = entry_name.as_bytes();
    // Local header + data descriptor (bit 3) — seperti ZipOutputStream
    // Java bila ukuran/CRC belum diketahui di muka.
    let mut head = Vec::with_capacity(30 + name_bytes.len());
    head.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
    head.extend_from_slice(&20u16.to_le_bytes()); // versi
    head.extend_from_slice(&0x0008u16.to_le_bytes()); // flag: bit 3
    head.extend_from_slice(&8u16.to_le_bytes()); // method: deflate
    head.extend_from_slice(&dos_time.to_le_bytes());
    head.extend_from_slice(&dos_date.to_le_bytes());
    head.extend_from_slice(&0u32.to_le_bytes()); // crc (di descriptor)
    head.extend_from_slice(&0u32.to_le_bytes()); // comp (di descriptor)
    head.extend_from_slice(&0u32.to_le_bytes()); // uncomp (di descriptor)
    head.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
    head.extend_from_slice(&0u16.to_le_bytes()); // extra
    head.extend_from_slice(name_bytes);
    out.write_all(&head).map_err(|e| e.to_string())?;
    out.write_all(&comp).map_err(|e| e.to_string())?;
    let mut desc = Vec::with_capacity(16);
    desc.extend_from_slice(&0x0807_4b50u32.to_le_bytes());
    desc.extend_from_slice(&crc.sum().to_le_bytes());
    desc.extend_from_slice(&(comp_size as u32).to_le_bytes());
    desc.extend_from_slice(&(uncomp as u32).to_le_bytes());
    out.write_all(&desc).map_err(|e| e.to_string())?;
    central.push(CentralEntry {
        name: entry_name.to_string(),
        method: 8,
        dos_time,
        dos_date,
        crc: crc.sum(),
        comp_size: comp_size as u32,
        uncomp_size: uncomp as u32,
        local_offset: *local_offset as u32,
    });
    *local_offset += (head.len() + comp.len() + desc.len()) as u64;
    Ok(())
}

fn zip_add_recursive<W: Write>(
    out: &mut W,
    path: &Path,
    entry_name: &str,
    central: &mut Vec<CentralEntry>,
    local_offset: &mut u64,
) -> Result<(), String> {
    // Cermin addToZip Kotlin: direktori tidak dapat entri sendiri,
    // hanya anak-anaknya (rekursif).
    let md = std::fs::symlink_metadata(path).map_err(|e| e.to_string())?;
    if md.is_dir() {
        let mut names: Vec<_> = std::fs::read_dir(path)
            .map_err(|e| e.to_string())?
            .filter_map(|e| e.ok())
            .collect();
        names.sort_by_key(|e| e.file_name());
        for entry in names {
            let child_name = format!("{}/{}", entry_name, entry.file_name().to_string_lossy());
            zip_add_recursive(out, &entry.path(), &child_name, central, local_offset)?;
        }
        Ok(())
    } else {
        zip_write_entry(out, path, entry_name, central, local_offset)
    }
}

/// Buat ZIP — cermin `zipFiles` + `addToZip` Kotlin.
/// `files_json`: array JSON path absolut. `dest_path`: tujuan (nama
/// unik sudah dihitung pemanggil via FileStore.uniqueFile).
/// Ok = nama file tujuan; Err = pesan (pemanggil Toast).
pub fn zip_create(files_json: &str, dest_path: &str) -> Result<String, String> {
    let files: Vec<String> =
        serde_json::from_str(files_json).map_err(|_| "daftar file ZIP rusak".to_string())?;
    let dest = Path::new(dest_path);
    let mut out = std::fs::File::create(dest).map_err(|e| e.to_string())?;
    let mut central: Vec<CentralEntry> = Vec::new();
    let mut offset: u64 = 0;
    for f in &files {
        let p = Path::new(f);
        let name = p
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| f.clone());
        zip_add_recursive(&mut out, p, &name, &mut central, &mut offset)?;
    }
    let cd_start = offset;
    let mut cd_size: u64 = 0;
    for e in &central {
        let name_bytes = e.name.as_bytes();
        let mut c = Vec::with_capacity(46 + name_bytes.len());
        c.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        c.extend_from_slice(&20u16.to_le_bytes()); // versi pembuat
        c.extend_from_slice(&20u16.to_le_bytes()); // versi butuh
        c.extend_from_slice(&0x0008u16.to_le_bytes()); // flag bit 3
        c.extend_from_slice(&e.method.to_le_bytes());
        c.extend_from_slice(&e.dos_time.to_le_bytes());
        c.extend_from_slice(&e.dos_date.to_le_bytes());
        c.extend_from_slice(&e.crc.to_le_bytes());
        c.extend_from_slice(&e.comp_size.to_le_bytes());
        c.extend_from_slice(&e.uncomp_size.to_le_bytes());
        c.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        c.extend_from_slice(&0u16.to_le_bytes()); // extra
        c.extend_from_slice(&0u16.to_le_bytes()); // komentar
        c.extend_from_slice(&0u16.to_le_bytes()); // disk
        c.extend_from_slice(&0u16.to_le_bytes()); // atribut internal
        c.extend_from_slice(&0u32.to_le_bytes()); // atribut eksternal
        c.extend_from_slice(&e.local_offset.to_le_bytes());
        c.extend_from_slice(name_bytes);
        cd_size += c.len() as u64;
        out.write_all(&c).map_err(|e| e.to_string())?;
    }
    let mut eocd = Vec::with_capacity(22);
    eocd.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    eocd.extend_from_slice(&0u16.to_le_bytes());
    eocd.extend_from_slice(&0u16.to_le_bytes());
    eocd.extend_from_slice(&(central.len() as u16).to_le_bytes());
    eocd.extend_from_slice(&(central.len() as u16).to_le_bytes());
    eocd.extend_from_slice(&(cd_size as u32).to_le_bytes());
    eocd.extend_from_slice(&(cd_start as u32).to_le_bytes());
    eocd.extend_from_slice(&0u16.to_le_bytes());
    out.write_all(&eocd).map_err(|e| e.to_string())?;
    Ok(dest
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default())
}

// ---------- ZIP: baca ----------

struct ZipEntry {
    name: String,
    method: u16,
    comp_size: u32,
    uncomp_size: u32,
    local_offset: u32,
    crc: u32,
}

fn parse_central(data: &[u8]) -> Result<Vec<ZipEntry>, String> {
    // Cari EOCD dari akhir (komentar maks 64 KB).
    let scan_start = data.len().saturating_sub(65_557);
    let mut eocd: Option<usize> = None;
    for i in (scan_start..data.len().saturating_sub(21)).rev() {
        if data[i..].starts_with(&0x0605_4b50u32.to_le_bytes()) {
            eocd = Some(i);
            break;
        }
    }
    let Some(e) = eocd else {
        return Err("bukan file ZIP atau rusak".to_string());
    };
    let total = read_u16(data, e + 10) as usize;
    let cd_size = read_u32(data, e + 12) as usize;
    let cd_off = read_u32(data, e + 16) as usize;
    if cd_off.checked_add(cd_size).map(|x| x > data.len()).unwrap_or(true) {
        return Err("central directory ZIP rusak".to_string());
    }
    let mut out = Vec::with_capacity(total);
    let mut off = cd_off;
    for _ in 0..total {
        if off + 46 > data.len() || read_u32(data, off) != 0x0201_4b50 {
            return Err("central directory ZIP rusak".to_string());
        }
        let method = read_u16(data, off + 10);
        let crc = read_u32(data, off + 16);
        let comp_size = read_u32(data, off + 20);
        let uncomp_size = read_u32(data, off + 24);
        let name_len = read_u16(data, off + 28) as usize;
        let extra_len = read_u16(data, off + 30) as usize;
        let comment_len = read_u16(data, off + 32) as usize;
        let local_offset = read_u32(data, off + 42);
        let name_start = off + 46;
        if name_start.checked_add(name_len).map(|x| x > data.len()).unwrap_or(true) {
            return Err("central directory ZIP rusak".to_string());
        }
        let name = String::from_utf8_lossy(&data[name_start..name_start + name_len]).into_owned();
        out.push(ZipEntry {
            name,
            method,
            comp_size,
            uncomp_size,
            local_offset,
            crc,
        });
        off = name_start + name_len + extra_len + comment_len;
    }
    Ok(out)
}

/// Ekstrak ZIP — cermin `unzipFile` Kotlin.
/// Batas audit (persis Kotlin): total 100 MB, per file 50 MB, maks
/// 1000 entri. File yang sudah ada TIDAK PERNAH ditimpa (nama unik).
/// Gagal di tengah jalan = folder parsial dihapus bila folder tujuan
/// baru dibuat run ini (`dest_existed=false`).
/// Ok = jumlah entri ditulis; Err = pesan (pemanggil Toast).
pub fn unzip(zip_path: &str, dest_dir: &str, dest_existed: bool) -> Result<i64, String> {
    const TOTAL_MAX: u64 = 100 * 1024 * 1024;
    const PER_FILE_MAX: u64 = 50 * 1024 * 1024;
    const MAX_ENTRIES: usize = 1000;
    let dest = Path::new(dest_dir);
    let run = || -> Result<i64, String> {
        std::fs::create_dir_all(dest).map_err(|e| e.to_string())?;
        let dest_canon = dest.canonicalize().map_err(|e| e.to_string())?;
        let data = std::fs::read(zip_path).map_err(|e| e.to_string())?;
        let entries = parse_central(&data)?;
        if entries.len() > MAX_ENTRIES {
            return Err(format!("terlalu banyak entri zip (maks {})", MAX_ENTRIES));
        }
        let mut total: u64 = 0;
        let mut total_actual: u64 = 0;
        let mut written: i64 = 0;
        for entry in &entries {
            if (entry.uncomp_size as u64) > PER_FILE_MAX {
                return Err(
                    "ukuran ekstrak melebihi batas (maks 100 MB total, 50 MB per file)"
                        .to_string(),
                );
            }
            total += entry.uncomp_size as u64;
            if total > TOTAL_MAX {
                return Err(
                    "ukuran ekstrak melebihi batas (maks 100 MB total, 50 MB per file)"
                        .to_string(),
                );
            }
            let is_dir = entry.name.ends_with('/');
            // Nama absolut ("/x") — Kotlin: File(dest, "/x") jadi
            // path absolut di luar tujuan -> ditolak; lewati juga.
            if entry.name.starts_with('/') || entry.name.starts_with('\\') {
                continue;
            }
            let Some(rel) = normalize_rel(entry.name.trim_end_matches('/')) else {
                continue; // `..` keluar dari tujuan -> lewati (seperti Kotlin: continue)
            };
            if rel.is_empty() {
                continue;
            }
            let out_path = dest_canon.join(&rel);
            // Anti Zip-Slip (v0.1.75, audit #12): hasil normalisasi
            // HARUS di bawah folder tujuan; entri direktori yang SAMA
            // dengan folder tujuan dibolehkan.
            let out_str = out_path.to_string_lossy().into_owned();
            let dest_str = dest_canon.to_string_lossy().into_owned();
            let inside = out_str.starts_with(&format!("{}{}", dest_str, std::path::MAIN_SEPARATOR))
                || (is_dir && out_str == dest_str);
            if !inside {
                continue;
            }
            if has_symlink_component(&out_path) {
                continue; // komponen symlink -> jangan ikuti (lebih ketat dari Kotlin)
            }
            if is_dir {
                std::fs::create_dir_all(&out_path).map_err(|e| e.to_string())?;
                written += 1;
                continue;
            }
            if let Some(parent) = out_path.parent() {
                std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            // Nama bentrok -> nama unik, jangan timpa (persis Kotlin).
            let mut final_path = out_path.clone();
            if final_path.exists() {
                let parent = final_path.parent().unwrap_or(&dest_canon).to_path_buf();
                let name = final_path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                final_path = file_store::unique_file(&parent, &name)
                    .map_err(|e| e)?;
            }
            // Baca data dari local header.
            let lo = entry.local_offset as usize;
            if lo + 30 > data.len() || read_u32(&data, lo) != 0x0403_4b50 {
                return Err("local header ZIP rusak".to_string());
            }
            let name_len = read_u16(&data, lo + 26) as usize;
            let extra_len = read_u16(&data, lo + 28) as usize;
            let data_start = lo + 30 + name_len + extra_len;
            let data_end = data_start.checked_add(entry.comp_size as usize).ok_or_else(|| "ukuran entri ZIP rusak".to_string())?;
            if data_end > data.len() {
                return Err("data entri ZIP terpotong".to_string());
            }
            let raw = &data[data_start..data_end];
            let decoded: Vec<u8> = match entry.method {
                0 => raw.to_vec(),
                8 => {
                    // Batasi hasil inflate (zip-bomb dengan header
                    // bohong: pre-check ukuran deklarasi saja tidak
                    // cukup — Kotlin menegakkan batas sambil streaming).
                    let mut dec = DeflateDecoder::new(raw);
                    let mut buf = Vec::new();
                    dec.by_ref()
                        .take(PER_FILE_MAX + 1)
                        .read_to_end(&mut buf)
                        .map_err(|e| e.to_string())?;
                    if buf.len() as u64 > PER_FILE_MAX {
                        return Err(
                            "ukuran ekstrak melebihi batas (maks 100 MB total, 50 MB per file)"
                                .to_string(),
                        );
                    }
                    buf
                }
                m => return Err(format!("metode kompresi ZIP tidak didukung: {}", m)),
            };
            if decoded.len() as u64 > PER_FILE_MAX {
                return Err(
                    "ukuran ekstrak melebihi batas (maks 100 MB total, 50 MB per file)"
                        .to_string(),
                );
            }
            // Total AKTUAL (bukan hanya deklarasi) juga dibatasi.
            total_actual += decoded.len() as u64;
            if total_actual > TOTAL_MAX {
                return Err(
                    "ukuran ekstrak melebihi batas (maks 100 MB total, 50 MB per file)"
                        .to_string(),
                );
            }
            if decoded.len() as u64 != entry.uncomp_size as u64 {
                return Err(format!("ukuran hasil ekstrak tidak cocok: {}", entry.name));
            }
            if crc32(&decoded) != entry.crc {
                return Err(format!("CRC ZIP tidak cocok: {}", entry.name));
            }
            std::fs::write(&final_path, &decoded).map_err(|e| e.to_string())?;
            written += 1;
        }
        Ok(written)
    };
    match run() {
        Ok(n) => Ok(n),
        Err(e) => {
            if !dest_existed {
                let _ = std::fs::remove_dir_all(dest);
            }
            Err(e)
        }
    }
}

// ---------- Tempel ----------

/// Tempel (salin/pindah) — cermin `pasteClipboard` Kotlin.
/// `items_json`: array JSON path absolut; `cut=true` -> pindah
/// (rename), kalau tidak salin (folder rekursif). Nama tujuan unik.
/// Kembalikan jumlah item yang berhasil.
pub fn paste(items_json: &str, dest_dir: &str, cut: bool) -> i64 {
    let Ok(items): Result<Vec<String>, _> = serde_json::from_str(items_json) else {
        return 0;
    };
    let dest = Path::new(dest_dir);
    let mut ok: i64 = 0;
    for item in &items {
        let src = Path::new(item);
        if !src.exists() {
            continue;
        }
        let name = match src.file_name() {
            Some(n) => n.to_string_lossy().into_owned(),
            None => continue,
        };
        let target = match file_store::unique_file(dest, &name) {
            Ok(p) => p,
            Err(_) => continue,
        };
        let done = if cut {
            std::fs::rename(src, &target).is_ok()
        } else {
            match std::fs::symlink_metadata(src) {
                Ok(m) if m.is_dir() => copy_recursive(src, &target).is_ok(),
                Ok(_) => std::fs::copy(src, &target).is_ok(),
                Err(_) => false,
            }
        };
        if done {
            ok += 1;
        }
    }
    ok
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("senzspace-fm8-{}-{}", tag, std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn crc32_vektor_baku() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        assert_eq!(crc32(b""), 0);
    }

    #[test]
    fn dos_datetime_2026() {
        // 2026-12-07 19:00:00 UTC -> tahun 2026, bulan 12, tgl 7.
        let (date, time) = dos_datetime(1_796_670_000);
        assert_eq!((date >> 9) & 0x7F, 2026 - 1980);
        assert_eq!((date >> 5) & 0xF, 12);
        assert_eq!(date & 0x1F, 7);
        assert_eq!((time >> 11) & 0x1F, 19);
    }

    #[test]
    fn zip_roundtrip_dan_unzip() {
        let d = tmp_dir("roundtrip");
        let a = d.join("a.txt");
        std::fs::write(&a, b"halo dunia").unwrap();
        let sub = d.join("sub");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::write(sub.join("b.md"), b"# judul\nisi").unwrap();
        let dest = d.join("arsip.zip");
        let files = serde_json::to_string(&vec![
            a.to_string_lossy().into_owned(),
            sub.to_string_lossy().into_owned(),
        ])
        .unwrap();
        let name = zip_create(&files, &dest.to_string_lossy()).unwrap();
        assert_eq!(name, "arsip.zip");
        let out = d.join("keluar");
        let n = unzip(&dest.to_string_lossy(), &out.to_string_lossy(), false).unwrap();
        assert_eq!(n, 2);
        assert_eq!(std::fs::read_to_string(out.join("a.txt")).unwrap(), "halo dunia");
        assert_eq!(
            std::fs::read_to_string(out.join("sub").join("b.md")).unwrap(),
            "# judul\nisi"
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn unzip_tolak_zip_slip_dan_batas() {
        let d = tmp_dir("slip");
        // ZIP buatan tangan: satu entri traversal + satu entri normal.
        let mut raw: Vec<u8> = Vec::new();
        let mut central: Vec<u8> = Vec::new();
        let add = |raw: &mut Vec<u8>, central: &mut Vec<u8>, name: &str, content: &[u8]| {
            let off = raw.len() as u32;
            let crc = crc32(content);
            let mut h = Vec::new();
            h.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
            h.extend_from_slice(&20u16.to_le_bytes());
            h.extend_from_slice(&0u16.to_le_bytes());
            h.extend_from_slice(&0u16.to_le_bytes()); // stored
            h.extend_from_slice(&0u16.to_le_bytes());
            h.extend_from_slice(&0x21u16.to_le_bytes());
            h.extend_from_slice(&crc.to_le_bytes());
            h.extend_from_slice(&(content.len() as u32).to_le_bytes());
            h.extend_from_slice(&(content.len() as u32).to_le_bytes());
            h.extend_from_slice(&(name.len() as u16).to_le_bytes());
            h.extend_from_slice(&0u16.to_le_bytes());
            h.extend_from_slice(name.as_bytes());
            raw.extend_from_slice(&h);
            raw.extend_from_slice(content);
            let mut c = Vec::new();
            c.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
            c.extend_from_slice(&20u16.to_le_bytes());
            c.extend_from_slice(&20u16.to_le_bytes());
            c.extend_from_slice(&0u16.to_le_bytes());
            c.extend_from_slice(&0u16.to_le_bytes());
            c.extend_from_slice(&0u16.to_le_bytes());
            c.extend_from_slice(&0x21u16.to_le_bytes());
            c.extend_from_slice(&crc.to_le_bytes());
            c.extend_from_slice(&(content.len() as u32).to_le_bytes());
            c.extend_from_slice(&(content.len() as u32).to_le_bytes());
            c.extend_from_slice(&(name.len() as u16).to_le_bytes());
            c.extend_from_slice(&0u16.to_le_bytes());
            c.extend_from_slice(&0u16.to_le_bytes());
            c.extend_from_slice(&0u16.to_le_bytes());
            c.extend_from_slice(&0u16.to_le_bytes());
            c.extend_from_slice(&0u32.to_le_bytes());
            c.extend_from_slice(&off.to_le_bytes());
            c.extend_from_slice(name.as_bytes());
            central.extend_from_slice(&c);
        };
        add(&mut raw, &mut central, "../jahat.txt", b"jahat");
        add(&mut raw, &mut central, "baik.txt", b"baik");
        let cd_start = raw.len() as u32;
        raw.extend_from_slice(&central);
        raw.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
        raw.extend_from_slice(&0u16.to_le_bytes());
        raw.extend_from_slice(&0u16.to_le_bytes());
        raw.extend_from_slice(&2u16.to_le_bytes());
        raw.extend_from_slice(&2u16.to_le_bytes());
        raw.extend_from_slice(&(central.len() as u32).to_le_bytes());
        raw.extend_from_slice(&cd_start.to_le_bytes());
        raw.extend_from_slice(&0u16.to_le_bytes());
        let zip = d.join("jahat.zip");
        std::fs::write(&zip, &raw).unwrap();
        let out = d.join("keluar");
        let n = unzip(&zip.to_string_lossy(), &out.to_string_lossy(), false).unwrap();
        assert_eq!(n, 1); // hanya baik.txt; traversal dilewati
        assert!(!d.join("jahat.txt").exists());
        assert!(!out.join("..").join("jahat.txt").exists());
        assert_eq!(std::fs::read_to_string(out.join("baik.txt")).unwrap(), "baik");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn paste_salin_dan_pindah() {
        let d = tmp_dir("paste");
        let src = d.join("src");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(src.join("x.txt"), b"x").unwrap();
        let dest = d.join("dest");
        std::fs::create_dir_all(&dest).unwrap();
        let items = serde_json::to_string(&vec![src.join("x.txt").to_string_lossy().into_owned()]).unwrap();
        assert_eq!(paste(&items, &dest.to_string_lossy(), false), 1);
        assert!(dest.join("x.txt").exists());
        assert!(src.join("x.txt").exists()); // salin: sumber tetap
        assert_eq!(paste(&items, &dest.to_string_lossy(), true), 1);
        assert!(!src.join("x.txt").exists()); // pindah: sumber hilang
        assert!(dest.join("x (1).txt").exists()); // nama unik
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn normalize_rel_tolak_keluar() {
        assert_eq!(normalize_rel("a/b.txt"), Some("a/b.txt".to_string()));
        assert_eq!(normalize_rel("a/../b.txt"), Some("b.txt".to_string()));
        assert_eq!(normalize_rel("../x.txt"), None);
        assert_eq!(normalize_rel("a/../../x"), None);
    }
}
