//! Bodies as viewers read them: decoded from their `Content-Encoding` (gzip, deflate, br, zstd). The proxy keeps
//! and replays the bytes as sent; decoding happens when a body is shown, so what an agent reads — and the secret
//! masking applied to it (D-39) — is the actual content, not compressed bytes it could decode itself.

use std::io::Read;

/// The decoded body, at most `limit` bytes; `None` when an encoding is unknown or nothing decodes (the caller then
/// shows the bytes as captured). A body cut short (captured past its size limit) decodes as far as it goes.
pub(crate) fn decode(encodings: &str, bytes: &[u8], limit: usize) -> Option<Vec<u8>> {
    let layers: Vec<String> = encodings
        .split(',')
        .map(|e| e.trim().to_ascii_lowercase())
        .filter(|e| !e.is_empty() && e != "identity")
        .collect();
    if layers.is_empty() {
        return None;
    }
    let mut data = bytes.to_vec();
    // Applied in the order listed: undone last first.
    for layer in layers.iter().rev() {
        let src: &[u8] = &data;
        let reader: Box<dyn Read + '_> = match layer.as_str() {
            "gzip" | "x-gzip" => Box::new(flate2::read::MultiGzDecoder::new(src)),
            // "deflate" is zlib-wrapped by the standard; some servers send it raw.
            "deflate" if src.first().is_some_and(|b| b & 0x0f == 8) => {
                Box::new(flate2::read::ZlibDecoder::new(src))
            }
            "deflate" => Box::new(flate2::read::DeflateDecoder::new(src)),
            "br" => Box::new(brotli_decompressor::Decompressor::new(src, 8192)),
            "zstd" => Box::new(ruzstd::decoding::StreamingDecoder::new(src).ok()?),
            _ => return None,
        };
        let out = read_up_to(reader, limit);
        if out.is_empty() && !data.is_empty() {
            return None;
        }
        data = out;
    }
    Some(data)
}

/// Reads until the end, an error (a truncated stream) or `limit` bytes (a decompression bomb stops there).
fn read_up_to(mut r: impl Read, limit: usize) -> Vec<u8> {
    let mut out = Vec::new();
    let mut buf = [0u8; 16 * 1024];
    while out.len() < limit {
        match r.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => out.extend_from_slice(&buf[..n.min(limit - out.len())]),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    fn gzip(data: &[u8]) -> Vec<u8> {
        let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        e.write_all(data).unwrap();
        e.finish().unwrap()
    }

    #[test]
    fn decodes_gzip_deflate_and_layers() {
        let text = br#"{"token":"PW_CANARY_in_a_compressed_body"}"#;
        assert_eq!(decode("gzip", &gzip(text), 1 << 20).unwrap(), text);
        let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        z.write_all(text).unwrap();
        assert_eq!(
            decode("deflate", &z.finish().unwrap(), 1 << 20).unwrap(),
            text
        );
        let twice = gzip(&gzip(text));
        assert_eq!(decode("gzip, gzip", &twice, 1 << 20).unwrap(), text);
        assert_eq!(decode("identity", text, 1 << 20), None);
        assert_eq!(decode("compress", text, 1 << 20), None);
    }

    #[test]
    fn decodes_brotli() {
        // `printf 'hello hello hello' | brotli -c -q 5`
        let br = [
            0x1f, 0x10, 0x00, 0x00, 0x24, 0x40, 0x6a, 0x10, 0x64, 0xea, 0xf0, 0x9c, 0x1e,
        ];
        assert_eq!(decode("br", &br, 1 << 20).unwrap(), b"hello hello hello");
    }

    #[test]
    fn stops_at_the_limit_and_at_a_cut() {
        let big = vec![b'a'; 1 << 20];
        let z = gzip(&big);
        assert_eq!(
            decode("gzip", &z, 4096).unwrap().len(),
            4096,
            "a bomb stops at the limit"
        );
        let cut = &z[..z.len() / 2];
        let part = decode("gzip", cut, 1 << 21).unwrap();
        assert!(
            !part.is_empty() && part.len() < big.len(),
            "a cut body decodes as far as it goes"
        );
    }
}
