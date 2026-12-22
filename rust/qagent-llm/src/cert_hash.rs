//! OpenSSL `X509_NAME_hash`-compatible subject hash for `SSL_CERT_DIR` hashed lookup.
//!
//! Python's `ssl.create_default_context(capath=dir)` uses OpenSSL's hashed directory lookup:
//! a CA certificate is only consulted when a file named `<subject_hash>.<n>` exists, where
//! `<subject_hash>` is the first four bytes (little-endian) of `SHA1(canon_enc)` of the
//! certificate subject. `canon_enc` in OpenSSL 3.x is the DER of the subject `RDNSequence`
//! **without** its outer `SEQUENCE` tag/length, with every attribute value canonicalised by
//! `asn1_string_canon`:
//!
//! - supported ASN.1 string types (`UTF8String`, `PrintableString`, `IA5String`,
//!   `T61String`, `BMPString`, `UniversalString`) are decoded and re-encoded as `UTF8String`;
//! - leading/trailing spaces are removed and runs of inner spaces collapse to one space;
//! - ASCII letters are lowercased (non-ASCII bytes are left unchanged — verified against
//!   OpenSSL 3.5.5: `CN=Ünïcode CA` hashes with only `C`/`A` lowercased);
//! - other attribute types are kept as-is.
//!
//! The values above were verified against `openssl x509 -subject_hash` (OpenSSL 3.5.5) for
//! UTF8String, PrintableString, IA5String, mixed-case, whitespace, multi-RDN and non-ASCII
//! subjects, plus the fixture CA (`CN=qagent-llm-test-ca` → `2bf68920`).

/// OpenSSL `X509_NAME_hash` for a DER certificate, as 8 lowercase hex digits.
pub(crate) fn subject_hash_hex(cert_der: &[u8]) -> Option<String> {
    let content = subject_rdn_sequence_content(cert_der)?;
    let canonical = canonicalize_rdn_sequence(content)?;
    let digest = sha1(&canonical);
    let value = u32::from_le_bytes([digest[0], digest[1], digest[2], digest[3]]);
    Some(format!("{value:08x}"))
}

/// Minimal DER TLV reader: `(tag, value, next_offset)`.
fn read_tlv(data: &[u8], offset: usize) -> Option<(u8, &[u8], usize)> {
    let tag = *data.get(offset)?;
    let first = *data.get(offset + 1)?;
    let (length, header) = if first & 0x80 == 0 {
        (first as usize, 2usize)
    } else {
        let count = (first & 0x7f) as usize;
        // DER: minimal length encoding, up to 4 bytes is enough for certificates we parse.
        if count == 0 || count > 4 {
            return None;
        }
        let mut length = 0usize;
        for index in 0..count {
            length = (length << 8) | *data.get(offset + 2 + index)? as usize;
        }
        (length, 2 + count)
    };
    let start = offset.checked_add(header)?;
    let end = start.checked_add(length)?;
    if end > data.len() {
        return None;
    }
    Some((tag, &data[start..end], end))
}

fn der_length(length: usize) -> Vec<u8> {
    if length < 0x80 {
        vec![length as u8]
    } else {
        let bytes = length.to_be_bytes();
        let first = bytes
            .iter()
            .position(|byte| *byte != 0)
            .unwrap_or(bytes.len() - 1);
        let significant = &bytes[first..];
        let mut out = Vec::with_capacity(1 + significant.len());
        out.push(0x80 | significant.len() as u8);
        out.extend_from_slice(significant);
        out
    }
}

/// Locate the subject `RDNSequence` content inside a DER `Certificate`.
///
/// `Certificate ::= SEQUENCE { tbsCertificate SEQUENCE { [0] version?, serialNumber,
/// signature, issuer, validity, subject, subjectPublicKeyInfo, ... }, ... }`.
fn subject_rdn_sequence_content(cert_der: &[u8]) -> Option<&[u8]> {
    let (tag, certificate, _) = read_tlv(cert_der, 0)?;
    if tag != 0x30 {
        return None;
    }
    let (tag, tbs, _) = read_tlv(certificate, 0)?;
    if tag != 0x30 {
        return None;
    }
    let mut children: Vec<(u8, &[u8])> = Vec::new();
    let mut position = 0usize;
    while position < tbs.len() {
        let (child_tag, child_value, next) = read_tlv(tbs, position)?;
        children.push((child_tag, child_value));
        position = next;
    }
    let index = if children.first().map(|(tag, _)| *tag) == Some(0xA0) {
        5
    } else {
        4
    };
    let (tag, subject) = children.get(index)?;
    if *tag != 0x30 {
        return None;
    }
    Some(subject)
}

