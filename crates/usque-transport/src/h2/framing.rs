//! HTTP/2 DATA ownership is separate from the shared CONNECT-IP control plane.
use super::{
    ConnectIpCapsule, DATAGRAM_CAPSULE_TYPE, MAX_CAPSULE_PAYLOAD, TransportError, decode_varint,
};
use bytes::{Buf, Bytes, BytesMut};

#[derive(Default)]
pub(super) struct H2CapsuleFramer {
    pub(super) data: Bytes,
    pub(super) partial: BytesMut,
    copied: u64,
}

impl H2CapsuleFramer {
    pub(super) fn feed(&mut self, data: Bytes) {
        assert!(self.data.is_empty(), "consume the current DATA tail first");
        self.data = data;
    }

    pub(super) fn take_copied_bytes(&mut self) -> u64 {
        std::mem::take(&mut self.copied)
    }

    pub(super) fn next(&mut self) -> Result<Option<ConnectIpCapsule>, TransportError> {
        loop {
            if self.partial.is_empty() {
                if self.data.is_empty() {
                    return Ok(None);
                }
                let (required, header) = required_bytes(&self.data)?;
                if let Some(header) = header
                    && self.data.len() >= required
                {
                    if self.data[0] == DATAGRAM_CAPSULE_TYPE as u8 {
                        self.data.advance(header);
                        return Ok(Some(self.take_datagram(required - header)));
                    }
                    return decode_frame(self.data.split_to(required)).map(Some);
                }
                // The entire DATA is part of this incomplete capsule. Complete
                // later capsules in the next DATA will keep that DATA's storage.
                self.copy_prefix(self.data.len());
            }
            let (required, header) = required_bytes(&self.partial)?;
            if header.is_some() && self.partial.len() >= required {
                return decode_frame(self.partial.split_to(required).freeze()).map(Some);
            }
            if self.data.is_empty() {
                return Ok(None);
            }
            // A header may span DATA frames even when the payload does not.
            // Keep the entire payload on the new DATA allocation in this case.
            if header == Some(self.partial.len())
                && self.partial[0] == DATAGRAM_CAPSULE_TYPE as u8
                && self.data.len() >= required - self.partial.len()
            {
                let size = required - self.partial.len();
                self.partial.clear();
                return Ok(Some(self.take_datagram(size)));
            }
            self.copy_prefix((required - self.partial.len()).min(self.data.len()));
        }
    }

    fn take_datagram(&mut self, length: usize) -> ConnectIpCapsule {
        ConnectIpCapsule::Unknown {
            capsule_type: DATAGRAM_CAPSULE_TYPE,
            payload: self.data.split_to(length),
        }
    }

    fn copy_prefix(&mut self, length: usize) {
        debug_assert!(self.partial.len() + length <= MAX_CAPSULE_PAYLOAD + 16);
        self.partial.extend_from_slice(&self.data[..length]);
        self.data.advance(length);
        self.copied = self.copied.saturating_add(length as u64);
    }
}

// Return the next framing milestone and the header size once both varints
// and the payload bound are known. Only a one-byte DATAGRAM type bypasses
// the shared capsule decoder. Its IP payload is still validated by the caller.
fn required_bytes(bytes: &[u8]) -> Result<(usize, Option<usize>), TransportError> {
    let Some(&first) = bytes.first() else {
        return Ok((1, None));
    };
    let type_len = 1usize << (first >> 6);
    if bytes.len() <= type_len {
        return Ok((type_len + 1, None));
    }
    let length_len = 1usize << (bytes[type_len] >> 6);
    let header = type_len + length_len;
    if bytes.len() < header {
        return Ok((header, None));
    }
    let (payload, _) = decode_varint(&bytes[type_len..])?.expect("complete length varint");
    if payload > MAX_CAPSULE_PAYLOAD as u64 {
        return Err(TransportError::CapsuleTooLarge);
    }
    Ok((header + payload as usize, Some(header)))
}

