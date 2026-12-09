//! The terminal's escape sequences the TUI writes itself: OSC 52, the
//! clipboard of the terminal client (section 9: over SSH, copying goes
//! through it, when the terminal accepts it — one that does not ignores the
//! sequence). Locally, `pbcopy` is used instead.

/// Maximum raw byte length encoded into an OSC 52 payload (~100 kB base64,
/// the common limit of xterm, iTerm2, tmux and Kitty).
pub const MAX_OSC52_BYTES: usize = 74_994;

/// Base64 with the standard alphabet, as OSC 52 expects for the `c`
/// clipboard. Written here: it is fifteen lines, and the TUI has no base64
/// crate for one call.
pub fn base64(data: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity((data.len() + 2) / 3 * 4);
    for chunk in data.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = *chunk.get(1).unwrap_or(&0) as u32;
        let b2 = *chunk.get(2).unwrap_or(&0) as u32;
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(ALPHABET[(n >> 18) as usize & 63] as char);
        out.push(ALPHABET[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 { ALPHABET[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if chunk.len() > 2 { ALPHABET[n as usize & 63] as char } else { '=' });
    }
    out
}

/// The OSC 52 sequence that sets the clipboard of the terminal client to
/// `text`: `ESC ] 52 ; c ; <base64> BEL`. Truncates on a UTF-8 boundary above
/// [`MAX_OSC52_BYTES`] so oversized copies do not choke terminals with a
/// 100 kB OSC limit.
pub fn osc52_clipboard(text: &str) -> Vec<u8> {
    let mut end = text.len().min(MAX_OSC52_BYTES);
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    let mut out = b"\x1b]52;c;".to_vec();
    out.extend_from_slice(base64(&text.as_bytes()[..end]).as_bytes());
    out.push(0x07);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_matches_the_standard_alphabet() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foob"), "Zm9vYg==");
        assert_eq!(base64(b"fooba"), "Zm9vYmE=");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
        assert_eq!(base64(b"alice@example.org"), "YWxpY2VAZXhhbXBsZS5vcmc=");
    }

    #[test]
    fn osc52_wraps_and_caps_the_base64_payload() {
        let seq = osc52_clipboard("hi");
        assert_eq!(seq, b"\x1b]52;c;aGk=\x07".to_vec());
        let big = "é".repeat(MAX_OSC52_BYTES);
        let capped = osc52_clipboard(&big);
        assert!(capped.len() <= 8 + (MAX_OSC52_BYTES + 2) / 3 * 4);
    }
}
