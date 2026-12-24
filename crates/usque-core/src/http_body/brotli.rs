use super::{BodyError, LimitedOutput, YIELD_BYTES, decode_error};
use brotli_decompressor::{
    Allocator, BrotliDecoderIsFinished, BrotliDecompressStream, BrotliResult, BrotliState,
    SliceWrapper, StandardAlloc,
};
use std::io::Write;
use zeroize::Zeroizing;

// A metablock can request a large history buffer before producing any output.
// Charge both live rings during growth, just as for TLS certificate decoding.
struct ByteBudget {
    remaining: usize,
    rejected: bool,
}

impl Allocator<u8> for ByteBudget {
    type AllocatedMemory = <StandardAlloc as Allocator<u8>>::AllocatedMemory;

    fn alloc_cell(&mut self, len: usize) -> Self::AllocatedMemory {
        let mut bytes = Vec::new();
        if len > self.remaining || bytes.try_reserve_exact(len).is_err() {
            self.rejected = true;
            return Self::AllocatedMemory::default();
        }
        self.remaining -= len;
        bytes.resize(len, 0);
        bytes.into()
    }

    fn free_cell(&mut self, memory: Self::AllocatedMemory) {
        self.remaining += memory.slice().len();
    }
}

pub(super) struct BrotliDecoder {
    state: BrotliState<ByteBudget, StandardAlloc, StandardAlloc>,
    buffer: Zeroizing<Vec<u8>>,
    output: LimitedOutput,
}

impl BrotliDecoder {
    pub(super) fn new(output: LimitedOutput) -> Self {
        let budget = ByteBudget {
            // Allow ring growth plus context maps and decoder padding.
            remaining: output.limit.saturating_mul(2).saturating_add(64 * 1024),
            rejected: false,
        };
        let mut state =
            BrotliState::new_strict(budget, StandardAlloc::default(), StandardAlloc::default());
        // Grow to fit the data instead of jumping to the advertised window.
        state.set_initial_ring_buffer_size(1024);
        Self {
            state,
            buffer: Zeroizing::new(vec![0; 16 * 1024]),
            output,
        }
    }

    pub(super) async fn push(&mut self, data: &[u8]) -> Result<(), BodyError> {
        if data.is_empty() {
            return Ok(());
        }
        if BrotliDecoderIsFinished(&self.state) {
            return Err(BodyError::Encoding);
        }
        let mut available = data.len();
        let mut offset = 0;
        let mut total = self.output.bytes.len();
        loop {
            let mut space = self.buffer.len();
            let mut written = 0;
            let result = BrotliDecompressStream(
                &mut available,
                &mut offset,
                data,
                &mut space,
                &mut written,
                &mut self.buffer,
                &mut total,
                &mut self.state,
            );
            if self.state.alloc_u8.rejected {
                return Err(BodyError::SizeLimit);
            }
            let before = self.output.bytes.len() / YIELD_BYTES;
            self.output
                .write_all(&self.buffer[..written])
                .map_err(decode_error)?;
            if self.output.bytes.len() / YIELD_BYTES != before {
                tokio::task::yield_now().await;
            }
            match result {
                BrotliResult::NeedsMoreOutput if written != 0 => continue,
                BrotliResult::NeedsMoreInput | BrotliResult::ResultSuccess if available == 0 => {
                    return Ok(());
                }
                // Includes extra bytes after a complete stream in this frame.
                _ => return Err(BodyError::Encoding),
            }
        }
    }

    pub(super) fn finish(self) -> Result<Zeroizing<Vec<u8>>, BodyError> {
        if !BrotliDecoderIsFinished(&self.state) {
            return Err(BodyError::Encoding);
        }
        Ok(self.output.bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn excessive_history_is_rejected_before_the_first_output_byte() {
        // Node brotliCompressSync with quality 4, lgwin 24 and 16 MiB of 'a'.
        let wire = [
            159, 255, 255, 255, 0, 36, 194, 226, 177, 64, 114, 239, 255, 1,
        ];
        let mut decoder = BrotliDecoder::new(LimitedOutput {
            bytes: Zeroizing::new(Vec::new()),
            limit: crate::vpngate::MAX_INDEX_BYTES,
        });
        assert_eq!(decoder.push(&wire).await, Err(BodyError::SizeLimit));
        assert!(decoder.state.alloc_u8.rejected);
        assert!(decoder.output.bytes.is_empty());
    }
}
