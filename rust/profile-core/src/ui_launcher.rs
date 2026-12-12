//! Logika peluncur + dialog pilih Space (fase 6 rewrite Rust).
//!
//! Cermin persis `SpaceLauncher.kt` (rencana Intent: flag + daftar
//! extra yang dipasang) dan `SpacePickerDialog.kt` (teks + warna chip
//! status, live, saring live). Murni — `Intent`/`startActivity`/
//! penggambaran dialog tetap di Kotlin; modul ini hanya menghitung
//! keputusan dari nilai yang dilempar Kotlin.
//!
//! Aturan yang dipertahankan persis:
//! - Flag Intent: selalu REORDER_TO_FRONT; NEW_TASK hanya dari
//!   konteks non-Activity (`open`).
//! - Extra bersarang: field prompt hanya bila ada teks prompt,
//!   field TTS hanya bila ada naskah, field Studio hanya bila ada
//!   aksi — persis urutan `putExtra` di `intentFor`.
//! - Chip status: satu sumber kebenaran di `ui_nav::space_status_text`
//!   (Limit > Beku > Aktif > Belum login); warna dialog dipetakan di
//!   sini (Aktif "#248A3D" — beda dengan warna chip Beranda).
//! - Live: thumbnail segar <60 dtk + tidak beku; `liveOnly`
//!   fallback ke daftar asal bila tidak ada yang live.

use crate::ui_nav;

/// Flag Intent Android (nilai persis `Intent.FLAG_*`).
pub const FLAG_REORDER_TO_FRONT: i64 = 0x0002_0000;
pub const FLAG_NEW_TASK: i64 = 0x1000_0000;

/// Bit kehadiran payload untuk `launcher_plan` (urutan = urutan
/// `putExtra` di `SpaceLauncher.intentFor`).
pub mod present {
    pub const NEW_TASK: u32 = 1;
    pub const CLEAR_DATA: u32 = 2;
    pub const SPLIT_WITH: u32 = 4;
    pub const PROMPT_TEXT: u32 = 8;
    pub const PROMPT_FILES: u32 = 16;
    pub const PROMPT_URL: u32 = 32;
    pub const PROMPT_PROJECT: u32 = 64;
    pub const TTS_SCRIPT: u32 = 128;
    pub const TTS_VOICE: u32 = 256;
    pub const TTS_MODEL: u32 = 512;
    pub const TTS_URL: u32 = 1024;
    pub const TTS_SPEAKER: u32 = 2048;
    pub const TTS_RECORD_FILE: u32 = 4096;
    pub const NAVIGATE_URL: u32 = 8192;
    pub const STUDIO_ACTION: u32 = 16_384;
    pub const STUDIO_FILE: u32 = 32_768;
    pub const STUDIO_TITLE: u32 = 65_536;
    pub const STUDIO_DESCRIPTION: u32 = 131_072;
    pub const STUDIO_SCHEDULE: u32 = 262_144;
}

