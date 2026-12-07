//! Sistem adapter (Fase B, pola OpenCLI).
//!
//! Adapter = manifest deklaratif per situs: id, host yang cocok,
//! daftar perintah; tiap perintah = urutan langkah (tap / probe /
//! verifikasi / lanjut). Keputusan murni tetap di [`orchestrator`]
//! (fungsi `tts_auto_open_*`), probe JS read-only tetap di
//! [`executor_js`], tap + Handler tetap Kotlin — adapter HANYA
//! mendeklarasikan langkahnya dan meneruskan keputusan ke fungsi
//! yang sudah ada. Registry di sini: daftar adapter terdaftar +
//! lookup by id / by host.
//!
//! Adapter pertama: `"aistudio"` (perintah `"auto_open"`) — migrasi
//! alur TTS slot 7 v0.1.87 (runTtsAutoOpen*). Perilaku IDENTIK:
//! koordinat tap TERVERIFIKASI LIVE 7 Des 21:01 (layar 1080x2460,
//! piksel perangkat — langsung ke ttsTapAt TANPA kali scale,
//! berbeda dengan rect CSS dari DOM): Run settings (1010,355),
//! kartu model (690,595), entri "Gemini 3.8 Flash Lite TTS"
//! (400,1010), tutup panel X (~1000,355). Urutan langkah, jeda,
//! max 2 ketuk jebakan drawer, probe panel/picker, abort
//! dump_inventory, model target "gemini-3.8-flash-lite-tts" —
//! semua sama. Satu-satunya perbedaan struktural: langkah D lama
//! (tap entri -> tap Run settings lagi -> probe) dipecah jadi dua
//! langkah deklaratif (`pick` + `pick_verify`) karena tiap langkah
//! adapter hanya punya SATU tap; jeda + urutan tapnya sama persis.
//!
//! Format langkah packed (untuk JNI -> Kotlin `runAdapterStep`):
//! `kind|tap_x|tap_y|delay_ms|probe_id|decide_id|next_step|attempts_delta`
//! - kind: `"probe"` (tap -> jeda -> probe JS -> decide) atau
//!   `"next"` (tap -> jeda -> langkah berikut, tanpa probe).
//! - probe_id: `"panel"` / `"picker"` / `""`; decide_id: `"panel"` /
//!   `"picker"` / `"pick"` / `""`; next_step: id langkah berikut
//!   atau `"create_dialog"` (keluar adapter -> alur lama yang sudah
//!   terbukti) atau `""`.
//! - attempts_delta: tambahan ke `attempts` sebelum decide — langkah
//!   `panel` +1 (cermin `val attempts = tapsDone + 1` lama).

use crate::orchestrator;

/// Jenis langkah adapter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdapterStepKind {
    /// Tap -> jeda -> probe JS -> decide (keputusan Rust).
    Probe,
    /// Tap -> jeda -> langkah berikut (tanpa probe).
    Next,
}

impl AdapterStepKind {
    fn as_str(self) -> &'static str {
        match self {
            AdapterStepKind::Probe => "probe",
            AdapterStepKind::Next => "next",
        }
    }
}

/// Satu langkah deklaratif dalam satu perintah adapter.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AdapterStep {
    pub id: &'static str,
    pub kind: AdapterStepKind,
    /// Titik tap (piksel perangkat, tanpa scale) atau None.
    pub tap: Option<(f32, f32)>,
    /// Jeda (ms) sesudah tap, sebelum probe / langkah berikut.
    pub delay_ms: i64,
    /// Id probe JS (`"panel"` / `"picker"`), "" bila tidak ada.
    pub probe_id: &'static str,
    /// Id fungsi keputusan (`"panel"` / `"picker"` / `"pick"`), "" bila tidak ada.
    pub decide_id: &'static str,
    /// Langkah berikut (kind Next) atau `"create_dialog"` / "".
    pub next_step: &'static str,
    /// Tambahan ke `attempts` sebelum decide (panel: +1).
    pub attempts_delta: i64,
}

impl AdapterStep {
    /// Bentuk packed untuk JNI (lihat header modul).
    pub fn packed(&self) -> String {
        let (x, y) = match self.tap {
            Some((x, y)) => (x.to_string(), y.to_string()),
            None => (String::new(), String::new()),
        };
        format!(
            "{}|{}|{}|{}|{}|{}|{}|{}",
            self.kind.as_str(),
            x,
            y,
            self.delay_ms,
            self.probe_id,
            self.decide_id,
            self.next_step,
            self.attempts_delta
        )
    }
}

