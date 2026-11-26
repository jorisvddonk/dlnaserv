use std::net::{IpAddr, UdpSocket};

/// FNV-1a is small, stable across Rust versions, and good enough for deriving
/// a device UUID from a name + directory path.
fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for byte in bytes {
        hash ^= *byte as u64;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

/// Build a stable UUID from a seed so the device shows up with the same
/// identity across restarts.
pub fn make_uuid(seed: &str) -> String {
    let a = fnv1a64(seed.as_bytes());
    let b = fnv1a64(format!("{seed}\u{1}").as_bytes());

    format!(
        "{:08x}-{:04x}-4{:03x}-{:04x}-{:012x}",
        (a >> 32) as u32,
        ((a >> 16) & 0xffff) as u16,
        (a & 0x0fff) as u16,
        (((b >> 48) as u16) & 0x3fff) | 0x8000,
        b & 0xffff_ffff_ffff
    )
}

/// Best-effort detection of the LAN address used for the default route.
pub fn local_ip() -> Option<IpAddr> {
    let sock = UdpSocket::bind("0.0.0.0:0").ok()?;
    // Connecting a UDP socket does not send anything; it just asks the OS
    // which local address would be used to reach the internet.
    sock.connect("8.8.8.8:80").ok()?;
    Some(sock.local_addr().ok()?.ip())
}

pub fn server_string() -> String {
    format!(
        "{}/1.0 UPnP/1.0 DLNADOC/1.50 dlnaserv/{}",
        std::env::consts::OS,
        env!("CARGO_PKG_VERSION")
    )
}

pub fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

pub fn hex_decode(s: &str) -> Option<Vec<u8>> {
    if !s.len().is_multiple_of(2) {
        return None;
    }
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len() / 2);
    for pair in bytes.as_chunks::<2>().0 {
        let hi = (pair[0] as char).to_digit(16)?;
        let lo = (pair[1] as char).to_digit(16)?;
        out.push(((hi << 4) | lo) as u8);
    }
    Some(out)
}

pub fn xml_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c if c.is_control() => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

pub fn xml_unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        if let Some(end) = rest.find(';') {
            let ent = &rest[1..end];
            let replaced = match ent {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                _ if ent.starts_with("#x") || ent.starts_with("#X") => {
                    u32::from_str_radix(&ent[2..], 16)
                        .ok()
                        .and_then(char::from_u32)
                }
                _ if ent.starts_with('#') => ent[1..].parse::<u32>().ok().and_then(char::from_u32),
                _ => None,
            };
            if let Some(c) = replaced {
                out.push(c);
                rest = &rest[end + 1..];
                continue;
            }
        }
        out.push('&');
        rest = &rest[1..];
    }
    out.push_str(rest);
    out
}

/// Extract the text of the first XML element whose local name matches `name`.
/// This is deliberately small: SOAP requests only carry a handful of scalar
/// arguments and using a full XML stack here would not buy us anything.
pub fn extract_tag_text(body: &str, name: &str) -> Option<String> {
    for part in body.split('<').skip(1) {
        let Some(gt) = part.find('>') else { continue };
        let tag = part[..gt].trim();
        if tag.starts_with('/') || tag.starts_with('?') || tag.starts_with('!') {
            continue;
        }
        let name_part = tag.split_whitespace().next().unwrap_or("");
        let local = name_part.rsplit(':').next().unwrap_or(name_part);
        if local.eq_ignore_ascii_case(name) {
            let rest = &part[gt + 1..];
            let value = match rest.find('<') {
                Some(i) => &rest[..i],
                None => rest,
            };
            return Some(xml_unescape(value.trim()));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uuid_is_stable_and_formatted() {
        let a = make_uuid("hello");
        let b = make_uuid("hello");
        let c = make_uuid("world");
        assert_eq!(a, b);
        assert_ne!(a, c);
        assert_eq!(a.len(), 36);
        let groups: Vec<usize> = a.split('-').map(|g| g.len()).collect();
        assert_eq!(groups, vec![8, 4, 4, 4, 12]);
    }

    #[test]
    fn hex_roundtrip() {
        let raw = b"Movies/a file \xc3\xa9.mp4";
        let encoded = hex_encode(raw);
        assert_eq!(hex_decode(&encoded).unwrap(), raw);
        assert!(hex_decode("abc").is_none());
        assert!(hex_decode("zz").is_none());
    }

    #[test]
    fn xml_escapes_and_unescapes() {
        let raw = "a & b < c > \"d\" 'e'";
        let escaped = xml_escape(raw);
        assert_eq!(escaped, "a &amp; b &lt; c &gt; &quot;d&quot; &apos;e&apos;");
        assert_eq!(xml_unescape(&escaped), raw);
        assert_eq!(xml_unescape("&#65;&#x42;"), "AB");
    }

    #[test]
    fn extracts_soap_arguments() {
        let body = r#"<s:Envelope><s:Body><u:Browse xmlns:u="x">
            <ObjectID>d4142</ObjectID>
            <BrowseFlag>BrowseDirectChildren</BrowseFlag>
            <StartingIndex>20</StartingIndex>
            <RequestedCount>10</RequestedCount>
        </u:Browse></s:Body></s:Envelope>"#;
        assert_eq!(extract_tag_text(body, "ObjectID").as_deref(), Some("d4142"));
        assert_eq!(
            extract_tag_text(body, "BrowseFlag").as_deref(),
            Some("BrowseDirectChildren")
        );
        assert_eq!(
            extract_tag_text(body, "StartingIndex").as_deref(),
            Some("20")
        );
        assert_eq!(extract_tag_text(body, "Missing"), None);
    }
}