/// Re-encode the `RDNSequence` content with OpenSSL's `X509_NAME_canon` value canonicalisation.
fn canonicalize_rdn_sequence(content: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut position = 0usize;
    while position < content.len() {
        let (rdn_tag, rdn_value, next) = read_tlv(content, position)?;
        let mut new_rdn = Vec::new();
        let mut inner = 0usize;
        while inner < rdn_value.len() {
            let (attr_tag, attr_value, attr_next) = read_tlv(rdn_value, inner)?;
            // Attribute ::= SEQUENCE { type OBJECT IDENTIFIER, value ANY }
            let (oid_tag, oid_value, oid_next) = read_tlv(attr_value, 0)?;
            let (value_tag, value_bytes, _) = read_tlv(attr_value, oid_next)?;
            let encoded = match canonical_value(value_tag, value_bytes) {
                Some(canonical) => {
                    let mut attr = Vec::new();
                    attr.push(oid_tag);
                    attr.extend(der_length(oid_value.len()));
                    attr.extend_from_slice(oid_value);
                    attr.extend_from_slice(&canonical);
                    attr
                }
                // Unsupported string type: keep the original attribute bytes.
                None => attr_value.to_vec(),
            };
            new_rdn.push(attr_tag);
            new_rdn.extend(der_length(encoded.len()));
            new_rdn.extend_from_slice(&encoded);
            inner = attr_next;
        }
        out.push(rdn_tag);
        out.extend(der_length(new_rdn.len()));
        out.extend_from_slice(&new_rdn);
        position = next;
    }
    Some(out)
}

/// Canonicalise one attribute value into a DER `UTF8String` (`0x0c`); `None` for non-string
/// types that OpenSSL leaves untouched.
fn canonical_value(tag: u8, value: &[u8]) -> Option<Vec<u8>> {
    let text: String = match tag {
        0x0c => std::str::from_utf8(value).ok()?.to_string(),
        // PrintableString / IA5String are ASCII subsets; invalid bytes fall back to latin-1
        // like OpenSSL's permissive handling.
        0x13 | 0x16 => std::str::from_utf8(value)
            .map(str::to_string)
            .unwrap_or_else(|_| value.iter().map(|byte| *byte as char).collect()),
        // T61String is treated as ISO-8859-1 (OpenSSL's default assumption).
        0x14 => value.iter().map(|byte| *byte as char).collect(),
        0x1e => {
            if !value.len().is_multiple_of(2) {
                return None;
            }
            let (pairs, _) = value.as_chunks::<2>();
            let units: Vec<u16> = pairs.iter().map(|pair| u16::from_be_bytes(*pair)).collect();
            String::from_utf16(&units).ok()?
        }
        0x1c => {
            if !value.len().is_multiple_of(4) {
                return None;
            }
            let (chunks, _) = value.as_chunks::<4>();
            let mut text = String::new();
            for chunk in chunks {
                text.push(char::from_u32(u32::from_be_bytes(*chunk))?);
            }
            text
        }
        _ => return None,
    };
    // OpenSSL `asn1_string_canon`: trim, collapse inner runs of spaces to one, ASCII lowercase.
    let trimmed = text.trim_matches(' ');
    let mut collapsed = String::with_capacity(trimmed.len());
    let mut previous_space = false;
    for ch in trimmed.chars() {
        if ch == ' ' {
            if !previous_space {
                collapsed.push(' ');
            }
            previous_space = true;
        } else {
            collapsed.push(ch);
            previous_space = false;
        }
    }
    let lowered: String = collapsed
        .chars()
        .map(|ch| {
            if ch.is_ascii_uppercase() {
                ch.to_ascii_lowercase()
            } else {
                ch
            }
        })
        .collect();
    let bytes = lowered.as_bytes();
    let mut encoded = Vec::with_capacity(2 + bytes.len());
    encoded.push(0x0c);
    encoded.extend(der_length(bytes.len()));
    encoded.extend_from_slice(bytes);
    Some(encoded)
}

/// Decode a base64 string (whitespace allowed, `=` padding optional).
pub(crate) fn base64_decode(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    let mut buffer = 0u32;
    let mut bits = 0u32;
    for byte in text.bytes() {
        if byte.is_ascii_whitespace() {
            continue;
        }
        if byte == b'=' {
            break;
        }
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        buffer = (buffer << 6) | value as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((buffer >> bits) & 0xff) as u8);
        }
    }
    Some(out)
}

