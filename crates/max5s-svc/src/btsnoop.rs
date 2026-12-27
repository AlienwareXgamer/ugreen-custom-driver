use max5s_proto::opcodes::{OpcodeEntry, OpcodeRegistry};
use max5s_proto::rcsp::RcspFrame;
use max5s_proto::ug1::Ug1Frame;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

const BTSNOOP_MAGIC: &[u8; 8] = b"btsnoop\0";
const DATALINK_HCI_UNENCAP: u32 = 1001;
const DATALINK_HCI_H4: u32 = 1002;
const MAX_REASSEMBLY_BYTES: usize = 65_536;
const MAX_REASSEMBLY_HANDLES: usize = 64;
const MAX_RAW_SAMPLES: usize = 256;

#[derive(Debug, Clone, Serialize)]
pub struct DecodedPacket {
    pub timestamp_us: i64,
    pub direction: &'static str,
    pub channel: String,
    pub protocol: &'static str,
    pub opcode: u8,
    pub payload_hex: String,
}

#[derive(Debug, Clone)]
pub struct RawControlSample {
    pub timestamp_us: i64,
    pub direction: &'static str,
    pub channel: String,
    pub payload_hex: String,
}

#[derive(Debug, Clone, Default)]
pub struct DecodedTrace {
    pub packets: Vec<DecodedPacket>,
    pub raw_samples: Vec<RawControlSample>,
    pub att_handles: BTreeSet<u16>,
    pub rfcomm_dlcis: BTreeSet<u8>,
}

struct ReassemblyBuf {
    expected_total: usize,
    data: Vec<u8>,
}

pub fn run_decode_btsnoop(path: &Path, out: Option<&Path>, dump_raw: bool) -> Result<(), String> {
    let data =
        std::fs::read(path).map_err(|e| format!("failed to read {}: {e}", path.display()))?;
    let trace = parse_btsnoop_detailed(&data)?;

    println!(
        "Decoded {} UGREEN/JieLi control frames from {} (ATT handles: {}, RFCOMM DLCIs: {}):",
        trace.packets.len(),
        path.display(),
        trace.att_handles.len(),
        trace.rfcomm_dlcis.len()
    );
    for pkt in &trace.packets {
        println!(
            "  [{} us] {} {} {} cmd=0x{:02X} payload={}",
            pkt.timestamp_us, pkt.direction, pkt.channel, pkt.protocol, pkt.opcode, pkt.payload_hex
        );
    }

    if (dump_raw || trace.packets.is_empty()) && !trace.raw_samples.is_empty() {
        let show = trace.raw_samples.len().min(64);
        println!(
            "\nRaw ATT/RFCOMM Control Samples (showing {show} of {}):",
            trace.raw_samples.len()
        );
        for sample in trace.raw_samples.iter().take(show) {
            println!(
                "  [{} us] {} {} raw={}",
                sample.timestamp_us, sample.direction, sample.channel, sample.payload_hex
            );
        }
    }

    if let Some(out_path) = out {
        let registry = build_opcode_registry_from_trace(&trace)?;
        let json = serde_json::to_string_pretty(&registry).map_err(|e| e.to_string())?;
        std::fs::write(out_path, json).map_err(|e| e.to_string())?;
        println!(
            "Wrote OpcodeRegistry JSON (all discovered writes locked verified=false until review) to {}",
            out_path.display()
        );
    }

    Ok(())
}

pub fn build_opcode_registry_from_trace(trace: &DecodedTrace) -> Result<OpcodeRegistry, String> {
    let base_json = include_str!("../../../config/hp208_opcodes.json");
    let mut registry = OpcodeRegistry::from_json_str(base_json).map_err(|e| e.to_string())?;

    let mut ug1_stats: BTreeMap<u8, (usize, usize, String, String)> = BTreeMap::new();
    let mut rcsp_stats: BTreeMap<u8, (usize, usize, String, String)> = BTreeMap::new();

    for pkt in &trace.packets {
        let map = if pkt.protocol == "RCSP" {
            &mut rcsp_stats
        } else {
            &mut ug1_stats
        };
        let entry = map
            .entry(pkt.opcode)
            .or_insert_with(|| (0, 0, pkt.channel.clone(), pkt.payload_hex.clone()));
        if pkt.direction == "TX" {
            entry.0 += 1;
        } else {
            entry.1 += 1;
        }
    }

    for (cmd, (tx, rx, channel, sample)) in ug1_stats {
        let key = format!("discovered_0x{cmd:02X}");
        let cmd_hex = format!("0x{cmd:02X}");
        registry.ug1.opcodes.entry(key).or_insert_with(|| OpcodeEntry {
            cmd: cmd_hex,
            verified: false,
            read_only: tx == 0,
            notes: format!(
                "Observed in btsnoop via {channel} (TX={tx}, RX={rx}, sample='{sample}'). Review toggle action before setting verified=true."
            ),
        });
    }

    for (cmd, (tx, rx, channel, sample)) in rcsp_stats {
        let key = format!("discovered_0x{cmd:02X}");
        let cmd_hex = format!("0x{cmd:02X}");
        registry.rcsp.opcodes.entry(key).or_insert_with(|| OpcodeEntry {
            cmd: cmd_hex,
            verified: false,
            read_only: tx == 0,
            notes: format!(
                "Observed in btsnoop via {channel} (TX={tx}, RX={rx}, sample='{sample}'). Review toggle action before setting verified=true."
            ),
        });
    }

    Ok(registry)
}