fn decode_frame(mut frame: Bytes) -> Result<ConnectIpCapsule, TransportError> {
    let capsule = ConnectIpCapsule::decode(&mut frame)?;
    debug_assert!(frame.is_empty());
    Ok(capsule)
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn varint(bytes: &mut Vec<u8>, value: u64, width: usize) {
        let start = bytes.len();
        bytes.extend_from_slice(&value.to_be_bytes()[8 - width..]);
        bytes[start] |= (width.ilog2() as u8) << 6;
    }

    fn unknown(payload: &[u8], type_width: usize, length_width: usize) -> Bytes {
        let mut bytes = Vec::new();
        varint(&mut bytes, 0x21, type_width);
        varint(&mut bytes, payload.len() as u64, length_width);
        bytes.extend_from_slice(payload);
        bytes.into()
    }

    fn payload(capsule: ConnectIpCapsule) -> Bytes {
        let ConnectIpCapsule::Unknown {
            capsule_type: 0x21,
            payload,
        } = capsule
        else {
            panic!("unexpected capsule");
        };
        payload
    }

    #[test]
    fn datagram_contiguous_payload_survives_every_header_split() {
        for length_width in [1, 2, 4, 8] {
            let mut frame = vec![0];
            varint(&mut frame, 23, length_width);
            let header = frame.len();
            frame.extend_from_slice(&[7; 23]);
            let mut data = BytesMut::from(frame.as_slice());
            data.extend_from_slice(&unknown(&[8; 17], 1, 1));
            let data = data.freeze();
            for split in 0..=header {
                let mut framer = H2CapsuleFramer::default();
                framer.feed(data.slice(..split));
                assert!(framer.next().unwrap().is_none());
                framer.feed(data.slice(split..));
                let Some(ConnectIpCapsule::Unknown {
                    capsule_type: 0,
                    payload: packet,
                }) = framer.next().unwrap()
                else {
                    panic!("expected a datagram")
                };
                assert_eq!(packet.as_ptr(), data.as_ptr().wrapping_add(header));
                assert_eq!(packet, &[7; 23][..]);
                assert_eq!(
                    framer.take_copied_bytes(),
                    if split == 0 { 0 } else { header as u64 }
                );
                assert_eq!(payload(framer.next().unwrap().unwrap()), &[8; 17][..]);
                assert!(framer.next().unwrap().is_none());
            }
        }
    }

    #[test]
    fn oversized_datagram_is_rejected_at_every_header_split() {
        for length_width in [4, 8] {
            let mut frame = vec![0];
            varint(&mut frame, MAX_CAPSULE_PAYLOAD as u64 + 1, length_width);
            let header = frame.len();
            frame.extend_from_slice(&[0x45; 20]);
            let data = Bytes::from(frame);
            for split in 0..header {
                let mut framer = H2CapsuleFramer::default();
                framer.feed(data.slice(..split));
                assert!(framer.next().unwrap().is_none());
                framer.feed(data.slice(split..));
                assert!(matches!(
                    framer.next(),
                    Err(TransportError::CapsuleTooLarge)
                ));
                assert!(framer.take_copied_bytes() <= header as u64);
            }
        }
    }

    #[test]
    fn every_varint_split_and_width_preserves_the_following_data_slice() {
        for type_width in [1, 2, 4, 8] {
            for length_width in [1, 2, 4, 8] {
                let first = unknown(&[9; 17], type_width, length_width);
                let second = unknown(&[8; 13], 1, 1);
                for split in 1..first.len() {
                    let mut framer = H2CapsuleFramer::default();
                    framer.feed(first.slice(..split));
                    assert!(framer.next().unwrap().is_none());
                    let mut joined = first.slice(split..).to_vec();
                    joined.extend_from_slice(&second);
                    let data = Bytes::from(joined);
                    let pointer = data.as_ptr().wrapping_add(first.len() - split + 2);
                    framer.feed(data.clone());
                    assert_eq!(payload(framer.next().unwrap().unwrap()), &[9; 17][..]);
                    let next = payload(framer.next().unwrap().unwrap());
                    assert_eq!(next.as_ptr(), pointer);
                    assert_eq!(next, &[8; 13][..]);
                    assert_eq!(framer.take_copied_bytes(), first.len() as u64);
                    assert!(framer.next().unwrap().is_none());
                }
            }
        }
    }

    proptest! {
        #[test]
        fn random_chunking_preserves_unknown_capsules(
            contents in prop::collection::vec(any::<u8>(), 0..2048),
            sizes in prop::collection::vec(1usize..128, 1..30),
        ) {
            let bytes = unknown(&contents, 8, 8);
            let mut framer = H2CapsuleFramer::default();
            let mut received = Vec::new();
            let mut offset = 0;
            for size in sizes.iter().cycle() {
                if offset == bytes.len() { break; }
                let end = (offset + size).min(bytes.len());
                framer.feed(bytes.slice(offset..end));
                while let Some(capsule) = framer.next().unwrap() { received.push(payload(capsule)); }
                prop_assert!(framer.partial.len() <= MAX_CAPSULE_PAYLOAD + 16);
                offset = end;
            }
            prop_assert_eq!(received, vec![Bytes::from(contents)]);
        }

        #[test]
        fn arbitrary_bytes_and_chunks_are_bounded(
            bytes in prop::collection::vec(any::<u8>(), 0..4096), chunk in 1usize..128,
        ) {
            let mut framer = H2CapsuleFramer::default();
            'input: for data in bytes.chunks(chunk) {
                framer.feed(Bytes::copy_from_slice(data));
                loop {
                    match framer.next() {
                        Ok(Some(_)) => {},
                        Ok(None) => break,
                        Err(_) => break 'input,
                    }
                }
                prop_assert!(framer.partial.len() <= MAX_CAPSULE_PAYLOAD + 16);
            }
        }
    }
}