/// Rencana Intent (`SpaceLauncher.intentFor`).
/// Balik `"flags|extra_key,extra_key,..."` — flags numerik, extra
/// dalam urutan `putExtra` persis (nama Space/warna/URL selalu di
/// akhir). Field bersarang hanya masuk bila induknya ada.
pub fn launcher_plan(present_bits: u32) -> String {
    let mut flags = FLAG_REORDER_TO_FRONT;
    if present_bits & present::NEW_TASK != 0 {
        flags |= FLAG_NEW_TASK;
    }
    let mut extras: Vec<&str> = Vec::new();
    if present_bits & present::CLEAR_DATA != 0 {
        extras.push("extra_clear_data");
        extras.push("extra_clear_suffix");
    }
    if present_bits & present::SPLIT_WITH != 0 {
        extras.push("extra_split_with");
    }
    if present_bits & present::PROMPT_TEXT != 0 {
        extras.push("extra_api_prompt_text");
        if present_bits & present::PROMPT_FILES != 0 {
            extras.push("extra_api_prompt_files");
        }
        if present_bits & present::PROMPT_URL != 0 {
            extras.push("extra_api_prompt_url");
        }
        if present_bits & present::PROMPT_PROJECT != 0 {
            extras.push("extra_api_prompt_project");
        }
    }
    if present_bits & present::TTS_SCRIPT != 0 {
        extras.push("extra_api_tts_script");
        if present_bits & present::TTS_VOICE != 0 {
            extras.push("extra_api_tts_voice");
        }
        if present_bits & present::TTS_MODEL != 0 {
            extras.push("extra_api_tts_model");
        }
        if present_bits & present::TTS_URL != 0 {
            extras.push("extra_api_tts_url");
        }
        if present_bits & present::TTS_SPEAKER != 0 {
            extras.push("extra_api_tts_speaker");
        }
    }
    if present_bits & present::TTS_RECORD_FILE != 0 {
        extras.push("extra_api_tts_record_file");
    }
    if present_bits & present::NAVIGATE_URL != 0 {
        extras.push("extra_api_navigate_url");
    }
    if present_bits & present::STUDIO_ACTION != 0 {
        extras.push("extra_api_studio_action");
        if present_bits & present::STUDIO_FILE != 0 {
            extras.push("extra_api_studio_file");
        }
        if present_bits & present::STUDIO_TITLE != 0 {
            extras.push("extra_api_studio_title");
        }
        if present_bits & present::STUDIO_DESCRIPTION != 0 {
            extras.push("extra_api_studio_description");
        }
        if present_bits & present::STUDIO_SCHEDULE != 0 {
            extras.push("extra_api_studio_schedule");
        }
    }
    extras.push("extra_space_name");
    extras.push("extra_space_color");
    extras.push("extra_url");
    format!("{}|{}", flags, extras.join(","))
}

/// Teks + warna chip status dialog (`SpacePickerDialog.statusOf`).
/// Balik `"teks|warna"`. Warna: Limit "#C93400", Beku "#8E8E93",
/// Aktif "#248A3D", Belum login "#8E8E93".
pub fn picker_status(limit: Option<&str>, frozen: bool, logged_in: bool) -> String {
    let (_, code) = ui_nav::space_status_text(limit, frozen, logged_in);
    let text = ui_nav::space_status_text_owned(limit, frozen, logged_in)
        .split('\n')
        .next()
        .unwrap_or("")
        .to_string();
    let color = match code {
        "limit" => "#C93400",
        "frozen" => "#8E8E93",
        "active" => "#248A3D",
        _ => "#8E8E93",
    };
    format!("{}|{}", text, color)
}

/// Space dianggap live? Thumbnail ada + umur 0..60 dtk + tidak beku.
/// `thumb_age_ms`: -1 bila file thumbnail tidak ada.
pub fn picker_is_live(frozen: bool, thumb_age_ms: i64) -> bool {
    !frozen && (0..60_000).contains(&thumb_age_ms)
}

/// Saring ke Space LIVE saja (`liveOnly`). Masukan: baris
/// `"slot|suffix"` + daftar suffix yang live (baris). Balik slot
/// dipisah koma; bila tidak ada yang live, balik SEMUA slot
/// (fallback — dialog tidak boleh kosong). `exclude_suffix`: ""
/// bila tidak ada yang dikecualikan.
pub fn picker_live_only(spaces_packed: &str, exclude_suffix: &str, live_packed: &str) -> String {
    let live: Vec<&str> = live_packed.lines().filter(|l| !l.is_empty()).collect();
    let mut all: Vec<i64> = Vec::new();
    let mut live_slots: Vec<i64> = Vec::new();
    for line in spaces_packed.lines() {
        if line.is_empty() {
            continue;
        }
        let p: Vec<&str> = line.split('|').collect();
        if p.len() != 2 {
            continue;
        }
        let slot: i64 = p[0].parse().unwrap_or(0);
        all.push(slot);
        if p[1] != exclude_suffix && live.contains(&p[1]) {
            live_slots.push(slot);
        }
    }
    let chosen = if live_slots.is_empty() {
        all
    } else {
        live_slots
    };
    chosen
        .iter()
        .map(|s| s.to_string())
        .collect::<Vec<_>>()
        .join(",")
}