#[allow(dead_code)]
pub fn parse_btsnoop(data: &[u8]) -> Result<Vec<DecodedPacket>, String> {
    Ok(parse_btsnoop_detailed(data)?.packets)
}

pub fn parse_btsnoop_detailed(data: &[u8]) -> Result<DecodedTrace, String> {
    if data.len() < 16 || &data[0..8] != BTSNOOP_MAGIC {
        return Err("invalid btsnoop_hci.log header".to_string());
    }
    let version = u32::from_be_bytes([data[8], data[9], data[10], data[11]]);
    let datalink = u32::from_be_bytes([data[12], data[13], data[14], data[15]]);
    if version != 1 || (datalink != DATALINK_HCI_H4 && datalink != DATALINK_HCI_UNENCAP) {
        return Err(format!(
            "unsupported btsnoop version={version} datalink={datalink} (expected v1, H4=1002 or UNENCAP=1001)"
        ));
    }

    let mut offset = 16usize;
    let mut trace = DecodedTrace::default();
    let mut reassembly: BTreeMap<(u16, &'static str), ReassemblyBuf> = BTreeMap::new();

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
        if inc_len > data.len() - offset {
            break;
        }
        let pkt = &data[offset..offset + inc_len];
        offset += inc_len;

        let direction = if (flags & 0x01) == 0 { "TX" } else { "RX" };

        let acl = if datalink == DATALINK_HCI_H4 {
            if pkt.len() > 5 && pkt[0] == 0x02 {
                &pkt[1..]
            } else {
                continue;
            }
        } else {
            // DATALINK_HCI_UNENCAP (1001): bit 1 = 0 indicates ACL/SCO data.
            if (flags & 0x02) == 0 && pkt.len() >= 4 {
                pkt
            } else {
                continue;
            }
        };

        if acl.len() < 4 {
            continue;
        }
        let handle_flags = u16::from_le_bytes([acl[0], acl[1]]);
        let handle = handle_flags & 0x0FFF;
        let pb_flag = (handle_flags >> 12) & 0x03;
        let hci_len = u16::from_le_bytes([acl[2], acl[3]]) as usize;
        let frag_end = 4usize.saturating_add(hci_len).min(acl.len());
        let frag = &acl[4..frag_end];

        if pb_flag == 0x01 {
            // Continuation fragment
            let mut completed: Option<Vec<u8>> = None;
            if let Some(buf) = reassembly.get_mut(&(handle, direction)) {
                let remaining = buf.expected_total.saturating_sub(buf.data.len());
                let take = frag.len().min(remaining);
                buf.data.extend_from_slice(&frag[..take]);
                if buf.data.len() >= buf.expected_total {
                    completed = Some(std::mem::take(&mut buf.data));
                }
            }
            if let Some(pdu) = completed {
                reassembly.remove(&(handle, direction));
                process_l2cap_pdu(ts_us, direction, &pdu, &mut trace);
            }
        } else if (pb_flag == 0x00 || pb_flag == 0x02) && frag.len() >= 4 {
            let l2cap_len = u16::from_le_bytes([frag[0], frag[1]]) as usize;
            let expected_total = 4usize.saturating_add(l2cap_len);
            if expected_total <= MAX_REASSEMBLY_BYTES {
                if frag.len() >= expected_total {
                    process_l2cap_pdu(ts_us, direction, &frag[..expected_total], &mut trace);
                } else if reassembly.len() < MAX_REASSEMBLY_HANDLES {
                    reassembly.insert(
                        (handle, direction),
                        ReassemblyBuf {
                            expected_total,
                            data: frag.to_vec(),
                        },
                    );
                }
            }
        }
    }

    Ok(trace)
}