/// Satu perintah adapter (misal `"auto_open"`): langkah masuk + daftar langkah.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AdapterCommand {
    pub name: &'static str,
    pub entry_step: &'static str,
    pub steps: &'static [AdapterStep],
}

/// Satu adapter: id + host yang cocok + perintah-perintahnya.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Adapter {
    pub id: &'static str,
    /// Host yang cocok (substring host URL Space).
    pub site: &'static str,
    pub commands: &'static [AdapterCommand],
}

// ---- Adapter "aistudio": migrasi alur TTS slot 7 v0.1.87 ----

const AISTUDIO_AUTO_OPEN_STEPS: &[AdapterStep] = &[
    // Langkah B lama: ketuk Run settings (1010,355), jeda 1200 ms,
    // probe panel; belum kebuka -> ketuk lagi (maks 2x, attempts+1).
    AdapterStep {
        id: "panel",
        kind: AdapterStepKind::Probe,
        tap: Some((1010.0, 355.0)),
        delay_ms: 1200,
        probe_id: "panel",
        decide_id: "panel",
        next_step: "",
        attempts_delta: 1,
    },
    // Langkah C lama: ketuk kartu model (690,595), jeda 1200 ms,
    // probe Model selection + tab Starred.
    AdapterStep {
        id: "picker",
        kind: AdapterStepKind::Probe,
        tap: Some((690.0, 595.0)),
        delay_ms: 1200,
        probe_id: "picker",
        decide_id: "picker",
        next_step: "",
        attempts_delta: 0,
    },
    // Langkah D lama (bagian 1): ketuk entri "Gemini 3.8 Flash Lite
    // TTS" (400,1010), jeda 1200 ms, lanjut ke pick_verify.
    AdapterStep {
        id: "pick",
        kind: AdapterStepKind::Next,
        tap: Some((400.0, 1010.0)),
        delay_ms: 1200,
        probe_id: "",
        decide_id: "",
        next_step: "pick_verify",
        attempts_delta: 0,
    },
    // Langkah D lama (bagian 2): picker + panel ketutup sendiri
    // sesudah pilih model — ketuk lagi Run settings (1010,355),
    // jeda 1200 ms, probe panel (kartu harus Flash Lite TTS).
    AdapterStep {
        id: "pick_verify",
        kind: AdapterStepKind::Probe,
        tap: Some((1010.0, 355.0)),
        delay_ms: 1200,
        probe_id: "panel",
        decide_id: "pick",
        next_step: "",
        attempts_delta: 0,
    },
    // Langkah E lama: tutup panel Run settings (X ~1000,355), jeda
    // 800 ms, lanjut ke kartu "Create new dialog" (alur lama).
    AdapterStep {
        id: "close",
        kind: AdapterStepKind::Next,
        tap: Some((1000.0, 355.0)),
        delay_ms: 800,
        probe_id: "",
        decide_id: "",
        next_step: "create_dialog",
        attempts_delta: 0,
    },
];

const AISTUDIO_COMMANDS: &[AdapterCommand] = &[AdapterCommand {
    name: "auto_open",
    entry_step: "panel",
    steps: AISTUDIO_AUTO_OPEN_STEPS,
}];

const AISTUDIO_ADAPTER: Adapter = Adapter {
    id: "aistudio",
    site: "aistudio.google.com",
    commands: AISTUDIO_COMMANDS,
};

/// Registry adapter terdaftar (saat ini: 1 — "aistudio").
pub const ADAPTERS: &[Adapter] = &[AISTUDIO_ADAPTER];

/// Lookup adapter by id.
pub fn find_adapter(id: &str) -> Option<&'static Adapter> {
    ADAPTERS.iter().find(|a| a.id == id)
}

/// Lookup adapter by host URL Space (host mengandung `site`).
/// `None` = tidak ada adapter untuk situs itu (alur lama dipakai).
pub fn find_adapter_for_host(host: &str) -> Option<&'static Adapter> {
    ADAPTERS.iter().find(|a| host.contains(a.site))
}

/// Cari perintah dalam adapter.
pub fn find_command<'a>(adapter: &'a Adapter, command: &str) -> Option<&'a AdapterCommand> {
    adapter.commands.iter().find(|c| c.name == command)
}

/// Cari langkah dalam perintah.
pub fn find_step<'a>(command: &'a AdapterCommand, step: &str) -> Option<&'a AdapterStep> {
    command.steps.iter().find(|s| s.id == step)
}

