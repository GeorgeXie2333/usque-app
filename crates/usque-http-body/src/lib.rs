//! Bounded HTTP response bodies shared by direct and in-tunnel downloads.
mod brotli;

use brotli::BrotliDecoder;
use flate2::write::GzDecoder;
use http::header::{CONTENT_ENCODING, HeaderMap};
use std::io::{self, Write};
use zeroize::Zeroizing;

const YIELD_BYTES: usize = 256 * 1024;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum AcceptEncoding {
    Identity,
    Gzip,
    BrotliThenGzip,
}

impl AcceptEncoding {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Identity => "identity",
            Self::Gzip => "gzip",
            Self::BrotliThenGzip => "br, gzip;q=0.8",
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum BodyError {
    Encoding,
    SizeLimit,
}

fn decode_error(error: io::Error) -> BodyError {
    match error.kind() {
        io::ErrorKind::FileTooLarge => BodyError::SizeLimit,
        _ => BodyError::Encoding,
    }
}

/// Limit output as it is produced, independently of any declared length.
/// A complete compressed copy is never held in memory.
struct LimitedOutput {
    bytes: Zeroizing<Vec<u8>>,
    limit: usize,
}

impl Write for LimitedOutput {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() > self.limit - self.bytes.len() {
            return Err(io::ErrorKind::FileTooLarge.into());
        }
        self.bytes.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

enum Sink {
    Plain(Zeroizing<Vec<u8>>),
    Gzip(Box<GzDecoder<LimitedOutput>>),
    Brotli(Box<BrotliDecoder>),
}

pub struct BoundedBody {
    remaining: usize,
    sink: Sink,
}

impl BoundedBody {
    pub fn new(
        headers: &HeaderMap,
        accepted: AcceptEncoding,
        limit: usize,
    ) -> Result<Self, BodyError> {
        let mut encodings = headers.get_all(CONTENT_ENCODING).iter();
        let encoding = encodings.next().map(|value| value.as_bytes().trim_ascii());
        // Reject repeated fields and comma-separated coding chains alike.
        if encodings.next().is_some() {
            return Err(BodyError::Encoding);
        }
        let bytes = Zeroizing::new(Vec::new());
        let sink = match (accepted, encoding) {
            (_, None) => Sink::Plain(bytes),
            (_, Some(v)) if v.eq_ignore_ascii_case(b"identity") => Sink::Plain(bytes),
            (AcceptEncoding::BrotliThenGzip, Some(v)) if v.eq_ignore_ascii_case(b"br") => {
                Sink::Brotli(Box::new(BrotliDecoder::new(LimitedOutput { bytes, limit })))
            }
            (AcceptEncoding::Gzip | AcceptEncoding::BrotliThenGzip, Some(v))
                if v.eq_ignore_ascii_case(b"gzip") =>
            {
                Sink::Gzip(Box::new(GzDecoder::new(LimitedOutput { bytes, limit })))
            }
            _ => return Err(BodyError::Encoding),
        };
        Ok(Self {
            remaining: limit,
            sink,
        })
    }

    pub async fn push(&mut self, data: &[u8]) -> Result<(), BodyError> {
        self.remaining = self
            .remaining
            .checked_sub(data.len())
            .ok_or(BodyError::SizeLimit)?;
        match &mut self.sink {
            Sink::Plain(bytes) => bytes.extend_from_slice(data),
            Sink::Brotli(decoder) => decoder.push(data).await?,
            Sink::Gzip(decoder) => {
                // Give the enclosing deadline and cancellation a chance to
                // fire even when one small HTTP frame expands to many MiB.
                for chunk in data.chunks(1024) {
                    let before = decoder.get_ref().bytes.len() / YIELD_BYTES;
                    decoder.write_all(chunk).map_err(decode_error)?;
                    if decoder.get_ref().bytes.len() / YIELD_BYTES != before {
                        tokio::task::yield_now().await;
                    }
                }
            }
        }
        Ok(())
    }