fn process_l2cap_pdu(
    timestamp_us: i64,
    direction: &'static str,
    pdu: &[u8],
    trace: &mut DecodedTrace,
) {
    if pdu.len() < 4 {
        return;
    }
    let l2cap_len = u16::from_le_bytes([pdu[0], pdu[1]]) as usize;
    let cid = u16::from_le_bytes([pdu[2], pdu[3]]);
    let payload_end = 4usize.saturating_add(l2cap_len).min(pdu.len());
    let l2cap_payload = &pdu[4..payload_end];

    if cid == 0x0004 {
        // BLE ATT
        if l2cap_payload.is_empty() {
            return;
        }
        let att_op = l2cap_payload[0];
        let (channel, body) =
            if matches!(att_op, 0x12 | 0x52 | 0x1B | 0x1D) && l2cap_payload.len() >= 3 {
                let attr_handle = u16::from_le_bytes([l2cap_payload[1], l2cap_payload[2]]);
                trace.att_handles.insert(attr_handle);
                let op_name = match att_op {
                    0x12 => "WriteReq",
                    0x52 => "WriteCmd",
                    0x1B => "Notify",
                    0x1D => "Indicate",
                    _ => "ATT",
                };
                (
                    format!("ATT({op_name}:0x{attr_handle:04X})"),
                    &l2cap_payload[3..],
                )
            } else if l2cap_payload.len() > 3 {
                (format!("ATT(op=0x{att_op:02X})"), &l2cap_payload[1..])
            } else {
                return;
            };

        record_raw_and_scan(timestamp_us, direction, channel, body, trace);
    } else if cid >= 0x0040 {
        // Classic RFCOMM / dynamic L2CAP CID
        if let Some((dlci, rfcomm_payload)) = unwrap_rfcomm_uih(l2cap_payload) {
            trace.rfcomm_dlcis.insert(dlci);
            let channel = format!("RFCOMM(DLCI={dlci})");
            record_raw_and_scan(timestamp_us, direction, channel, rfcomm_payload, trace);
        } else {
            record_raw_and_scan(
                timestamp_us,
                direction,
                format!("L2CAP(0x{cid:04X})"),
                l2cap_payload,
                trace,
            );
        }
    }
}

fn unwrap_rfcomm_uih(buf: &[u8]) -> Option<(u8, &[u8])> {
    if buf.len() < 4 {
        return None;
    }
    let addr = buf[0];
    let ctrl = buf[1];
    // EA bit = 1 on 1-byte address; UIH frame control is 0xEF (P/F=0) or 0xFF (P/F=1)
    if (addr & 0x01) == 0 || (ctrl & 0xEF) != 0xEF {
        return None;
    }
    let dlci = addr >> 2;
    let has_credit = (ctrl & 0x10) != 0;
    let len_byte0 = buf[2];
    let (info_len, mut hdr_len) = if (len_byte0 & 0x01) == 1 {
        ((len_byte0 >> 1) as usize, 3usize)
    } else if buf.len() >= 5 {
        let len_low = (len_byte0 >> 1) as usize;
        let len_high = (buf[3] as usize) << 7;
        (len_low | len_high, 4usize)
    } else {
        return None;
    };
    if has_credit {
        hdr_len += 1;
    }
    // RFCOMM UIH terminates with a 1-byte FCS
    if buf.len() < hdr_len + info_len + 1 {
        return None;
    }
    Some((dlci, &buf[hdr_len..hdr_len + info_len]))
}

fn record_raw_and_scan(
    timestamp_us: i64,
    direction: &'static str,
    channel: String,
    body: &[u8],
    trace: &mut DecodedTrace,
) {
    if !body.is_empty() && trace.raw_samples.len() < MAX_RAW_SAMPLES {
        let shown = body.len().min(64);
        trace.raw_samples.push(RawControlSample {
            timestamp_us,
            direction,
            channel: channel.clone(),
            payload_hex: to_hex(&body[..shown]),
        });
    }
    scan_frames(timestamp_us, direction, &channel, body, &mut trace.packets);
}