/// SHA-1 (FIPS 180-4), used only for OpenSSL-compatible subject hashes; no external crate so
/// downstream lockfiles do not drift.
fn sha1(data: &[u8]) -> [u8; 20] {
    let mut state: [u32; 5] = [
        0x6745_2301,
        0xEFCD_AB89,
        0x98BA_DCFE,
        0x1032_5476,
        0xC3D2_E1F0,
    ];
    let mut message = data.to_vec();
    let bit_length = (data.len() as u64).wrapping_mul(8);
    message.push(0x80);
    while message.len() % 64 != 56 {
        message.push(0);
    }
    message.extend_from_slice(&bit_length.to_be_bytes());
    let (chunks, _) = message.as_chunks::<64>();
    for chunk in chunks {
        let mut words = [0u32; 80];
        for (index, word) in words.iter_mut().take(16).enumerate() {
            *word = u32::from_be_bytes([
                chunk[index * 4],
                chunk[index * 4 + 1],
                chunk[index * 4 + 2],
                chunk[index * 4 + 3],
            ]);
        }
        for index in 16..80 {
            words[index] =
                (words[index - 3] ^ words[index - 8] ^ words[index - 14] ^ words[index - 16])
                    .rotate_left(1);
        }
        let (mut a, mut b, mut c, mut d, mut e) =
            (state[0], state[1], state[2], state[3], state[4]);
        for (index, word) in words.iter().enumerate() {
            let (f, k) = match index {
                0..=19 => ((b & c) | ((!b) & d), 0x5A82_7999u32),
                20..=39 => (b ^ c ^ d, 0x6ED9_EBA1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1B_BCDC),
                _ => (b ^ c ^ d, 0xCA62_C1D6),
            };
            let temp = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(*word);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = temp;
        }
        state[0] = state[0].wrapping_add(a);
        state[1] = state[1].wrapping_add(b);
        state[2] = state[2].wrapping_add(c);
        state[3] = state[3].wrapping_add(d);
        state[4] = state[4].wrapping_add(e);
    }
    let mut out = [0u8; 20];
    for (index, word) in state.iter().enumerate() {
        out[index * 4..index * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tlv(tag: u8, value: &[u8]) -> Vec<u8> {
        let mut out = vec![tag];
        out.extend(der_length(value.len()));
        out.extend_from_slice(value);
        out
    }

    fn attr(oid: &[u8], tag: u8, value: &[u8]) -> Vec<u8> {
        let mut inner = tlv(0x06, oid);
        inner.extend(tlv(tag, value));
        tlv(0x30, &inner)
    }

    fn rdn(attrs: &[Vec<u8>]) -> Vec<u8> {
        let mut inner = Vec::new();
        for item in attrs {
            inner.extend_from_slice(item);
        }
        tlv(0x31, &inner)
    }

    /// Build a minimal DER Certificate wrapper around a subject RDNSequence; only the
    /// tbsCertificate child layout matters for the hash.
    fn fake_cert(subject: &[u8]) -> Vec<u8> {
        let mut tbs = Vec::new();
        tbs.extend(tlv(0x02, &[1])); // serialNumber
        tbs.extend(tlv(0x30, &[])); // signature
        tbs.extend(tlv(0x30, &[])); // issuer
        tbs.extend(tlv(0x30, &[])); // validity
        tbs.extend(tlv(0x30, subject)); // subject (RDNSequence)
        tbs.extend(tlv(0x30, &[])); // subjectPublicKeyInfo
        let mut cert = Vec::new();
        cert.extend(tlv(0x30, &tbs));
        cert.extend(tlv(0x30, &[])); // signatureAlgorithm
        cert.extend(tlv(0x03, &[0])); // signatureValue (unused)
        tlv(0x30, &cert)
    }

    fn hash_of(subject_rdns: Vec<u8>) -> String {
        let cert = fake_cert(&subject_rdns);
        subject_hash_hex(&cert).expect("subject hash")
    }

    /// The fixture CA (`tests/fixtures/tls/ca.pem`): OpenSSL reports `2bf68920`.
    #[test]
    fn fixture_ca_hash_matches_openssl() {
        let pem = include_str!("../tests/fixtures/tls/ca.pem");
        let base64: String = pem
            .lines()
            .filter(|line| !line.starts_with("-----"))
            .collect();
        let der = base64_decode(&base64).expect("pem base64");
        assert_eq!(subject_hash_hex(&der).as_deref(), Some("2bf68920"));
        // Raw SHA1 of the subject DER content is *not* OpenSSL's hash for this cert.
        assert_ne!(subject_hash_hex(&der).as_deref(), Some("99bed9be"));
    }

    #[test]
    fn canonicalisation_matches_openssl_vectors() {
        // Vectors computed with `openssl x509 -subject_hash` (OpenSSL 3.5.5).
        // CN=Plain CA (UTF8String) / O=Org (UTF8String) / C=US (PrintableString).
        let subject = [
            rdn(&[attr(&[0x55, 0x04, 0x03], 0x0c, b"Plain CA")]),
            rdn(&[attr(&[0x55, 0x04, 0x0a], 0x0c, b"Org")]),
            rdn(&[attr(&[0x55, 0x04, 0x06], 0x13, b"US")]),
        ]
        .concat();
        assert_eq!(hash_of(subject), "7ae74d25");
        // Same subject with PrintableString CN/O: identical hash (types canonicalised to UTF8).
        let subject = [
            rdn(&[attr(&[0x55, 0x04, 0x03], 0x13, b"Plain CA")]),
            rdn(&[attr(&[0x55, 0x04, 0x0a], 0x13, b"Org")]),
            rdn(&[attr(&[0x55, 0x04, 0x06], 0x13, b"US")]),
        ]
        .concat();
        assert_eq!(hash_of(subject), "7ae74d25");
        // Single CN "Plain CA".
        assert_eq!(
            hash_of(rdn(&[attr(&[0x55, 0x04, 0x03], 0x0c, b"Plain CA")])),
            "161a2daa"
        );
        // "/CN=  A   B  /O=Org" -> trim + collapse + lowercase -> "a b", "org".
        let subject = [
            rdn(&[attr(&[0x55, 0x04, 0x03], 0x0c, b"  A   B  ")]),
            rdn(&[attr(&[0x55, 0x04, 0x0a], 0x0c, b"Org")]),
        ]
        .concat();
        assert_eq!(hash_of(subject), "b8936f12");
        // ASCII lowercase only: "Ünïcode CA/O=Org" -> "ünïcode ca", "org" (the UTF-8 bytes of
        // Ü/ï are left unchanged; OpenSSL 3.5.5 reports 88bf398a for this subject).
        let subject = [
            rdn(&[attr(&[0x55, 0x04, 0x03], 0x0c, "Ünïcode CA".as_bytes())]),
            rdn(&[attr(&[0x55, 0x04, 0x0a], 0x0c, b"Org")]),
        ]
        .concat();
        assert_eq!(hash_of(subject), "88bf398a");
        // IA5String emailAddress is converted to UTF8String and lowercased.
        let subject = [
            rdn(&[attr(&[0x55, 0x04, 0x03], 0x0c, b"Plain CA")]),
            rdn(&[attr(
                &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x09, 0x01],
                0x16,
                b"A@B.COM",
            )]),
        ]
        .concat();
        assert_eq!(hash_of(subject), "43dbd097");
        // "A+O=B" single CN, lowercased.
        assert_eq!(
            hash_of(rdn(&[attr(&[0x55, 0x04, 0x03], 0x0c, b"A+O=B")])),
            "b64c6ffd"
        );
        // "  Trailing   Spaces  " -> "trailing spaces".
        assert_eq!(
            hash_of(rdn(&[attr(
                &[0x55, 0x04, 0x03],
                0x0c,
                b"  Trailing   Spaces  "
            )])),
            "d46b6915"
        );
    }

    #[test]
    fn malformed_inputs_are_rejected() {
        assert!(subject_hash_hex(b"").is_none());
        assert!(subject_hash_hex(b"not a certificate").is_none());
        // Truncated DER: claim a longer subject than present.
        assert!(subject_hash_hex(&[0x30, 0x82, 0x01, 0x00]).is_none());
        // Valid outer SEQUENCE but missing subject child.
        assert!(subject_hash_hex(&tlv(0x30, &tlv(0x30, &tlv(0x02, &[1])))).is_none());
    }

    #[test]
    fn sha1_and_base64_vectors() {
        // FIPS 180-4 / RFC 3174 vectors.
        assert_eq!(
            sha1(b"abc")
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>(),
            "a9993e364706816aba3e25717850c26c9cd0d89d"
        );
        assert_eq!(
            sha1(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq")
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>(),
            "84983e441c3bd26ebaae4aa1f95129e5e54670f1"
        );
        assert_eq!(
            base64_decode("dXNlcjpwYXNz").as_deref(),
            Some(&b"user:pass"[..])
        );
        assert_eq!(base64_decode("dQ==").as_deref(), Some(&b"u"[..]));
        assert_eq!(base64_decode("YWI=").as_deref(), Some(&b"ab"[..]));
        assert!(base64_decode("not base64!").is_none());
    }
}