    pub fn finish(self) -> Result<Zeroizing<Vec<u8>>, BodyError> {
        match self.sink {
            Sink::Plain(bytes) => Ok(bytes),
            Sink::Brotli(decoder) => decoder.finish(),
            // Check the CRC and original length before exposing any bytes.
            Sink::Gzip(decoder) => Ok(decoder.finish().map_err(decode_error)?.bytes),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::{Compression, write::GzEncoder};
    use proptest::prelude::*;

    fn gzip(data: &[u8]) -> Vec<u8> {
        let mut encoder = GzEncoder::new(Vec::new(), Compression::fast());
        encoder.write_all(data).unwrap();
        encoder.finish().unwrap()
    }

    fn headers(codings: &[&str]) -> HeaderMap {
        let mut headers = HeaderMap::new();
        for coding in codings {
            headers.append(CONTENT_ENCODING, coding.parse().unwrap());
        }
        headers
    }

    async fn decode(
        coding: &str,
        wire: &[u8],
        limit: usize,
        chunk: usize,
    ) -> Result<Zeroizing<Vec<u8>>, BodyError> {
        let mut body =
            BoundedBody::new(&headers(&[coding]), AcceptEncoding::BrotliThenGzip, limit)?;
        for data in wire.chunks(chunk) {
            body.push(data).await?;
        }
        body.finish()
    }

    #[tokio::test]
    async fn identity_is_optional_and_compression_requires_opt_in() {
        for accepted in [
            AcceptEncoding::BrotliThenGzip,
            AcceptEncoding::Gzip,
            AcceptEncoding::Identity,
        ] {
            for h in [HeaderMap::new(), headers(&["identity"])] {
                let mut body = BoundedBody::new(&h, accepted, 2).unwrap();
                body.push(b"{}").await.unwrap();
                assert_eq!(&*body.finish().unwrap(), b"{}");
            }
            for h in [
                headers(&["zstd"]),
                headers(&[""]),
                headers(&["br, gzip"]),
                headers(&["gzip", "br"]),
                headers(&["br", "br"]),
                headers(&["gzip, identity"]),
                headers(&["identity", "gzip"]),
                headers(&["gzip", "gzip"]),
            ] {
                assert!(matches!(
                    BoundedBody::new(&h, accepted, 99),
                    Err(BodyError::Encoding)
                ));
            }
        }
        for coding in ["br", "gzip"] {
            assert!(matches!(
                BoundedBody::new(&headers(&[coding]), AcceptEncoding::Identity, 99),
                Err(BodyError::Encoding)
            ));
        }
        assert!(matches!(
            BoundedBody::new(&headers(&["br"]), AcceptEncoding::Gzip, 99),
            Err(BodyError::Encoding)
        ));
        let mut body = BoundedBody::new(&headers(&["GZip"]), AcceptEncoding::Gzip, 64).unwrap();
        body.push(&gzip(b"{}")).await.unwrap();
        assert_eq!(&*body.finish().unwrap(), b"{}");
    }

    // Generated once with Node's brotliCompressSync (quality 4, lgwin 24).
    // Expands to exactly 256 KiB of 'a'.
    const BR_CONFIG: &[u8] = &[95, 255, 255, 3, 64, 34, 44, 30, 11, 36, 247, 126, 0];

    #[tokio::test]
    async fn wire_and_output_limits_are_independent_across_chunks() {
        let limit = 256 * 1024;
        let original = vec![b'a'; limit];
        for (coding, compressed, tiny) in [
            ("GZip", gzip(&original), gzip(b"{}")),
            ("Br", BR_CONFIG.to_vec(), b"\x8f\x00\x80{}\x03".to_vec()),
        ] {
            assert_eq!(
                *decode(coding, &compressed, limit, 1).await.unwrap(),
                original
            );
            assert_eq!(
                decode(coding, &compressed, limit - 1, 97).await,
                Err(BodyError::SizeLimit)
            );
            assert_eq!(
                decode(coding, &tiny, tiny.len() - 1, 1).await,
                Err(BodyError::SizeLimit)
            );
        }
        let mut plain =
            BoundedBody::new(&HeaderMap::new(), AcceptEncoding::BrotliThenGzip, 2).unwrap();
        plain.push(b"{}").await.unwrap();
        assert_eq!(plain.push(b" ").await, Err(BodyError::SizeLimit));
    }

    #[tokio::test]
    async fn brotli_requires_one_complete_standard_stream() {
        // "configuration" repeated 5,000 times, compressed with Node defaults.
        let wire = [
            27, 231, 253, 248, 37, 0, 42, 152, 195, 170, 1, 10, 188, 178, 30, 0,
        ];
        let limit = 64 * 1024;
        let original = b"configuration".repeat(5000);
        for chunk in [1, 5, wire.len()] {
            assert_eq!(*decode("br", &wire, limit, chunk).await.unwrap(), original);
        }
        for n in 0..wire.len() {
            assert_eq!(
                decode("br", &wire[..n], limit, 3).await,
                Err(BodyError::Encoding)
            );
        }
        for extra in [b"junk".as_slice(), &wire] {
            let bad = [wire.as_slice(), extra].concat();
            for chunk in [wire.len(), bad.len()] {
                assert_eq!(
                    decode("br", &bad, limit, chunk).await,
                    Err(BodyError::Encoding)
                );
            }
        }
        // Nonstandard large-window stream, invalid header and mislabeled gzip.
        for bad in [
            vec![
                17, 94, 104, 0, 224, 151, 46, 147, 163, 171, 147, 133, 136, 2, 76, 186, 66, 30, 46,
                145, 239, 234, 213, 215, 2,
            ],
            vec![0xff; 32],
            gzip(b"{}"),
        ] {
            assert_eq!(decode("br", &bad, limit, 5).await, Err(BodyError::Encoding));
        }
    }

    #[tokio::test]
    async fn reject_incomplete_corrupt_or_trailing_gzip_data() {
        let compressed = gzip(b"{}");
        for n in 0..compressed.len() {
            assert_eq!(
                decode("gzip", &compressed[..n], 128, 3).await,
                Err(BodyError::Encoding)
            );
        }
        for n in [0, compressed.len() - 8, compressed.len() - 1] {
            let mut bad = compressed.clone();
            bad[n] ^= 1;
            assert_eq!(decode("gzip", &bad, 128, 2).await, Err(BodyError::Encoding));
        }
        for suffix in [b"junk".as_slice(), &compressed] {
            let mut bad = compressed.clone();
            bad.extend_from_slice(suffix);
            assert_eq!(
                decode("gzip", &bad, 128, 128).await,
                Err(BodyError::Encoding)
            );
        }
    }

    proptest! {
        #[test]
        fn arbitrary_fragmented_compressed_data_is_bounded(
            payload in prop::collection::vec(any::<u8>(), 0..2048),
            chunk in 1..64usize,
        ) {
            let wire = [b"\x1f\x8b\x08".as_slice(), &payload].concat();
            for (coding, data) in [("br", &payload), ("gzip", &wire)] {
                let result = futures::executor::block_on(decode(coding, data, 2048, chunk));
                if let Ok(bytes) = result {
                    prop_assert!(bytes.len() <= 2048);
                }
            }
        }
    }
}
