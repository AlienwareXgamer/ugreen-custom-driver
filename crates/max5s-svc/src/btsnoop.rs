use max5s_proto::rcsp::RcspFrame;
use max5s_proto::ug1::Ug1Frame;
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::Path;

const BTSNOOP_MAGIC: &[u8; 8] = b"btsnoop\0";
const DATALINK_HCI_H4: u32 = 1002;

#[derive(Debug, Clone, Serialize)]
pub struct DecodedPacket {
    pub timestamp_us: i64,
    pub direction: &'static str,
    pub channel: &'static str,
    pub protocol: &'static str,
    pub opcode: u8,
    pub payload_hex: String,
}

pub fn run_decode_btsnoop(path: &Path, out: Option<&Path>) -> Result<(), String> {
    let data =
        std::fs::read(path).map_err(|e| format!("failed to read {}: {e}", path.display()))?;
    let packets = parse_btsnoop(&data)?;

    println!(
        "Decoded {} UGREEN/JieLi control frames from {}:",
        packets.len(),
        path.display()
    );
    for pkt in &packets {
        println!(
            "  [{} us] {} {} {} cmd=0x{:02X} payload={}",
            pkt.timestamp_us, pkt.direction, pkt.channel, pkt.protocol, pkt.opcode, pkt.payload_hex
        );
    }

    if let Some(out_path) = out {
        let mut summary: BTreeMap<String, Vec<u8>> = BTreeMap::new();
        for pkt in &packets {
            summary
                .entry(format!("{}:0x{:02X}", pkt.protocol, pkt.opcode))
                .or_default();
        }
        let json = serde_json::to_string_pretty(&summary).map_err(|e| e.to_string())?;
        std::fs::write(out_path, json).map_err(|e| e.to_string())?;
        println!("Wrote opcode summary to {}", out_path.display());
    }

    Ok(())
}

pub fn parse_btsnoop(data: &[u8]) -> Result<Vec<DecodedPacket>, String> {
    if data.len() < 16 || &data[0..8] != BTSNOOP_MAGIC {
        return Err("invalid btsnoop_hci.log header".to_string());
    }
    let version = u32::from_be_bytes([data[8], data[9], data[10], data[11]]);
    let datalink = u32::from_be_bytes([data[12], data[13], data[14], data[15]]);
    if version != 1 || datalink != DATALINK_HCI_H4 {
        return Err(format!(
            "unsupported btsnoop version={version} datalink={datalink} (expected v1, H4=1002)"
        ));
    }

    let mut offset = 16usize;
    let mut out = Vec::new();

    while offset + 24 <= data.len() {
        let inc_len = u32::from_be_bytes([
            data[offset + 4],
            data[offset + 5],
            data[offset + 6],
            data[offset + 7],
        ]) as usize;
        let flags = u32::from_be_bytes([
            data[offset + 8],
            data[offset + 9],
            data[offset + 10],
            data[offset + 11],
        ]);
        let ts_us = i64::from_be_bytes([
            data[offset + 16],
            data[offset + 17],
            data[offset + 18],
            data[offset + 19],
            data[offset + 20],
            data[offset + 21],
            data[offset + 22],
            data[offset + 23],
        ]);
        offset += 24;
        if offset + inc_len > data.len() {
            break;
        }
        let pkt = &data[offset..offset + inc_len];
        offset += inc_len;

        let direction = if (flags & 0x01) == 0 { "TX" } else { "RX" };

        // H4 ACL Data Packet = 0x02
        if pkt.len() > 9 && pkt[0] == 0x02 {
            let l2cap = &pkt[5..];
            if l2cap.len() >= 4 {
                let cid = u16::from_le_bytes([l2cap[2], l2cap[3]]);
                let l2cap_payload = &l2cap[4..];
                if cid == 0x0004 {
                    // ATT
                    if l2cap_payload.len() > 3 {
                        scan_frames(ts_us, direction, "ATT", &l2cap_payload[3..], &mut out);
                    }
                } else {
                    // RFCOMM / dynamic L2CAP CID
                    scan_frames(ts_us, direction, "RFCOMM", l2cap_payload, &mut out);
                }
            }
        }
    }

    Ok(out)
}

fn scan_frames(
    timestamp_us: i64,
    direction: &'static str,
    channel: &'static str,
    buf: &[u8],
    out: &mut Vec<DecodedPacket>,
) {
    for i in 0..buf.len() {
        if buf[i..].starts_with(&[0xFE, 0xDC, 0xBA])
            && let Ok(frame) = RcspFrame::decode(&buf[i..])
        {
            out.push(DecodedPacket {
                timestamp_us,
                direction,
                channel,
                protocol: "RCSP",
                opcode: frame.opcode,
                payload_hex: to_hex(&frame.payload),
            });
        }
        if buf[i..].starts_with(&[0xAA, 0x55])
            && let Ok(frame) = Ug1Frame::decode(&buf[i..])
        {
            out.push(DecodedPacket {
                timestamp_us,
                direction,
                channel,
                protocol: "UG1",
                opcode: frame.cmd,
                payload_hex: to_hex(&frame.payload),
            });
        }
    }
}

fn to_hex(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_synthetic_btsnoop_with_rcsp_and_ug1() {
        let mut log = Vec::new();
        log.extend_from_slice(BTSNOOP_MAGIC);
        log.extend_from_slice(&1u32.to_be_bytes());
        log.extend_from_slice(&DATALINK_HCI_H4.to_be_bytes());

        let rcsp = RcspFrame {
            flags: 0xC0,
            opcode: 0x03,
            payload: vec![0x01, 0x02],
        }
        .encode();
        let mut att_l2cap = vec![0x02, 0x00, 0x00, 0x04, 0x00]; // H4 ACL + handle/len
        let l2cap_len = (3 + rcsp.len()) as u16;
        att_l2cap.extend_from_slice(&l2cap_len.to_le_bytes());
        att_l2cap.extend_from_slice(&0x0004u16.to_le_bytes()); // ATT CID
        att_l2cap.extend_from_slice(&[0x52, 0x10, 0x00]); // Write Command + handle
        att_l2cap.extend_from_slice(&rcsp);

        // btsnoop record header (24 bytes)
        log.extend_from_slice(&(att_l2cap.len() as u32).to_be_bytes());
        log.extend_from_slice(&(att_l2cap.len() as u32).to_be_bytes());
        log.extend_from_slice(&0u32.to_be_bytes()); // TX
        log.extend_from_slice(&0u32.to_be_bytes());
        log.extend_from_slice(&1000i64.to_be_bytes());
        log.extend_from_slice(&att_l2cap);

        let decoded = parse_btsnoop(&log).expect("valid synthetic btsnoop");
        assert_eq!(decoded.len(), 1);
        assert_eq!(decoded[0].protocol, "RCSP");
        assert_eq!(decoded[0].opcode, 0x03);
    }

    proptest::proptest! {
        #[test]
        fn fuzz_btsnoop_parser_never_panics(data in proptest::collection::vec(proptest::prelude::any::<u8>(), 0..512)) {
            let _ = parse_btsnoop(&data);
        }
    }
}
