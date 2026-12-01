//! State machine layar kunci PIN (fase 6 rewrite Rust).
//!
//! Cermin persis `LockActivity.kt` (mode verify / setup / change,
//! keypad 4 digit, titik-titik, teks langkah, hitung mundur lockout,
//! biometrik). Verifikasi hash + pencatatan gagal TETAP di
//! `LockStore` / `lock.rs` (fase 1 — skema hash SHA-256
//! `"$salt:$pin"` TIDAK BERUBAH); modul ini hanya menghitung
//! transisi state + teks yang tampil, dari nilai yang dilempar
//! Kotlin. Tanpa sentuh Android.

use crate::lock::MAX_ATTEMPTS;

/// Mode layar kunci (string persis `LockActivity.EXTRA_MODE`).
pub const MODE_VERIFY: &str = "verify";
pub const MODE_SETUP: &str = "setup";
pub const MODE_CHANGE: &str = "change";

/// Judul + subjudul langkah (`updateStepText`).
/// Balik `"judul\nsubjudul"`.
pub fn step_text(mode: &str, step: i32) -> String {
    let (title, sub) = match mode {
        MODE_VERIFY => ("Masukkan PIN", "Kunci app aktif — buka dengan PIN kamu"),
        MODE_SETUP => {
            if step == 0 {
                ("Buat PIN", "PIN 4 angka untuk mengunci SenzSpace")
            } else {
                ("Ulangi PIN", "Masukkan lagi PIN yang sama")
            }
        }
        MODE_CHANGE => {
            if step == 0 {
                ("PIN lama", "Masukkan PIN kamu yang sekarang")
            } else if step == 1 {
                ("PIN baru", "Buat PIN 4 angka yang baru")
            } else {
                ("Ulangi PIN baru", "Masukkan lagi PIN yang baru")
            }
        }
        _ => ("Masukkan PIN", "Kunci app aktif — buka dengan PIN kamu"),
    };
    format!("{}\n{}", title, sub)
}

/// Titik-titik PIN: `●` per digit masuk, `○` sisanya, dipisah 2 spasi.
/// Persis `LockActivity.renderDots`.
pub fn dots_text(entered_len: usize) -> String {
    (0..4)
        .map(|i| if i < entered_len { "●" } else { "○" })
        .collect::<Vec<_>>()
        .join("  ")
}

/// Satu ketukan keypad. `key`: digit "0".."9", "⌫" (hapus), "" (kosong).
/// Balik `(entered_baru, selesai)` — selesai = panjang 4 sesudah ketuk
/// (Kotlin lalu memanggil `onPinComplete` sesudah jeda 150 ms).
pub fn keypad_step(entered: &str, key: &str) -> (String, bool) {
    match key {
        "" => (entered.to_string(), false),
        "⌫" => {
            let mut chars: Vec<char> = entered.chars().collect();
            chars.pop();
            (chars.into_iter().collect(), false)
        }
        _ => {
            if entered.chars().count() < 4 {
                let next = format!("{}{}", entered, key);
                let done = next.chars().count() == 4;
                (next, done)
            } else {
                (entered.to_string(), false)
            }
        }
    }
}

/// Hasil `onPinComplete` — satu keputusan untuk seluruh pohon mode.
///
/// Masukan: `mode`, `step`, `entered`, `first_pin` (PIN pertama di
/// setup/change), `verify_ok` (hasil `LockStore.verifyPin`),
/// `fail_n` (nilai kembalian `LockStore.recordFailure` — hanya bermakna
/// bila `verify_ok` false), `fail_lockout` (apakah percobaan ini
/// memicu lockout).
///
/// Balik `"aksi|step_berikut|error|toast"`:
/// - aksi "unlock" = PIN benar, tutup layar (verify).
/// - aksi "unlock_setup" = PIN baru tersimpan, toast "PIN dibuat — kunci app aktif".
/// - aksi "unlock_change" = PIN diganti, toast "PIN diganti".
/// - aksi "advance" = lanjut ke step berikut (setup/change).
/// - aksi "wrong" = PIN salah, error "PIN salah — sisa N× coba".
/// - aksi "wrong_lockout" = 5x salah, error "5× salah — jeda 30 detik".
/// - aksi "wrong_old" = PIN lama salah (change step 0).
/// - aksi "mismatch_setup" / "mismatch_change" = PIN ulangan beda.
/// - aksi "locked_out" = layar sedang lockout (masukan diabaikan).
/// - error/toast kosong bila tidak ada.
pub fn pin_complete(
    mode: &str,
    step: i32,
    entered: &str,
    first_pin: &str,
    verify_ok: bool,
    fail_n: i32,
    fail_lockout: bool,
) -> String {
    match mode {
        MODE_VERIFY => {
            if verify_ok {
                "unlock|0||".to_string()
            } else if fail_lockout {
                "wrong_lockout|0|5× salah — jeda 30 detik|".to_string()
            } else {
                format!("wrong|0|PIN salah — sisa {}× coba|", MAX_ATTEMPTS - fail_n)
            }
        }
        MODE_SETUP => {
            if step == 0 {
                "advance|1||".to_string()
            } else if entered == first_pin {
                "unlock_setup|0||PIN dibuat — kunci app aktif".to_string()
            } else {
                "mismatch_setup|0|PIN tidak sama — ulangi dari awal|".to_string()
            }
        }
        MODE_CHANGE => {
            if step == 0 {
                if verify_ok {
                    "advance|1||".to_string()
                } else {
                    "wrong_old|0|PIN lama salah|".to_string()
                }
            } else if step == 1 {
                "advance|2||".to_string()
            } else if entered == first_pin {
                "unlock_change|0||PIN diganti".to_string()
            } else {
                "mismatch_change|1|PIN tidak sama — ulangi PIN baru|".to_string()
            }
        }
        _ => "wrong|0|PIN salah — sisa 5× coba|".to_string(),
    }
}

