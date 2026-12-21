//! Independent implementation of the public LEGO SPIKE Prime BLE framing.
//! Protocol reference: https://lego.github.io/spike-prime-docs/
//! No Pybricks or LEGO example source code is copied into this crate.

use core::fmt;

pub const SERVICE_UUID: &str = "0000FD02-0000-1000-8000-00805F9B34FB";
pub const RX_CHARACTERISTIC_UUID: &str = "0000FD02-0001-1000-8000-00805F9B34FB";
pub const TX_CHARACTERISTIC_UUID: &str = "0000FD02-0002-1000-8000-00805F9B34FB";

pub const MSG_INFO_REQUEST: u8 = 0x00;
pub const MSG_INFO_RESPONSE: u8 = 0x01;
pub const MSG_START_FILE_UPLOAD_REQUEST: u8 = 0x0C;
pub const MSG_TRANSFER_CHUNK_REQUEST: u8 = 0x10;
pub const MSG_PROGRAM_FLOW_REQUEST: u8 = 0x1E;
pub const MSG_CONSOLE_NOTIFICATION: u8 = 0x21;
pub const MSG_DEVICE_NOTIFICATION_REQUEST: u8 = 0x28;
pub const MSG_DEVICE_NOTIFICATION: u8 = 0x3C;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProtocolError {
    EmptyFrame,
    MissingEndDelimiter,
    InvalidCodeWord(u8),
    TruncatedBlock,
    InvalidInfoResponse,
}

impl fmt::Display for ProtocolError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyFrame => write!(f, "empty SPIKE frame"),
            Self::MissingEndDelimiter => write!(f, "missing SPIKE frame end delimiter"),
            Self::InvalidCodeWord(v) => write!(f, "invalid COBS code word: {v:#04x}"),
            Self::TruncatedBlock => write!(f, "truncated COBS block"),
            Self::InvalidInfoResponse => write!(f, "invalid InfoResponse payload"),
        }
    }
}
impl std::error::Error for ProtocolError {}

/// Encodes one low-priority frame using the published SPIKE Prime wire format.
pub fn encode_frame(payload: &[u8]) -> Vec<u8> {
    let mut encoded = cobs_encode(payload);
    for byte in &mut encoded { *byte ^= 0x03; }
    encoded.push(0x02);
    encoded
}

/// Decodes a complete frame. An optional high-priority prefix is accepted.
pub fn decode_frame(frame: &[u8]) -> Result<Vec<u8>, ProtocolError> {
    if frame.is_empty() { return Err(ProtocolError::EmptyFrame); }
    if frame.last() != Some(&0x02) { return Err(ProtocolError::MissingEndDelimiter); }
    let start = usize::from(frame.first() == Some(&0x01));
    let end = frame.len() - 1;
    if start >= end { return Err(ProtocolError::EmptyFrame); }
    let mut data = frame[start..end].to_vec();
    for byte in &mut data { *byte ^= 0x03; }
    cobs_decode(&data)
}

fn cobs_encode(input: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(input.len() + input.len() / 84 + 1);
    let mut code_index = 0usize;
    let mut block_size = 1usize;
    out.push(0);
    for &byte in input {
        if byte > 2 {
            out.push(byte);
            block_size += 1;
        }
        if byte <= 2 || block_size > 84 {
            out[code_index] = if byte <= 2 {
                (block_size + 2 + usize::from(byte) * 84) as u8
            } else { 0xFF };
            code_index = out.len();
            out.push(0);
            block_size = 1;
        }
    }
    out[code_index] = (block_size + 2) as u8;
    out
}

fn cobs_decode(input: &[u8]) -> Result<Vec<u8>, ProtocolError> {
    if input.is_empty() { return Err(ProtocolError::EmptyFrame); }
    let mut out = Vec::with_capacity(input.len());
    let mut index = 0usize;
    while index < input.len() {
        let code = input[index];
        if code < 3 { return Err(ProtocolError::InvalidCodeWord(code)); }
        index += 1;
        let (delimiter, count) = if code == 0xFF {
            (None, 84usize)
        } else {
            let raw = usize::from(code - 2);
            let d = raw / 84;
            let rem = raw % 84;
            if rem == 0 && d > 0 { (Some((d - 1) as u8), 83usize) }
            else { (Some(d as u8), rem - 1) }
        };
        if index + count > input.len() { return Err(ProtocolError::TruncatedBlock); }
        out.extend_from_slice(&input[index..index + count]);
        index += count;
        if let Some(value) = delimiter {
            if index < input.len() { out.push(value); }
        }
    }
    Ok(out)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HubInfo {
    pub rpc_major: u8,
    pub rpc_minor: u8,
    pub rpc_build: u16,
    pub firmware_major: u8,
    pub firmware_minor: u8,
    pub firmware_build: u16,
    pub max_packet_size: u16,
    pub max_message_size: u16,
    pub max_chunk_size: u16,
    pub product_group: u16,
}

impl HubInfo {
    /// Parses the 17-byte InfoResponse payload, including its message type.
    pub fn parse(p: &[u8]) -> Result<Self, ProtocolError> {
        if p.len() != 17 || p[0] != MSG_INFO_RESPONSE {
            return Err(ProtocolError::InvalidInfoResponse);
        }
        let u16_at = |i| u16::from_le_bytes([p[i], p[i + 1]]);
        Ok(Self {
            rpc_major: p[1], rpc_minor: p[2], rpc_build: u16_at(3),
            firmware_major: p[5], firmware_minor: p[6], firmware_build: u16_at(7),
            max_packet_size: u16_at(9), max_message_size: u16_at(11),
            max_chunk_size: u16_at(13), product_group: u16_at(15),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn round_trip_control_bytes() {
        let p = [0, 1, 2, 3, 16, 255, 0];
        assert_eq!(decode_frame(&encode_frame(&p)).unwrap(), p);
    }
    #[test]
    fn round_trip_every_byte_value() {
        let p: Vec<u8> = (0..=255).collect();
        assert_eq!(decode_frame(&encode_frame(&p)).unwrap(), p);
    }
    #[test]
    fn round_trip_multiple_cobs_blocks() {
        let p = vec![0x55; 500];
        assert_eq!(decode_frame(&encode_frame(&p)).unwrap(), p);
    }
    #[test]
    fn rejects_missing_terminator() {
        assert_eq!(decode_frame(&[0x03]), Err(ProtocolError::MissingEndDelimiter));
    }
    #[test]
    fn parses_info_response() {
        let p = [1, 1, 2, 3, 0, 4, 5, 6, 0, 20, 0, 30, 0, 10, 0, 0, 0];
        let info = HubInfo::parse(&p).unwrap();
        assert_eq!(info.max_packet_size, 20);
        assert_eq!(info.max_message_size, 30);
        assert_eq!(info.max_chunk_size, 10);
        assert_eq!(info.product_group, 0);
    }
}
