//! The keys of addresses and domains, written the same way by every Mac
//! (`synchronisation-configuration.md`, section 4, "Règles du format"):
//! lower case, internationalized domains in Unicode NFC, never in punycode.
//!
//! Without this, `Info@Banque.example` and `info@banque.example`, or
//! `xn--caf-dma.example` and `café.example`, would be two entries, and
//! two decisions for one sender. The database keeps its addresses as the
//! ingestion writes them; only the format is normalized, on the way in and
//! on the way out.

use unicode_normalization::UnicodeNormalization;

/// A domain: trimmed, without a single leading `@` or trailing `.`, punycode
/// labels decoded, lower case, NFC.
pub fn domain(d: &str) -> String {
    let d = d.trim();
    let d = d.strip_prefix('@').unwrap_or(d);
    domain_part(d)
}

/// Normalizes a domain without trimming spaces or stripping `@`: used for
/// the domain half of an address so `"user@   banque.example"` or
/// `"user@@banque.example"` is not silently turned into a valid address.
fn domain_part(d: &str) -> String {
    let d = d.strip_suffix('.').unwrap_or(d);
    // UTS 46 (`idna`) decodes the `xn--` labels and maps case. A label it
    // refuses (a broken punycode) is kept as written: the checks then
    // refuse the domain, which is better than guessing.
    let (unicode, result) = idna::domain_to_unicode(d);
    let d = if result.is_ok() { unicode } else { d.to_string() };
    d.to_lowercase().nfc().collect()
}

/// An address: the local part in lower case and NFC, the domain as
/// [`domain_part`]. The last `@` splits them; without one, the text is only
/// lowered (and refused later by the checks).
pub fn address(a: &str) -> String {
    let a = a.trim();
    match a.rsplit_once('@') {
        Some((local, d)) => {
            let local: String = local.to_lowercase().nfc().collect();
            format!("{local}@{}", domain_part(d))
        }
        None => a.to_lowercase().nfc().collect(),
    }
}

/// A domain in ASCII, its Unicode labels in punycode (`xn--…`): how most
/// mail headers write it, and so how the ingestion often stored it. A
/// received key is looked up in both forms.
pub fn domain_ascii(d: &str) -> String {
    let d = domain(d);
    idna::domain_to_ascii(&d).unwrap_or(d)
}

/// An address with its domain in ASCII ([`domain_ascii`]).
pub fn address_ascii(a: &str) -> String {
    let a = address(a);
    match a.rsplit_once('@') {
        Some((local, d)) => format!("{local}@{}", domain_ascii(d)),
        None => a,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn domains_are_unicode_lower_case_nfc() {
        assert_eq!(domain(" @Banque.Example. "), "banque.example");
        assert_eq!(domain("xn--caf-dma.example"), "café.example");
        // "e" followed by a combining acute accent, composed by NFC.
        assert_eq!(domain("cafe\u{301}.example"), "café.example");
        assert_eq!(domain("CAFÉ.example"), "café.example");
    }

    #[test]
    fn addresses_lower_both_parts() {
        assert_eq!(address("Info@XN--CAF-DMA.example"), "info@café.example");
        assert_eq!(address("Zoé@Example.org"), "zoé@example.org");
        assert_eq!(address("no-at-sign"), "no-at-sign");
        assert_eq!(address_ascii("Info@Café.example"), "info@xn--caf-dma.example");
        assert_eq!(domain_ascii("banque.example"), "banque.example");
    }
}
