//! Pembantu JSON + string yang meniru semantik org.json dan Kotlin/Java
//! persis — cermin `ApiServer.kt` + `FileStore.kt`.
//!
//! Dipakai modul `api_http` / `api_routes` / `file_store` supaya perilaku
//! Rust identik dengan Kotlin, termasuk sudut-sudutnya:
//! - `optString` org.json: String -> dirinya; Number/Bool -> toString();
//!   null / Object / Array -> default ("").
//! - `optInt`/`optLong`: Number -> intValue/longValue (trunkasi, saturasi
//!   seperti Java); String -> parse ketat (tanpa spasi); selain itu default.
//! - `optBoolean`: Bool -> nilai; String -> "true" tanpa peduli huruf;
//!   selain itu default.
//! - `String.isBlank()` Kotlin = kosong atau semua `Character.isWhitespace`
//!   Java (BUKAN Unicode White_Space Rust — Java TIDAK menganggap
//!   non-breaking space U+00A0/U+2007/U+202F sebagai whitespace).
//! - `String.trim()` Kotlin = buang karakter berkode <= U+0020 di kedua
//!   ujung (BUKAN trim Unicode Rust).
//! - `String.length` Kotlin = jumlah unit UTF-16 (emoji = 2), bukan
//!   jumlah char Rust maupun byte.
//! - `URLDecoder.decode` Java: '+' -> spasi, %XX -> byte (UTF-8, byte
//!   rusak -> U+FFFD); '%' tidak diikuti 2 digit hex -> error.
//! - `URLEncoder.encode` Java: alfanumerik + `.` `-` `*` `_` utuh;
//!   spasi -> '+'; sisanya %XX hex huruf besar.

use serde_json::Value;

/// `optString(key, "")` org.json.
pub fn opt_string(obj: &Value, key: &str) -> String {
    opt_string_default(obj, key, "")
}

/// `optString(key, default)` org.json.
pub fn opt_string_default(obj: &Value, key: &str, default: &str) -> String {
    match obj.get(key) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::Bool(b)) => b.to_string(),
        _ => default.to_string(),
    }
}

/// `optString(index, fallback)` org.json untuk elemen array.
pub fn array_opt_string(arr: &[Value], index: usize, fallback: &str) -> String {
    match arr.get(index) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::Bool(b)) => b.to_string(),
        _ => fallback.to_string(),
    }
}

/// `optInt(key, default)` org.json — kembalikan i32 seperti Kotlin Int.
pub fn opt_int(obj: &Value, key: &str, default: i32) -> i32 {
    match obj.get(key) {
        Some(Value::Number(n)) => number_to_i32(n),
        Some(Value::String(s)) => parse_i32_strict(s).unwrap_or(default),
        _ => default,
    }
}

/// `optLong(key, default)` org.json.
pub fn opt_long(obj: &Value, key: &str, default: i64) -> i64 {
    match obj.get(key) {
        Some(Value::Number(n)) => number_to_i64(n),
        Some(Value::String(s)) => parse_i64_strict(s).unwrap_or(default),
        _ => default,
    }
}

/// `optBoolean(key, default)` org.json.
pub fn opt_bool(obj: &Value, key: &str, default: bool) -> bool {
    match obj.get(key) {
        Some(Value::Bool(b)) => *b,
        Some(Value::String(s)) => s.eq_ignore_ascii_case("true"),
        _ => default,
    }
}

/// `optJSONArray(key)` org.json — Some hanya bila nilainya array.
pub fn opt_array<'a>(obj: &'a Value, key: &str) -> Option<&'a Vec<Value>> {
    match obj.get(key) {
        Some(Value::Array(a)) => Some(a),
        _ => None,
    }
}

/// `has(key)` org.json — true bila kunci ada (walau nilainya null).
pub fn has_key(obj: &Value, key: &str) -> bool {
    match obj {
        Value::Object(m) => m.contains_key(key),
        _ => false,
    }
}