/// Definisi langkah packed untuk JNI; `None` bila adapter / perintah
/// / langkah tidak dikenal (Kotlin abort lewat dump_inventory).
pub fn adapter_step_packed(adapter_id: &str, command: &str, step: &str) -> Option<String> {
    let adapter = find_adapter(adapter_id)?;
    let cmd = find_command(adapter, command)?;
    let st = find_step(cmd, step)?;
    Some(st.packed())
}

/// Teruskan hasil probe ke fungsi keputusan Rust yang sudah ada
/// (orkestrator v0.1.87) sesuai langkah; balasan = transisi packed
/// `next|arg|tries|delay|kind|flags|text` yang sama seperti dulu.
/// Adapter / perintah / langkah tidak dikenal, atau langkah tanpa
/// fungsi decide -> transisi `dump_inventory` (abort jujur, bukan tap buta).
pub fn adapter_decide(
    adapter_id: &str,
    command: &str,
    step: &str,
    probe: &str,
    attempts: i64,
) -> String {
    let known = match find_adapter(adapter_id)
        .and_then(|a| find_command(a, command))
        .and_then(|c| find_step(c, step))
    {
        Some(s) => s,
        None => {
            return orchestrator::pack(
                "dump_inventory",
                &format!(
                    "adapter {}/{} langkah '{}' tidak dikenal",
                    adapter_id, command, step
                ),
                0,
                0,
                "none",
                "",
                "",
            );
        }
    };
    match known.decide_id {
        "panel" => orchestrator::tts_auto_open_panel(probe, attempts),
        "picker" => orchestrator::tts_auto_open_picker(probe),
        "pick" => orchestrator::tts_auto_open_pick(probe),
        _ => orchestrator::pack(
            "dump_inventory",
            &format!(
                "adapter {}/{} langkah '{}' tidak punya fungsi decide",
                adapter_id, command, step
            ),
            0,
            0,
            "none",
            "",
            "",
        ),
    }
}

