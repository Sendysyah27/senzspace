//! Kunci app (D4) — cermin persis LockStore.kt (bagian PIN).
//!
//! PIN TIDAK PERNAH disimpan sebagai teks biasa — yang disimpan hanya
//! hash SHA-256 (salt acak per install) + status aktif.
//!
//! SKEMA HASH TIDAK BOLEH BERUBAH — PIN lama harus tetap valid:
//! SHA-256 hex lowercase dari `"$salt:$pin"` UTF-8, persis
//! `MessageDigest.getInstance("SHA-256").digest("$salt:$pin"
//! .toByteArray(Charsets.UTF_8))` di Kotlin. Salt dibuat/disimpen di
//! Kotlin (UUID); modul ini hanya menghitung + membandingkan.
//!
//! Aturan jeda: 5x salah -> kunci 30.000 ms; percobaan gagal ke-5
//! mengembalikan 5 SEKALIGUS me-reset counter tersimpan ke 0 (seperti
//! Kotlin: `recordFailure` mengembalikan `n` walau `attempts` diset 0).

use sha2::{Digest, Sha256};

/// Maksimal percobaan salah sebelum lockout (sama dengan `MAX_ATTEMPTS`).
pub const MAX_ATTEMPTS: i32 = 5;

/// Durasi lockout dalam ms (sama dengan `LOCKOUT_MS`).
pub const LOCKOUT_MS: i64 = 30_000;

/// SHA-256 hex lowercase dari `"$salt:$pin"` (UTF-8).
pub fn hash_pin(pin: &str, salt: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(format!("{}:{}", salt, pin).as_bytes());
    let digest = hasher.finalize();
    let mut out = String::with_capacity(digest.len() * 2);
    for b in digest {
        out.push_str(&format!("{:02x}", b));
    }
    out
}

/// Benar bila hash PIN cocok dengan hash tersimpan. Perbandingan `==`
/// biasa seperti Kotlin (bukan constant-time — perilaku dipertahankan).
pub fn verify_pin(pin: &str, salt: &str, stored_hash: &str) -> bool {
    hash_pin(pin, salt) == stored_hash
}

/// Hasil [`record_failure`]: angka yang dikembalikan ke pemanggil (`n`),
/// apakah lockout terjadi, `lockout_until` baru (bermakna bila lockout),
/// dan nilai `attempts` yang harus disimpan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FailureOutcome {
    /// Jumlah percobaan saat ini (nilai kembalian `recordFailure`).
    pub attempts_returned: i32,
    /// Benar bila percobaan ini memicu lockout (`n >= MAX_ATTEMPTS`).
    pub lockout: bool,
    /// `now_ms + LOCKOUT_MS` bila lockout, 0 bila tidak.
    pub lockout_until_ms: i64,
    /// Nilai `attempts` yang disimpan (0 bila lockout, `n` bila tidak).
    pub attempts_stored: i32,
}

/// Catat satu percobaan gagal, dari nilai `attempts` tersimpan + jam
/// sekarang (ms epoch). Murni — penyimpanan tetap di Kotlin.
pub fn record_failure(attempts: i32, now_ms: i64) -> FailureOutcome {
    let n = attempts + 1;
    if n >= MAX_ATTEMPTS {
        FailureOutcome {
            attempts_returned: n,
            lockout: true,
            lockout_until_ms: now_ms + LOCKOUT_MS,
            attempts_stored: 0,
        }
    } else {
        FailureOutcome {
            attempts_returned: n,
            lockout: false,
            lockout_until_ms: 0,
            attempts_stored: n,
        }
    }
}

/// Sisa percobaan (`MAX_ATTEMPTS - attempts`, bisa negatif bila
/// `attempts` > 5 — sama seperti Kotlin).
pub fn attempts_left(attempts: i32) -> i32 {
    MAX_ATTEMPTS - attempts
}

/// Terkunci bila jam sekarang < `lockout_until`.
pub fn is_locked_out(now_ms: i64, lockout_until_ms: i64) -> bool {
    now_ms < lockout_until_ms
}

/// Sisa lockout dalam ms (negatif bila sudah lewat — sama seperti Kotlin).
pub fn lockout_remaining_ms(now_ms: i64, lockout_until_ms: i64) -> i64 {
    lockout_until_ms - now_ms
}


