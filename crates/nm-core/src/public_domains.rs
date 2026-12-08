//! The public mail domains (`domaines-publics.md`): webmail providers and
//! ISPs, where anybody can open an address. A screening rule on such a
//! domain would approve or ban millions of strangers at once, so the core
//! refuses one; the sender kind heuristic also reads the list
//! (`expediteurs.md`).
//!
//! The list lives in `data/public-domains/public-domains.txt`, embedded in
//! the binary at build time: no file to find at run time.

use std::collections::HashSet;
use std::sync::OnceLock;

/// The list, built once, at the first use.
///
/// Rust note: `OnceLock` holds a value computed at most once, by the first
/// thread that asks; the others wait for it, then share it.
fn public_domains() -> &'static HashSet<&'static str> {
    static SET: OnceLock<HashSet<&'static str>> = OnceLock::new();
    SET.get_or_init(|| {
        include_str!("../../../data/public-domains/public-domains.txt")
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
            .collect()
    })
}

/// Whether `domain` itself is in the list (case and trailing dot ignored).
pub fn is_public_domain(domain: &str) -> bool {
    public_domains().contains(domain.trim().trim_end_matches('.').to_ascii_lowercase().as_str())
}

/// Whether `domain` or one of its parents is in the list: `mail.orange.fr`
/// is public because `orange.fr` is, or a subdomain would get around the
/// list (`domaines-publics.md`, "Règles d'usage"). This is the test a
/// domain rule goes through.
pub fn is_public_domain_or_subdomain(domain: &str) -> bool {
    let domain = domain.trim().trim_end_matches('.').to_ascii_lowercase();
    let mut rest = domain.as_str();
    loop {
        if public_domains().contains(rest) {
            return true;
        }
        match rest.split_once('.') {
            Some((_, parent)) => rest = parent,
            None => return false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subdomains_of_a_public_domain_are_public() {
        assert!(is_public_domain("Free.FR"));
        assert!(is_public_domain("gmail.com."));
        assert!(is_public_domain_or_subdomain("gmail.com"));
        assert!(is_public_domain_or_subdomain("mail.orange.fr"));
        assert!(is_public_domain_or_subdomain("a.b.gmail.com."));
        assert!(!is_public_domain_or_subdomain("acme.example"));
        assert!(!is_public_domain_or_subdomain("gmail.com.example"));
        assert!(!is_public_domain_or_subdomain("notgmail.com"));
        assert!(!is_public_domain_or_subdomain("myorange.fr"));
        assert!(!is_public_domain_or_subdomain(""));
        assert!(!is_public_domain_or_subdomain("com"));
    }
}