/// Teks hitung mundur lockout (`refreshLockout`): pembagian bulat
/// ke bawah lalu +1 — persis Kotlin (`left / 1000 + 1`).
pub fn lockout_tick_text(remaining_ms: i64) -> String {
    format!("Jeda {} detik — coba lagi nanti", remaining_ms / 1000 + 1)
}

/// Tombol biometrik tampil? Hanya mode verify + sensor tersedia.
pub fn biometric_visible(mode: &str, available: bool) -> bool {
    mode == MODE_VERIFY && available
}

/// Biometrik ditawarkan otomatis saat buka? Verify + tersedia +
/// tidak sedang lockout.
pub fn biometric_auto(mode: &str, available: bool, locked_out: bool) -> bool {
    mode == MODE_VERIFY && available && !locked_out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn step_text_semua_mode() {
        assert_eq!(
            step_text("verify", 0),
            "Masukkan PIN\nKunci app aktif — buka dengan PIN kamu"
        );
        assert_eq!(
            step_text("setup", 0),
            "Buat PIN\nPIN 4 angka untuk mengunci SenzSpace"
        );
        assert_eq!(
            step_text("setup", 1),
            "Ulangi PIN\nMasukkan lagi PIN yang sama"
        );
        assert_eq!(
            step_text("change", 0),
            "PIN lama\nMasukkan PIN kamu yang sekarang"
        );
        assert_eq!(
            step_text("change", 1),
            "PIN baru\nBuat PIN 4 angka yang baru"
        );
        assert_eq!(
            step_text("change", 2),
            "Ulangi PIN baru\nMasukkan lagi PIN yang baru"
        );
    }

    #[test]
    fn dots_dan_keypad() {
        assert_eq!(dots_text(0), "○  ○  ○  ○");
        assert_eq!(dots_text(1), "●  ○  ○  ○");
        assert_eq!(dots_text(4), "●  ●  ●  ●");
        assert_eq!(keypad_step("", "1"), ("1".to_string(), false));
        assert_eq!(keypad_step("123", "4"), ("1234".to_string(), true));
        assert_eq!(keypad_step("1234", "5"), ("1234".to_string(), false));
        assert_eq!(keypad_step("12", "⌫"), ("1".to_string(), false));
        assert_eq!(keypad_step("", "⌫"), ("".to_string(), false));
        assert_eq!(keypad_step("12", ""), ("12".to_string(), false));
    }

    #[test]
    fn pin_complete_verify() {
        assert_eq!(
            pin_complete("verify", 0, "1234", "", true, 0, false),
            "unlock|0||"
        );
        assert_eq!(
            pin_complete("verify", 0, "0000", "", false, 2, false),
            "wrong|0|PIN salah — sisa 3× coba|"
        );
        assert_eq!(
            pin_complete("verify", 0, "0000", "", false, 5, true),
            "wrong_lockout|0|5× salah — jeda 30 detik|"
        );
    }

    #[test]
    fn pin_complete_setup_dan_change() {
        assert_eq!(
            pin_complete("setup", 0, "1234", "", false, 0, false),
            "advance|1||"
        );
        assert_eq!(
            pin_complete("setup", 1, "1234", "1234", false, 0, false),
            "unlock_setup|0||PIN dibuat — kunci app aktif"
        );
        assert_eq!(
            pin_complete("setup", 1, "1234", "4321", false, 0, false),
            "mismatch_setup|0|PIN tidak sama — ulangi dari awal|"
        );
        assert_eq!(
            pin_complete("change", 0, "1234", "", true, 0, false),
            "advance|1||"
        );
        assert_eq!(
            pin_complete("change", 0, "1234", "", false, 1, false),
            "wrong_old|0|PIN lama salah|"
        );
        assert_eq!(
            pin_complete("change", 1, "5678", "", false, 0, false),
            "advance|2||"
        );
        assert_eq!(
            pin_complete("change", 2, "5678", "5678", false, 0, false),
            "unlock_change|0||PIN diganti"
        );
        assert_eq!(
            pin_complete("change", 2, "5678", "8765", false, 0, false),
            "mismatch_change|1|PIN tidak sama — ulangi PIN baru|"
        );
    }

    #[test]
    fn lockout_tick_dan_biometrik() {
        assert_eq!(lockout_tick_text(29_000), "Jeda 30 detik — coba lagi nanti");
        assert_eq!(lockout_tick_text(1_000), "Jeda 2 detik — coba lagi nanti");
        assert_eq!(lockout_tick_text(0), "Jeda 1 detik — coba lagi nanti");
        assert!(biometric_visible("verify", true));
        assert!(!biometric_visible("setup", true));
        assert!(!biometric_visible("verify", false));
        assert!(biometric_auto("verify", true, false));
        assert!(!biometric_auto("verify", true, true));
    }
}