/// URL tampil di dialog (buang skema) — persis
/// `entry.url.removePrefix("https://").removePrefix("http://")`.
pub fn display_url(url: &str) -> &str {
    url.strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
        .unwrap_or(url)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launcher_plan_flags_dan_urutan() {
        // Tanpa payload apa pun: hanya REORDER_TO_FRONT + 3 extra akhir.
        assert_eq!(
            launcher_plan(0),
            "131072|extra_space_name,extra_space_color,extra_url"
        );
        // NEW_TASK saja.
        assert_eq!(
            launcher_plan(present::NEW_TASK),
            "268566528|extra_space_name,extra_space_color,extra_url"
        );
        // Prompt lengkap + clear + split.
        let bits = present::CLEAR_DATA
            | present::SPLIT_WITH
            | present::PROMPT_TEXT
            | present::PROMPT_FILES
            | present::PROMPT_PROJECT;
        assert_eq!(
            launcher_plan(bits),
            "131072|extra_clear_data,extra_clear_suffix,extra_split_with,extra_api_prompt_text,extra_api_prompt_files,extra_api_prompt_project,extra_space_name,extra_space_color,extra_url"
        );
        // Field bersarang diabaikan bila induk tidak ada.
        let bits = present::PROMPT_FILES | present::TTS_VOICE | present::STUDIO_FILE;
        assert_eq!(
            launcher_plan(bits),
            "131072|extra_space_name,extra_space_color,extra_url"
        );
        // TTS + record + navigate + studio lengkap.
        let bits = present::TTS_SCRIPT
            | present::TTS_VOICE
            | present::TTS_MODEL
            | present::TTS_URL
            | present::TTS_SPEAKER
            | present::TTS_RECORD_FILE
            | present::NAVIGATE_URL
            | present::STUDIO_ACTION
            | present::STUDIO_FILE
            | present::STUDIO_TITLE
            | present::STUDIO_DESCRIPTION
            | present::STUDIO_SCHEDULE;
        assert_eq!(
            launcher_plan(bits),
            "131072|extra_api_tts_script,extra_api_tts_voice,extra_api_tts_model,extra_api_tts_url,extra_api_tts_speaker,extra_api_tts_record_file,extra_api_navigate_url,extra_api_studio_action,extra_api_studio_file,extra_api_studio_title,extra_api_studio_description,extra_api_studio_schedule,extra_space_name,extra_space_color,extra_url"
        );
    }

    #[test]
    fn picker_status_warna() {
        assert_eq!(picker_status(Some("LIMIT"), false, false), "Limit|#C93400");
        assert_eq!(
            picker_status(Some("04.30"), false, false),
            "Limit • 04.30|#C93400"
        );
        assert_eq!(picker_status(None, true, true), "Beku|#8E8E93");
        assert_eq!(picker_status(None, false, true), "Aktif|#248A3D");
        assert_eq!(picker_status(None, false, false), "Belum login|#8E8E93");
    }

    #[test]
    fn picker_live_dan_live_only() {
        assert!(picker_is_live(false, 0));
        assert!(picker_is_live(false, 59_999));
        assert!(!picker_is_live(false, 60_000));
        assert!(!picker_is_live(false, -1));
        assert!(!picker_is_live(true, 100));
        let spaces = "1|space1\n2|space2\n3|space3";
        assert_eq!(picker_live_only(spaces, "", "space2"), "2");
        assert_eq!(picker_live_only(spaces, "space2", "space2"), "1,2,3");
        assert_eq!(picker_live_only(spaces, "", "space1\nspace3"), "1,3");
        assert_eq!(picker_live_only(spaces, "space1", "space1"), "1,2,3");
    }

    #[test]
    fn display_url_buang_skema() {
        assert_eq!(display_url("https://claude.ai"), "claude.ai");
        assert_eq!(display_url("http://a.b/c"), "a.b/c");
        assert_eq!(display_url("claude.ai"), "claude.ai");
    }
}
