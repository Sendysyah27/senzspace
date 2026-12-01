//! Keputusan UI Pengaturan (fase 6 rewrite Rust).
//!
//! Cermin persis `SettingsActivity.kt` (label interval refresh,
//! dialog pilih interval, teks + warna status baterai, toast guard,
//! keputusan refresh tampilan). Murni — pembacaan prefs dan
//! penggambaran View tetap di Kotlin; modul ini hanya menghitung
//! label/teks/keputusan dari nilai yang dilempar Kotlin.

/// Label interval refresh (`intervalLabel`): 5000 -> "5 detik",
/// 10000 -> "10 detik", sisanya (termasuk 2000) -> "2 detik".
pub fn interval_label(ms: i64) -> &'static str {
    match ms {
        5000 => "5 detik",
        10_000 => "10 detik",
        _ => "2 detik",
    }
}

/// Opsi dialog interval (`showIntervalDialog`): `"label|nilai"` per
/// baris — urutan persis Kotlin.
pub fn interval_options() -> &'static str {
    "2 detik (paling live)|2000\n5 detik|5000\n10 detik (hemat)|10000"
}

/// Indeks opsi yang dicentang untuk nilai tersimpan; -1 / tidak ada
/// -> 0 (Kotlin: `indexOf(current).let { if (it < 0) 0 else it }`).
pub fn interval_checked(current_ms: i64) -> i32 {
    match current_ms {
        2000 => 0,
        5000 => 1,
        10_000 => 2,
        _ => 0,
    }
}

/// Teks + warna status baterai (`refresh`): dikecualikan = hijau,
/// dibatasi = amber.
pub fn battery_text(ignored: bool) -> (&'static str, &'static str) {
    if ignored {
        ("Dikecualikan", "#34D399")
    } else {
        ("Dibatasi", "#FBBF24")
    }
}

/// Toast saklar guard (`setOnCheckedChangeListener`).
pub fn guard_toast(checked: bool) -> &'static str {
    if checked {
        "Guard anti-kill hidup"
    } else {
        "Guard anti-kill mati"
    }
}

/// Keputusan refresh tampilan Pengaturan (`refresh`).
/// Balik `"ganti_pin_tampil(0|1)|guard_nyala(0|1)|label_interval|teks_baterai|warna_baterai|api_nyala(0|1)|hidden_nyala(0|1)"`.
/// Masukan dalam urutan: kunci aktif, guard aktif, interval ms,
/// baterai dikecualikan, API aktif, tampilkan file tersembunyi.
pub fn refresh_decision(
    lock_enabled: bool,
    guard_enabled: bool,
    interval_ms: i64,
    battery_ignored: bool,
    api_enabled: bool,
    show_hidden: bool,
) -> String {
    let (batt_text, batt_color) = battery_text(battery_ignored);
    format!(
        "{}|{}|{}|{}|{}|{}|{}",
        if lock_enabled { 1 } else { 0 },
        if guard_enabled { 1 } else { 0 },
        interval_label(interval_ms),
        batt_text,
        batt_color,
        if api_enabled { 1 } else { 0 },
        if show_hidden { 1 } else { 0 },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interval_label_dan_checked() {
        assert_eq!(interval_label(2000), "2 detik");
        assert_eq!(interval_label(5000), "5 detik");
        assert_eq!(interval_label(10_000), "10 detik");
        assert_eq!(interval_label(7000), "2 detik");
        assert_eq!(interval_label(0), "2 detik");
        assert_eq!(interval_checked(2000), 0);
        assert_eq!(interval_checked(5000), 1);
        assert_eq!(interval_checked(10_000), 2);
        assert_eq!(interval_checked(7000), 0);
        assert_eq!(interval_checked(-1), 0);
        assert!(interval_options().contains("10 detik (hemat)|10000"));
    }

    #[test]
    fn battery_guard_refresh() {
        assert_eq!(battery_text(true), ("Dikecualikan", "#34D399"));
        assert_eq!(battery_text(false), ("Dibatasi", "#FBBF24"));
        assert_eq!(guard_toast(true), "Guard anti-kill hidup");
        assert_eq!(guard_toast(false), "Guard anti-kill mati");
        assert_eq!(
            refresh_decision(true, false, 5000, true, true, false),
            "1|0|5 detik|Dikecualikan|#34D399|1|0"
        );
        assert_eq!(
            refresh_decision(false, true, 2000, false, false, true),
            "0|1|2 detik|Dibatasi|#FBBF24|0|1"
        );
    }
}
