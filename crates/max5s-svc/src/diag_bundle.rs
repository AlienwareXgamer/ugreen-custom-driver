use crate::drift_guard::audit_stack;
use max5s_ipc::StateJournal;
use std::path::Path;

pub fn redact_pii(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;

    // Scrub C:\Users\<name>
    while let Some(idx) = rest.find(r"C:\Users\") {
        out.push_str(&rest[..idx]);
        out.push_str(r"C:\Users\<REDACTED>");
        let after = &rest[idx + r"C:\Users\".len()..];
        let end = after
            .find(['\\', '/', '"', ' ', '\n', '\r'])
            .unwrap_or(after.len());
        rest = &after[end..];
    }
    out.push_str(rest);

    // Scrub MAC addresses (XX:XX:XX:XX:XX:XX -> XX:XX:XX:**:**:**)
    let bytes = out.as_bytes().to_vec();
    let mut mac_out = String::with_capacity(out.len());
    let mut i = 0;
    while i < bytes.len() {
        if i + 17 <= bytes.len()
            && is_mac(&bytes[i..i + 17])
            && let Ok(prefix) = std::str::from_utf8(&bytes[i..i + 8])
        {
            mac_out.push_str(prefix);
            mac_out.push_str(":**:**:**");
            i += 17;
            continue;
        }
        mac_out.push(bytes[i] as char);
        i += 1;
    }

    // Scrub IPv4 addresses
    let mut final_out = String::with_capacity(mac_out.len());
    for token in mac_out.split_inclusive(|c: char| c.is_whitespace() || c == '"' || c == ',') {
        let trimmed = token.trim_end_matches(|c: char| c.is_whitespace() || c == '"' || c == ',');
        if is_ipv4(trimmed) {
            final_out.push_str("<REDACTED_IP>");
            final_out.push_str(&token[trimmed.len()..]);
        } else {
            final_out.push_str(token);
        }
    }
    final_out
}

fn is_mac(b: &[u8]) -> bool {
    b.len() == 17
        && b[2] == b':'
        && b[5] == b':'
        && b[8] == b':'
        && b[11] == b':'
        && b[14] == b':'
        && b.iter().enumerate().all(|(idx, &c)| {
            if idx == 2 || idx == 5 || idx == 8 || idx == 11 || idx == 14 {
                true
            } else {
                c.is_ascii_hexdigit()
            }
        })
}

fn is_ipv4(s: &str) -> bool {
    let parts: Vec<&str> = s.split('.').collect();
    parts.len() == 4 && parts.iter().all(|p| p.parse::<u8>().is_ok())
}

pub fn export_sanitized_diagnostics(out_path: &Path, journal_path: &Path) -> Result<(), String> {
    let journal = StateJournal::load(journal_path).map_err(|e| e.to_string())?;
    let report = audit_stack(
        Path::new(r"C:\Program Files\Max5sStudio\max5s_eq_apo.dll"),
        &journal,
    );
    let raw = serde_json::to_string_pretty(&serde_json::json!({
        "journal": journal,
        "drift_report": report,
    }))
    .map_err(|e| e.to_string())?;
    let sanitized = redact_pii(&raw);
    std::fs::write(out_path, sanitized).map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redact_pii_scrubs_user_mac_and_ip() {
        let raw = r"Path C:\Users\franc\Desktop\log.txt MAC EC:1A:C3:03:BC:4A IP 192.168.1.42";
        let scrubbed = redact_pii(raw);
        assert!(!scrubbed.contains("franc"));
        assert!(!scrubbed.contains("03:BC:4A"));
        assert!(!scrubbed.contains("192.168.1.42"));
        assert!(scrubbed.contains(r"C:\Users\<REDACTED>"));
        assert!(scrubbed.contains("EC:1A:C3:**:**:**"));
        assert!(scrubbed.contains("<REDACTED_IP>"));
    }
}