/// `Number.intValue()` Java: trunkasi ke nol, saturasi ke i32.
fn number_to_i32(n: &serde_json::Number) -> i32 {
    if let Some(v) = n.as_i64() {
        v as i32
    } else if let Some(v) = n.as_u64() {
        v as i32
    } else if let Some(v) = n.as_f64() {
        v as i32
    } else {
        0
    }
}

/// `Number.longValue()` Java: trunkasi ke nol, saturasi ke i64.
fn number_to_i64(n: &serde_json::Number) -> i64 {
    if let Some(v) = n.as_i64() {
        v
    } else if let Some(v) = n.as_u64() {
        v as i64
    } else if let Some(v) = n.as_f64() {
        v as i64
    } else {
        0
    }
}

/// `Integer.parseInt` Java: tanda opsional + digit saja, tanpa spasi;
/// gagal (termasuk overflow) -> None.
fn parse_i32_strict(s: &str) -> Option<i32> {
    if s.is_empty() {
        return None;
    }
    let digits = s.strip_prefix(['+', '-']).unwrap_or(s);
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse::<i32>().ok()
}

/// `Long.parseLong` Java — sama ketatnya, rentang i64.
fn parse_i64_strict(s: &str) -> Option<i64> {
    if s.is_empty() {
        return None;
    }
    let digits = s.strip_prefix(['+', '-']).unwrap_or(s);
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse::<i64>().ok()
}

/// `Character.isWhitespace` Java — daftar persis dari javadoc
/// (non-breaking space U+00A0/U+2007/U+202F BUKAN whitespace di Java).
pub fn is_java_whitespace(c: char) -> bool {
    matches!(c,
        '\u{0009}'..='\u{000D}'
        | ' '
        | '\u{001C}'..='\u{001F}'
        | '\u{0085}'
        | '\u{1680}'
        | '\u{2000}'..='\u{200A}'
        | '\u{2028}'
        | '\u{2029}'
        | '\u{3000}')
}

/// `String.isBlank()` Kotlin.
pub fn is_blank_java(s: &str) -> bool {
    s.chars().all(is_java_whitespace)
}

/// `String.trim()` Kotlin — buang karakter berkode <= U+0020 di kedua ujung.
pub fn kotlin_trim(s: &str) -> &str {
    s.trim_matches(|c: char| (c as u32) <= 0x20)
}

/// `String.length` Kotlin — jumlah unit UTF-16.
pub fn utf16_len(s: &str) -> usize {
    s.encode_utf16().count()
}

/// Galat decode URL: '%' tidak diikuti 2 digit hex (Java melempar
/// IllegalArgumentException; `handle()` menangkapnya -> 500).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UrlDecodeError;

/// Dekode `application/x-www-form-urlencoded` seperti
/// `URLDecoder.decode(s, "UTF-8")` Java: '+' -> spasi, %XX -> byte,
/// byte UTF-8 rusak -> U+FFFD; '%' tidak diikuti 2 digit hex -> Err.
pub fn url_decode(s: &str) -> Result<String, UrlDecodeError> {
    let bytes = s.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' => {
                if i + 2 >= bytes.len() {
                    return Err(UrlDecodeError);
                }
                let h = hex_val(bytes[i + 1]).ok_or(UrlDecodeError)?;
                let l = hex_val(bytes[i + 2]).ok_or(UrlDecodeError)?;
                out.push((h << 4) | l);
                i += 3;
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    Ok(String::from_utf8_lossy(&out).into_owned())
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Encode seperti `URLEncoder.encode(s, "UTF-8")` Java: alfanumerik +
/// `.` `-` `*` `_` utuh; spasi -> '+'; sisanya %XX hex huruf besar.
/// (Pemanggil /download mengganti '+' -> "%20" sendiri, seperti Kotlin.)
pub fn url_encode_form(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for &b in s.as_bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'.' | b'-' | b'*' | b'_' => {
                out.push(b as char)
            }
            b' ' => out.push('+'),
            _ => {
                out.push('%');
                out.push_str(&format!("{:02X}", b));
            }
        }
    }
    out
}