/// Daftar adapter terdaftar (id + site + perintah) sebagai JSON —
/// untuk inspeksi / perintah `adapter list` mendatang (belum ada
/// endpoint HTTP baru; fungsi ini dipakai tes + JNI bila perlu).
pub fn adapters_json() -> String {
    let mut out = String::from("{\"adapters\":[");
    for (i, a) in ADAPTERS.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let q = |s: &str| serde_json::to_string(s).unwrap();
        out.push_str(&format!(
            "{{\"id\":{},\"site\":{},\"commands\":[",
            q(a.id),
            q(a.site)
        ));
        for (j, c) in a.commands.iter().enumerate() {
            if j > 0 {
                out.push(',');
            }
            out.push_str(&format!(
                "{{\"name\":{},\"entry_step\":{},\"steps\":[",
                q(c.name),
                q(c.entry_step)
            ));
            for (k, s) in c.steps.iter().enumerate() {
                if k > 0 {
                    out.push(',');
                }
                out.push_str(&format!("{{\"id\":{}}}", q(s.id)));
            }
            out.push_str("]}");
        }
        out.push_str("]}");
    }
    out.push_str("]}");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_aistudio_terdaftar() {
        assert_eq!(ADAPTERS.len(), 1);
        let a = find_adapter("aistudio").expect("aistudio harus ada");
        assert_eq!(a.site, "aistudio.google.com");
        assert_eq!(a.commands.len(), 1);
        assert_eq!(a.commands[0].name, "auto_open");
        assert_eq!(a.commands[0].entry_step, "panel");
        assert_eq!(a.commands[0].steps.len(), 5);
        assert!(find_adapter("claude").is_none());
        assert!(find_adapter("").is_none());
    }

    #[test]
    fn lookup_by_host() {
        assert_eq!(find_adapter_for_host("aistudio.google.com").unwrap().id, "aistudio");
        assert_eq!(
            find_adapter_for_host("aistudio.google.com/generate-speech").unwrap().id,
            "aistudio"
        );
        assert!(find_adapter_for_host("claude.ai").is_none());
        assert!(find_adapter_for_host("studio.youtube.com").is_none());
    }

    #[test]
    fn langkah_packed_koordinat_identik_v0187() {
        // Koordinat + jeda HARUS identik dengan runTtsAutoOpen* v0.1.87.
        assert_eq!(
            adapter_step_packed("aistudio", "auto_open", "panel").unwrap(),
            "probe|1010|355|1200|panel|panel||1"
        );
        assert_eq!(
            adapter_step_packed("aistudio", "auto_open", "picker").unwrap(),
            "probe|690|595|1200|picker|picker||0"
        );
        assert_eq!(
            adapter_step_packed("aistudio", "auto_open", "pick").unwrap(),
            "next|400|1010|1200|||pick_verify|0"
        );
        assert_eq!(
            adapter_step_packed("aistudio", "auto_open", "pick_verify").unwrap(),
            "probe|1010|355|1200|panel|pick||0"
        );
        assert_eq!(
            adapter_step_packed("aistudio", "auto_open", "close").unwrap(),
            "next|1000|355|800|||create_dialog|0"
        );
        // Tidak dikenal -> None (Kotlin abort, bukan tap buta).
        assert!(adapter_step_packed("aistudio", "auto_open", "tidak-ada").is_none());
        assert!(adapter_step_packed("aistudio", "lain", "panel").is_none());
        assert!(adapter_step_packed("claude", "auto_open", "panel").is_none());
    }

    #[test]
    fn decide_meneruskan_ke_orkestrator_v0187() {
        let first = |t: &str| t.split('|').next().unwrap().to_string();
        // Panel ketutup, ketuk 1/2 -> ulangi panel; ketuk 2/2 -> abort.
        assert_eq!(
            first(&adapter_decide("aistudio", "auto_open", "panel", "closed", 1)),
            "auto_open_panel"
        );
        let abort = adapter_decide("aistudio", "auto_open", "panel", "closed", 2);
        assert_eq!(first(&abort), "dump_inventory");
        assert!(abort.contains("tidak kebuka sesudah 2 ketuk tombol kanan atas"));
        // Panel kebuka + model sudah Flash Lite -> tutup panel.
        assert_eq!(
            first(&adapter_decide(
                "aistudio",
                "auto_open",
                "panel",
                "open|gemini-3.8-flash-lite-tts",
                1
            )),
            "auto_open_close"
        );
        // Panel kebuka + model lain -> buka picker.
        assert_eq!(
            first(&adapter_decide(
                "aistudio",
                "auto_open",
                "panel",
                "open|gemini-3.8-flash-tts",
                1
            )),
            "auto_open_picker"
        );
        // Picker kebuka -> pilih model; tidak kebuka -> abort.
        assert_eq!(
            first(&adapter_decide("aistudio", "auto_open", "picker", "1", 0)),
            "auto_open_pick"
        );
        assert_eq!(
            first(&adapter_decide("aistudio", "auto_open", "picker", "0", 0)),
            "dump_inventory"
        );
        // Verifikasi pilih: kartu Flash Lite -> tutup panel.
        assert_eq!(
            first(&adapter_decide(
                "aistudio",
                "auto_open",
                "pick_verify",
                "open|gemini-3.8-flash-lite-tts",
                0
            )),
            "auto_open_close"
        );
        assert_eq!(
            first(&adapter_decide(
                "aistudio",
                "auto_open",
                "pick_verify",
                "open|gemini-3.8-flash-tts",
                0
            )),
            "dump_inventory"
        );
        // Langkah tanpa decide (pick / close) + tidak dikenal -> abort jujur.
        assert_eq!(
            first(&adapter_decide("aistudio", "auto_open", "pick", "x", 0)),
            "dump_inventory"
        );
        assert_eq!(
            first(&adapter_decide("aistudio", "auto_open", "close", "x", 0)),
            "dump_inventory"
        );
        let unknown = adapter_decide("aistudio", "auto_open", "tidak-ada", "x", 0);
        assert_eq!(first(&unknown), "dump_inventory");
        assert!(unknown.contains("tidak dikenal"));
    }

    #[test]
    fn adapters_json_daftar() {
        let j = adapters_json();
        assert!(j.contains("\"id\":\"aistudio\""));
        assert!(j.contains("\"site\":\"aistudio.google.com\""));
        assert!(j.contains("\"name\":\"auto_open\""));
        assert!(j.contains("\"entry_step\":\"panel\""));
        for id in ["panel", "picker", "pick", "pick_verify", "close"] {
            assert!(j.contains(&format!("\"id\":\"{}\"", id)), "langkah {} hilang", id);
        }
        // JSON valid.
        let v: serde_json::Value = serde_json::from_str(&j).unwrap();
        assert_eq!(v["adapters"].as_array().unwrap().len(), 1);
    }
}
