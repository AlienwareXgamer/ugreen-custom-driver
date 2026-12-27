use crate::ProtoError;

pub const UG1_HEADER: [u8; 2] = [0xAA, 0x55];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ug1Frame {
    pub cmd: u8,
    pub payload: Vec<u8>,
}

impl Ug1Frame {
    pub fn try_encode(&self) -> Result<Vec<u8>, ProtoError> {
        if self.payload.len() > u8::MAX as usize {
            return Err(ProtoError::LengthMismatch {
                declared: self.payload.len(),
                available: u8::MAX as usize,
            });
        }
        Ok(self.encode())
    }

    pub fn encode(&self) -> Vec<u8> {
        let len = self.payload.len().min(u8::MAX as usize);
        let mut out = Vec::with_capacity(5 + len);
        out.extend_from_slice(&UG1_HEADER);
        out.push(self.cmd);
        out.push(len as u8);
        out.extend_from_slice(&self.payload[..len]);
        let checksum = compute_checksum(&out[2..]);
        out.push(checksum);
        out
    }

    pub fn decode(buf: &[u8]) -> Result<Self, ProtoError> {
        if buf.len() < 5 {
            return Err(ProtoError::FrameTooShort {
                expected: 5,
                actual: buf.len(),
            });
        }
        if buf[0..2] != UG1_HEADER {
            return Err(ProtoError::InvalidFraming);
        }
        let cmd = buf[2];
        let declared = buf[3] as usize;
        let expected_total = 4 + declared + 1;
        if buf.len() < expected_total {
            return Err(ProtoError::LengthMismatch {
                declared,
                available: buf.len().saturating_sub(5),
            });
        }
        let expected_cs = compute_checksum(&buf[2..4 + declared]);
        let actual_cs = buf[expected_total - 1];
        if expected_cs != actual_cs {
            return Err(ProtoError::ChecksumMismatch {
                expected: expected_cs,
                actual: actual_cs,
            });
        }
        Ok(Self {
            cmd,
            payload: buf[4..4 + declared].to_vec(),
        })
    }
}

fn compute_checksum(bytes: &[u8]) -> u8 {
    bytes.iter().fold(0u8, |acc, &b| acc.wrapping_add(b))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ug1_roundtrip() {
        let frame = Ug1Frame {
            cmd: 0x01,
            payload: vec![0x10, 0x20],
        };
        let encoded = frame.encode();
        let decoded = Ug1Frame::decode(&encoded).expect("valid ug1");
        assert_eq!(decoded, frame);
    }

    #[test]
    fn ug1_rejects_bad_checksum() {
        let mut encoded = Ug1Frame {
            cmd: 0x02,
            payload: vec![0x05],
        }
        .encode();
        let last = encoded.len() - 1;
        encoded[last] ^= 0xFF;
        assert!(matches!(
            Ug1Frame::decode(&encoded),
            Err(ProtoError::ChecksumMismatch { .. })
        ));
    }

    #[test]
    fn ug1_try_encode_checks_max_bounds() {
        let max_ok = Ug1Frame {
            cmd: 0x07,
            payload: vec![0x42; u8::MAX as usize],
        }
        .try_encode()
        .expect("255-byte payload fits UG1");
        assert_eq!(max_ok.len(), 5 + u8::MAX as usize);

        let too_large = Ug1Frame {
            cmd: 0x07,
            payload: vec![0x42; u8::MAX as usize + 1],
        };
        assert_eq!(
            too_large.try_encode(),
            Err(ProtoError::LengthMismatch {
                declared: 256,
                available: 255
            })
        );
    }

    proptest::proptest! {
        #[test]
        fn fuzz_ug1_decode_never_panics(data in proptest::collection::vec(proptest::prelude::any::<u8>(), 0..512)) {
            let _ = Ug1Frame::decode(&data);
        }
    }
}