/// Host dari URL seperti `android.net.Uri.parse(url).host` — "" bila
/// tidak ada (tanpa userinfo/port; port hanya dipotong bila sesudah ':'
/// terakhir hanya digit — cukup untuk host yang dipakai app ini).
pub fn uri_host(url: &str) -> String {
    let after_scheme = match url.find("://") {
        Some(i) => &url[i + 3..],
        None => return String::new(),
    };
    let end = after_scheme
        .find(['/', '?', '#'])
        .unwrap_or(after_scheme.len());
    let mut authority = &after_scheme[..end];
    if let Some(at) = authority.rfind('@') {
        authority = &authority[at + 1..];
    }
    // [IPv6] — pertahankan kurungnya, potong port sesudah ']'.
    if let Some(stripped) = authority.strip_prefix('[') {
        return match stripped.find(']') {
            Some(close) => format!("[{}]", &stripped[..close]),
            None => authority.to_string(),
        };
    }
    if let Some(colon) = authority.rfind(':') {
        let port_part = &authority[colon + 1..];
        if port_part.is_empty() || port_part.bytes().all(|b| b.is_ascii_digit()) {
            return authority[..colon].to_string();
        }
    }
    authority.to_string()
}

/// Format angka desimal gaya `String.format("%.Nf")` Java: pembulatan
/// HALF-UP (bukan half-even Rust) + pemisah desimal dari locale perangkat.
pub fn java_format_fixed(value: f64, decimals: usize, sep: char) -> String {
    let neg = value < 0.0;
    let v = value.abs();
    let factor = 10f64.powi(decimals as i32);
    // +0.5 lalu floor = half-up untuk nilai non-negatif; skala kecil
    // (<= 2 desimal) aman dari galat biner untuk nilai yang dipakai app.
    let scaled = ((v * factor) + 0.5).floor() as u64;
    let int_part = scaled / (factor as u64);
    let frac_part = scaled % (factor as u64);
    let mut s = String::new();
    if neg {
        s.push('-');
    }
    s.push_str(&int_part.to_string());
    if decimals > 0 {
        s.push(sep);
        s.push_str(&format!("{:0>width$}", frac_part, width = decimals));
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn opt_string_semantik_org_json() {
        let o = json!({"a": "x", "b": 12, "c": true, "d": null, "e": {"k": 1}, "f": [1], "g": 1.5});
        assert_eq!(opt_string(&o, "a"), "x");
        assert_eq!(opt_string(&o, "b"), "12");
        assert_eq!(opt_string(&o, "c"), "true");
        assert_eq!(opt_string(&o, "d"), "");
        assert_eq!(opt_string(&o, "e"), "");
        assert_eq!(opt_string(&o, "f"), "");
        assert_eq!(opt_string(&o, "g"), "1.5");
        assert_eq!(opt_string(&o, "hilang"), "");
    }

    #[test]
    fn opt_int_semantik_org_json() {
        let o = json!({"a": 7, "b": "42", "c": "xx", "d": 3.9, "e": true, "f": 3000000000i64});
        assert_eq!(opt_int(&o, "a", -1), 7);
        assert_eq!(opt_int(&o, "b", -1), 42);
        assert_eq!(opt_int(&o, "c", -1), -1);
        assert_eq!(opt_int(&o, "d", -1), 3);
        assert_eq!(opt_int(&o, "e", -1), -1);
        assert_eq!(opt_int(&o, "f", -1), 3000000000i64 as i32);
        assert_eq!(opt_int(&o, "hilang", -1), -1);
    }

    #[test]
    fn opt_long_dan_bool() {
        let o = json!({"a": 5000000000i64, "b": "77", "c": "TRUE", "d": "ya", "e": 1});
        assert_eq!(opt_long(&o, "a", -1), 5_000_000_000);
        assert_eq!(opt_long(&o, "b", -1), 77);
        assert!(opt_bool(&o, "c", false));
        assert!(!opt_bool(&o, "d", false));
        assert!(!opt_bool(&o, "e", false));
    }

    #[test]
    fn is_blank_java_beda_dengan_rust_untuk_nbsp() {
        assert!(is_blank_java(""));
        assert!(is_blank_java("  \n\t "));
        assert!(!is_blank_java(" a "));
        // Non-breaking space: whitespace di Rust, BUKAN di Java.
        assert!(!is_blank_java("\u{00A0}"));
        assert!("\u{00A0}".chars().all(|c| c.is_whitespace()));
    }

    #[test]
    fn kotlin_trim_hanya_kode_sampai_spasi() {
        assert_eq!(kotlin_trim("  x  "), "x");
        assert_eq!(kotlin_trim("\t\nx\r\n"), "x");
        // NBSP tidak di-trim Kotlin (kode 0xA0 > 0x20).
        assert_eq!(kotlin_trim("\u{00A0}x\u{00A0}"), "\u{00A0}x\u{00A0}");
        assert_eq!(kotlin_trim(""), "");
    }

    #[test]
    fn utf16_len_emoji_dua() {
        assert_eq!(utf16_len("abc"), 3);
        assert_eq!(utf16_len("a\u{1F600}b"), 4);
        assert_eq!(utf16_len(""), 0);
    }

    #[test]
    fn url_decode_semantik_java() {
        assert_eq!(url_decode("a+b").unwrap(), "a b");
        assert_eq!(url_decode("a%20b%2Fc").unwrap(), "a b/c");
        assert_eq!(url_decode("%C3%A9").unwrap(), "é");
        assert_eq!(url_decode("x%").unwrap_err(), UrlDecodeError);
        assert_eq!(url_decode("x%2").unwrap_err(), UrlDecodeError);
        assert_eq!(url_decode("x%zz").unwrap_err(), UrlDecodeError);
        // Byte UTF-8 rusak -> U+FFFD seperti konstruktor String Java.
        assert_eq!(url_decode("%FF").unwrap(), "\u{FFFD}");
    }

    #[test]
    fn url_encode_form_semantik_java() {
        assert_eq!(url_encode_form("a b"), "a+b");
        assert_eq!(url_encode_form("a/b?c=d&e"), "a%2Fb%3Fc%3Dd%26e");
        assert_eq!(url_encode_form("a.b-c*d_e"), "a.b-c*d_e");
        assert_eq!(url_encode_form("é"), "%C3%A9");
    }

    #[test]
    fn uri_host_cermin_android() {
        assert_eq!(uri_host("https://claude.ai/chat/abc"), "claude.ai");
        assert_eq!(
            uri_host("https://aistudio.google.com:443/x"),
            "aistudio.google.com"
        );
        assert_eq!(
            uri_host("https://user:pw@studio.youtube.com/x"),
            "studio.youtube.com"
        );
        assert_eq!(uri_host("https://claude.ai"), "claude.ai");
        assert_eq!(uri_host("bukan-url"), "");
        assert_eq!(uri_host("https:///x"), "");
        assert_eq!(uri_host("https://[::1]:8080/x"), "[::1]");
    }

    #[test]
    fn java_format_fixed_half_up() {
        assert_eq!(java_format_fixed(2.25, 1, '.'), "2.3");
        assert_eq!(java_format_fixed(2.24, 1, '.'), "2.2");
        assert_eq!(java_format_fixed(1.5, 1, ','), "1,5");
        assert_eq!(java_format_fixed(1023.0 / 1024.0, 1, '.'), "1.0");
        assert_eq!(
            java_format_fixed(123456789.0 / (1024.0 * 1024.0 * 1024.0), 2, '.'),
            "0.11"
        );
        assert_eq!(java_format_fixed(500.0, 1, '.'), "500.0");
    }
}
