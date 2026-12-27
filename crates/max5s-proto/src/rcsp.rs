use crate::ProtoError;

pub const RCSP_PREFIX: [u8; 3] = [0xFE, 0xDC, 0xBA];
pub const RCSP_SUFFIX: u8 = 0xEF;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RcspFrame {
    pub flags: u8,
    pub opcode: u8,
    pub payload: Vec<u8>,
}

impl RcspFrame {
    pub fn try_encode(&self) -> Result<Vec<u8>, ProtoError> {
        if self.payload.len() > u16::MAX as usize {
            return Err(ProtoError::LengthMismatch {
                declared: self.payload.len(),
                available: u16::MAX as usize,
            });
        }
        Ok(self.encode())
    }

    pub fn encode(&self) -> Vec<u8> {
        let len = self.payload.len().min(u16::MAX as usize);
        let mut out = Vec::with_capacity(8 + len);
        out.extend_from_slice(&RCSP_PREFIX);
        out.push(self.flags);
        out.push(self.opcode);
        out.extend_from_slice(&(len as u16).to_be_bytes());
        out.extend_from_slice(&self.payload[..len]);
        out.push(RCSP_SUFFIX);
        out
    }

    pub fn decode(buf: &[u8]) -> Result<Self, ProtoError> {
        if buf.len() < 8 {
            return Err(ProtoError::FrameTooShort {
                expected: 8,
                actual: buf.len(),
            });
        }
        if buf[0..3] != RCSP_PREFIX {
            return Err(ProtoError::InvalidFraming);
        }
        let flags = buf[3];
        let opcode = buf[4];
        let declared = u16::from_be_bytes([buf[5], buf[6]]) as usize;
        let expected_total = 7 + declared + 1;
        if buf.len() < expected_total {
            return Err(ProtoError::LengthMismatch {
                declared,
                available: buf.len().saturating_sub(8),
            });
        }
        if buf[expected_total - 1] != RCSP_SUFFIX {
            return Err(ProtoError::InvalidFraming);
        }
        Ok(Self {
            flags,
            opcode,
            payload: buf[7..7 + declared].to_vec(),
        })
    }
}

/// Optional 16-byte JieLi RCSP handshake packet.
pub fn build_rcsp_handshake(seed: [u8; 16]) -> [u8; 16] {
    seed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rcsp_roundtrip() {
        let frame = RcspFrame {
            flags: 0xC0,
            opcode: 0x03,
            payload: vec![0x01, 0x02, 0x03],
        };
        let encoded = frame.encode();
        let decoded = RcspFrame::decode(&encoded).expect("valid rcsp");
        assert_eq!(decoded, frame);
    }

    #[test]
    fn rcsp_rejects_bad_suffix() {
        let mut encoded = RcspFrame {
            flags: 0xC0,
            opcode: 0x03,
            payload: vec![0xAA],
        }
        .encode();
        let last = encoded.len() - 1;
        encoded[last] = 0x00;
        assert_eq!(RcspFrame::decode(&encoded), Err(ProtoError::InvalidFraming));
    }

    #[test]
    fn rcsp_try_encode_checks_max_bounds() {
        let max_ok = RcspFrame {
            flags: 0xC0,
            opcode: 0x03,
            payload: vec![0x11; u16::MAX as usize],
        }
        .try_encode()
        .expect("65535-byte payload fits RCSP");
        assert_eq!(max_ok.len(), 8 + u16::MAX as usize);

        let too_large = RcspFrame {
            flags: 0xC0,
            opcode: 0x03,
            payload: vec![0x11; u16::MAX as usize + 1],
        };
        assert_eq!(
            too_large.try_encode(),
            Err(ProtoError::LengthMismatch {
                declared: 65536,
                available: 65535
            })
        );
    }

    proptest::proptest! {
        #[test]
        fn fuzz_rcsp_decode_never_panics(data in proptest::collection::vec(proptest::prelude::any::<u8>(), 0..512)) {
            let _ = RcspFrame::decode(&data);
        }
    }
}