/// Keputusan input PIN — cermin `LockActivity.computePinInputs` Kotlin.
/// `mode`: "verify" / "change" / lainnya; `step`: langkah saat ini.
/// `verify_ok`: hasil `LockStore.verifyPin`; `failures`: hasil
/// `LockStore.recordFailure` (hanya dipakai bila verifikasi gagal di
/// mode verify); `locked_out`: hasil `LockStore.isLockedOut`.
/// Keluaran packed `"ok|failures|locked"` (ok/locked 0/1).
/// Efek samping (verify/record/reset) TETAP di Kotlin — di sini hanya
/// percabangan murni.
pub fn pin_inputs_decision(
    mode: &str,
    step: i64,
    verify_ok: bool,
    failures: i64,
    locked_out: bool,
) -> String {
    let (ok, n, locked) = match mode {
        "verify" => {
            if verify_ok {
                (true, 0, false)
            } else {
                (false, failures, locked_out)
            }
        }
        "change" => {
            if step == 0 && verify_ok {
                (true, 0, false)
            } else {
                (false, 0, false)
            }
        }
        _ => (false, 0, false),
    };
    format!(
        "{}|{}|{}",
        if ok { 1 } else { 0 },
        n,
        if locked { 1 } else { 0 }
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hash_sama_dengan_sha256sum_sistem() {
        // Vektor dari `printf '%s' 'test-salt:1234' | sha256sum`.
        assert_eq!(
            hash_pin("1234", "test-salt"),
            "dd565b46289eb4a5a2f160be63a156ef529913865d6648643f4cadaeee1f52ba"
        );
        // Salt bentuk UUID + PIN 0000.
        assert_eq!(
            hash_pin("0000", "550e8400-e29b-41d4-a716-446655440000"),
            "d303e120a962772bb44552be2a37be0abe333d5cfafa24e1bb7001e1eda2495f"
        );
        // Salt kosong (edge): "$salt:$pin" = ":0000".
        assert_eq!(
            hash_pin("0000", ""),
            "676250cf1b576231eb29f876a1b384e413bfdf1d49c0f26c3784557752c0b3f1"
        );
    }

    #[test]
    fn verify_pin_benar_salah() {
        let stored = hash_pin("1234", "test-salt");
        assert!(verify_pin("1234", "test-salt", &stored));
        assert!(!verify_pin("4321", "test-salt", &stored));
        assert!(!verify_pin("1234", "salt-lain", &stored));
        assert!(!verify_pin("1234", "test-salt", ""));
    }

    #[test]
    fn pin_lama_tetap_valid_format_hash_tidak_berubah() {
        // Hash yang dihitung hari ini harus sama dengan hash yang dihitung
        // Kotlin dulu untuk salt+pin yang sama (vektor sistem di atas).
        // Bila skema berubah, tes ini gagal — itu sengaja.
        let stored_kotlin_era = "dd565b46289eb4a5a2f160be63a156ef529913865d6648643f4cadaeee1f52ba";
        assert!(verify_pin("1234", "test-salt", stored_kotlin_era));
    }

    #[test]
    fn record_failure_empatsalah_tanpa_lockout_kelima_lockout() {
        let o = record_failure(0, 1_000_000);
        assert_eq!(o.attempts_returned, 1);
        assert!(!o.lockout);
        assert_eq!(o.attempts_stored, 1);

        let o = record_failure(3, 1_000_000);
        assert_eq!(o.attempts_returned, 4);
        assert!(!o.lockout);

        // Percobaan ke-5: kembalikan 5, lockout 30 dtk, simpan attempts=0.
        let o = record_failure(4, 1_000_000);
        assert_eq!(o.attempts_returned, 5);
        assert!(o.lockout);
        assert_eq!(o.lockout_until_ms, 1_000_000 + 30_000);
        assert_eq!(o.attempts_stored, 0);
    }

    #[test]
    fn attempts_left_dan_lockout() {
        assert_eq!(attempts_left(0), 5);
        assert_eq!(attempts_left(3), 2);
        assert_eq!(attempts_left(5), 0);
        assert!(is_locked_out(1_000, 2_000));
        assert!(
            !is_locked_out(2_000, 2_000),
            "now == until -> tidak terkunci"
        );
        assert!(!is_locked_out(2_001, 2_000));
        assert_eq!(lockout_remaining_ms(1_000, 2_000), 1_000);
        assert_eq!(lockout_remaining_ms(3_000, 2_000), -1_000);
    }

    #[test]
    fn pin_inputs_decision_cabang() {
        assert_eq!(pin_inputs_decision("verify", 0, true, 0, false), "1|0|0");
        assert_eq!(pin_inputs_decision("verify", 0, false, 2, false), "0|2|0");
        assert_eq!(pin_inputs_decision("verify", 0, false, 3, true), "0|3|1");
        assert_eq!(pin_inputs_decision("change", 0, true, 0, false), "1|0|0");
        assert_eq!(pin_inputs_decision("change", 1, true, 0, false), "0|0|0");
        assert_eq!(pin_inputs_decision("setup", 0, true, 0, false), "0|0|0");
        assert_eq!(pin_inputs_decision("aneh", 0, true, 0, false), "0|0|0");
    }
}