fn scan_frames(
    timestamp_us: i64,
    direction: &'static str,
    channel: &str,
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
                channel: channel.to_string(),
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
                channel: channel.to_string(),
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

    fn push_btsnoop_record(log: &mut Vec<u8>, flags: u32, ts_us: i64, pkt: &[u8]) {
        log.extend_from_slice(&(pkt.len() as u32).to_be_bytes());
        log.extend_from_slice(&(pkt.len() as u32).to_be_bytes());
        log.extend_from_slice(&flags.to_be_bytes());
        log.extend_from_slice(&0u32.to_be_bytes());
        log.extend_from_slice(&ts_us.to_be_bytes());
        log.extend_from_slice(pkt);
    }

    #[test]
    fn decodes_fragmented_att_and_rfcomm_uih_and_exports_valid_registry() {
        let mut log = Vec::new();
        log.extend_from_slice(BTSNOOP_MAGIC);
        log.extend_from_slice(&1u32.to_be_bytes());
        log.extend_from_slice(&DATALINK_HCI_H4.to_be_bytes());

        // 1. Multi-fragment BLE ATT WriteCmd (handle 0x0024) carrying an RCSP frame
        let rcsp = RcspFrame {
            flags: 0xC0,
            opcode: 0x03,
            payload: vec![0x01, 0x02, 0x03, 0x04],
        }
        .encode();
        let mut att_pdu = Vec::new();
        att_pdu.extend_from_slice(&((3 + rcsp.len()) as u16).to_le_bytes());
        att_pdu.extend_from_slice(&0x0004u16.to_le_bytes());
        att_pdu.extend_from_slice(&[0x52, 0x24, 0x00]);
        att_pdu.extend_from_slice(&rcsp);

        let split = att_pdu.len() / 2;
        let mut acl_frag1 = vec![0x02, 0x40, 0x20]; // handle 0x040, PB=0x02 (start)
        acl_frag1.extend_from_slice(&(split as u16).to_le_bytes());
        acl_frag1.extend_from_slice(&att_pdu[..split]);
        push_btsnoop_record(&mut log, 0, 1000, &acl_frag1);

        let rem = att_pdu.len() - split;
        let mut acl_frag2 = vec![0x02, 0x40, 0x10]; // handle 0x040, PB=0x01 (continuation)
        acl_frag2.extend_from_slice(&(rem as u16).to_le_bytes());
        acl_frag2.extend_from_slice(&att_pdu[split..]);
        push_btsnoop_record(&mut log, 0, 1010, &acl_frag2);

        // 2. Classic RFCOMM UIH (DLCI=4 -> addr=(4<<2)|0x03=0x13, ctrl=0xEF) carrying UG1 frame
        let ug1 = Ug1Frame {
            cmd: 0x01,
            payload: vec![0x55],
        }
        .encode();
        let mut rfcomm = vec![0x13, 0xEF, ((ug1.len() as u8) << 1) | 0x01];
        rfcomm.extend_from_slice(&ug1);
        rfcomm.push(0x9A); // mock FCS byte

        let mut acl_rfcomm = vec![0x02, 0x41, 0x20]; // handle 0x041, PB=0x02
        acl_rfcomm.extend_from_slice(&((4 + rfcomm.len()) as u16).to_le_bytes());
        acl_rfcomm.extend_from_slice(&(rfcomm.len() as u16).to_le_bytes());
        acl_rfcomm.extend_from_slice(&0x0041u16.to_le_bytes());
        acl_rfcomm.extend_from_slice(&rfcomm);
        push_btsnoop_record(&mut log, 1, 2000, &acl_rfcomm);

        let trace = parse_btsnoop_detailed(&log).expect("valid synthetic btsnoop");
        assert_eq!(trace.packets.len(), 2);
        assert!(trace.att_handles.contains(&0x0024));
        assert!(trace.rfcomm_dlcis.contains(&4));
        assert_eq!(trace.packets[0].protocol, "RCSP");
        assert_eq!(trace.packets[0].opcode, 0x03);
        assert!(trace.packets[0].channel.contains("0x0024"));
        assert_eq!(trace.packets[1].protocol, "UG1");
        assert_eq!(trace.packets[1].opcode, 0x01);
        assert_eq!(trace.packets[1].channel, "RFCOMM(DLCI=4)");

        // Generated OpcodeRegistry JSON must round-trip cleanly and keep writes verified=false
        let registry = build_opcode_registry_from_trace(&trace).expect("build registry");
        let serialized = serde_json::to_string_pretty(&registry).expect("serialize");
        let parsed = OpcodeRegistry::from_json_str(&serialized).expect("must parse back");
        assert!(parsed.ug1.opcodes.contains_key("discovered_0x01"));
        assert!(parsed.rcsp.opcodes.contains_key("discovered_0x03"));
        assert!(!parsed.ug1.opcodes["discovered_0x01"].verified);
    }

    proptest::proptest! {
        #[test]
        fn fuzz_btsnoop_parser_never_panics(data in proptest::collection::vec(proptest::prelude::any::<u8>(), 0..512)) {
            let _ = parse_btsnoop_detailed(&data);
        }
    }
}
