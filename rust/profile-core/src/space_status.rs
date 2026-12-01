//! Status per Space yang dibaca lintas proses — cermin persis SpaceStatus.kt.
//!
//! File di filesDir internal (sama untuk semua proses app, UID sama):
//! - `space_<suffix>.txt`: "1" = login, "0" = belum.
//! - `space_<suffix>_limit.txt`: ada = akun Claude Space ini kena limit
//!   5 jam; isinya jam reset ("10:30 PM") atau "LIMIT" bila jam tidak
//!   ketemu di teks halaman.
//!
//! Semua fungsi menelan error I/O diam-diam seperti Kotlin (baca gagal
//! -> false / null; tulis/hapus gagal -> abaikan). `files_dir` diterima
//! sebagai path dari Kotlin (`ctx.filesDir.absolutePath`).

use std::path::Path;

/// "1" = login (isi file di-trim dulu); gagal baca -> false.
pub fn read_login(files_dir: &Path, suffix: &str) -> bool {
    let path = files_dir.join(format!("space_{}.txt", suffix));
    match std::fs::read_to_string(path) {
        Ok(content) => content.trim() == "1",
        Err(_) => false,
    }
}

/// Jam reset limit ("10:30 PM") / "LIMIT" / `None` (tidak kena limit).
/// File kosong (setelah trim) -> "LIMIT" (seperti `ifEmpty { "LIMIT" }`).
pub fn read_limit(files_dir: &Path, suffix: &str) -> Option<String> {
    let path = files_dir.join(format!("space_{}_limit.txt", suffix));
    match std::fs::read_to_string(path) {
        Ok(content) => {
            let trimmed = content.trim();
            if trimmed.is_empty() {
                Some("LIMIT".to_string())
            } else {
                Some(trimmed.to_string())
            }
        }
        Err(_) => None,
    }
}

/// Tulis file limit. `reset` kosong -> tulis "LIMIT" (seperti Kotlin:
/// `reset.ifEmpty { "LIMIT" }`); nilai TIDAK di-trim saat tulis.
pub fn write_limit(files_dir: &Path, suffix: &str, reset: &str) {
    let value = if reset.is_empty() { "LIMIT" } else { reset };
    let path = files_dir.join(format!("space_{}_limit.txt", suffix));
    let _ = std::fs::write(path, value.as_bytes());
}

/// Hapus file limit (gagal -> abaikan).
pub fn clear_limit(files_dir: &Path, suffix: &str) {
    let path = files_dir.join(format!("space_{}_limit.txt", suffix));
    let _ = std::fs::remove_file(path);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static COUNTER: AtomicUsize = AtomicUsize::new(0);

    fn temp_dir() -> std::path::PathBuf {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!(
            "senzspace-status-test-{}-{}",
            std::process::id(),
            n
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn login_satu_true_lainnya_false() {
        let dir = temp_dir();
        assert!(!read_login(&dir, "space1"), "belum ada file -> false");
        std::fs::write(dir.join("space_space1.txt"), "1").unwrap();
        assert!(read_login(&dir, "space1"));
        std::fs::write(dir.join("space_space1.txt"), " 1 \n").unwrap();
        assert!(read_login(&dir, "space1"), "isi di-trim seperti Kotlin");
        std::fs::write(dir.join("space_space1.txt"), "0").unwrap();
        assert!(!read_login(&dir, "space1"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn limit_baca_tulis_hapus() {
        let dir = temp_dir();
        assert_eq!(read_limit(&dir, "space2"), None);
        write_limit(&dir, "space2", "10:30 PM");
        assert_eq!(read_limit(&dir, "space2").as_deref(), Some("10:30 PM"));
        // Tulis kosong -> "LIMIT".
        write_limit(&dir, "space2", "");
        assert_eq!(read_limit(&dir, "space2").as_deref(), Some("LIMIT"));
        // File kosong (spasi saja) -> "LIMIT" saat baca.
        std::fs::write(dir.join("space_space2_limit.txt"), "   ").unwrap();
        assert_eq!(read_limit(&dir, "space2").as_deref(), Some("LIMIT"));
        clear_limit(&dir, "space2");
        assert_eq!(read_limit(&dir, "space2"), None);
        // Hapus file yang tidak ada = diam, tidak panic.
        clear_limit(&dir, "space2");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn limit_nilai_tidak_di_trim_saat_tulis() {
        let dir = temp_dir();
        write_limit(&dir, "aistudio", "  9:00 AM  ");
        // Baca men-trim, jadi hasilnya tanpa spasi — sama seperti Kotlin.
        assert_eq!(read_limit(&dir, "aistudio").as_deref(), Some("9:00 AM"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
