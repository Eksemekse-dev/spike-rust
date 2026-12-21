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
    InvalidPacketSize,
    FrameTooLarge,
    PrioritySyncError,
}

impl fmt::Display for ProtocolError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyFrame => write!(f, "empty SPIKE frame"),
            Self::MissingEndDelimiter => write!(f, "missing SPIKE frame end delimiter"),
            Self::InvalidCodeWord(v) => write!(f, "invalid COBS code word: {v:#04x}"),
            Self::TruncatedBlock => write!(f, "truncated COBS block"),
            Self::InvalidInfoResponse => write!(f, "invalid InfoResponse payload"),
            Self::InvalidPacketSize => write!(f, "maximum BLE packet size must be greater than zero"),
            Self::FrameTooLarge => write!(f, "SPIKE frame exceeded the configured buffer limit"),
            Self::PrioritySyncError => write!(f, "unexpected high-priority start delimiter"),
        }
    }
}
impl std::error::Error for ProtocolError {}

/// Encodes one low-priority frame using the published SPIKE Prime wire format.
pub fn encode_frame(payload: &[u8]) -> Vec<u8> {
    encode_frame_with_priority(payload, false)
}

/// Encodes a frame, optionally adding the high-priority start delimiter.
pub fn encode_frame_with_priority(payload: &[u8], high_priority: bool) -> Vec<u8> {
    let mut encoded = cobs_encode(payload);
    for byte in &mut encoded { *byte ^= 0x03; }
    if high_priority { encoded.insert(0, 0x01); }
    encoded.push(0x02);
    encoded
}

/// Splits a complete encoded frame into BLE writes that respect the negotiated
/// maximum packet size. A zero limit is rejected rather than causing a loop.
pub fn packetize_frame(frame: &[u8], max_packet_size: usize) -> Result<Vec<Vec<u8>>, ProtocolError> {
    if max_packet_size == 0 { return Err(ProtocolError::InvalidPacketSize); }
    Ok(frame.chunks(max_packet_size).map(|part| part.to_vec()).collect())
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

/// Creates the initial handshake request. Send it after enabling TX
/// notifications and connecting to the hub.
pub fn info_request_frame() -> Vec<u8> {
    encode_frame(&[MSG_INFO_REQUEST])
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Priority { High, Low }

/// Incremental decoder for arbitrary BLE notification boundaries. It preserves
/// an interrupted low-priority frame while a high-priority frame is received.
pub struct FrameAssembler {
    active: Option<Priority>,
    high: Vec<u8>,
    low: Vec<u8>,
    max_frame_len: usize,
}

impl Default for FrameAssembler {
    fn default() -> Self { Self::new(64 * 1024) }
}

impl FrameAssembler {
    pub fn new(max_frame_len: usize) -> Self {
        Self { active: Some(Priority::Low), high: Vec::new(), low: Vec::new(), max_frame_len }
    }

    /// Feed a notification fragment and return every complete decoded payload.
    /// Errors are reported per frame; subsequent bytes can still be processed.
    pub fn feed(&mut self, bytes: &[u8]) -> Vec<Result<Vec<u8>, ProtocolError>> {
        let mut completed = Vec::new();
        for &byte in bytes {
            match byte {
                0x01 => {
                    if self.active == Some(Priority::High) {
                        self.high.clear();
                        self.low.clear();
                        self.active = Some(Priority::High);
                        completed.push(Err(ProtocolError::PrioritySyncError));
                    } else {
                        self.high.clear();
                        self.active = Some(Priority::High);
                    }
                    self.high.push(0x01);
                }
                0x02 => {
                    match self.active {
                        None => self.active = Some(Priority::Low),
                        Some(Priority::High) => {
                            self.high.push(0x02);
                            let frame = core::mem::take(&mut self.high);
                            completed.push(decode_frame(&frame));
                            self.active = Some(Priority::Low);
                        }
                        Some(Priority::Low) => {
                            // A leading 0x02 starts/resumes the low-priority
                            // queue. When bytes are already buffered it closes
                            // the current frame. This also supports streams
                            // whose first frame arrives without an initial
                            // queue delimiter.
                            if self.low.is_empty() {
                                self.active = Some(Priority::Low);
                            } else {
                                self.low.push(0x02);
                                let frame = core::mem::take(&mut self.low);
                                completed.push(decode_frame(&frame));
                                self.active = Some(Priority::Low);
                            }
                        }
                    }
                }
                _ => match self.active {
                    Some(Priority::High) => self.high.push(byte),
                    Some(Priority::Low) => self.low.push(byte),
                    None => {}
                },
            }

            let too_large = match self.active {
                Some(Priority::High) => self.high.len() > self.max_frame_len,
                Some(Priority::Low) => self.low.len() > self.max_frame_len,
                None => false,
            };
            if too_large {
                match self.active {
                    Some(Priority::High) => self.high.clear(),
                    Some(Priority::Low) => self.low.clear(),
                    None => {}
                }
                self.active = None;
                completed.push(Err(ProtocolError::FrameTooLarge));
            }
        }
        completed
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
    #[test]
    fn info_request_has_documented_payload() {
        assert_eq!(decode_frame(&info_request_frame()).unwrap(), [MSG_INFO_REQUEST]);
    }
    #[test]
    fn packetization_respects_negotiated_limit() {
        let frame = [1, 2, 3, 4, 5];
        let packets = packetize_frame(&frame, 2).unwrap();
        assert_eq!(packets, vec![vec![1, 2], vec![3, 4], vec![5]]);
        assert_eq!(packetize_frame(&frame, 0), Err(ProtocolError::InvalidPacketSize));
    }
    #[test]
    fn assembler_handles_split_and_concatenated_frames() {
        let first = encode_frame(&[0x21, b'h', b'i']);
        let second = encode_frame(&[0x21, b'o', b'k']);
        let mut assembler = FrameAssembler::default();
        assert!(assembler.feed(&first[..2]).is_empty());
        let mut results = assembler.feed(&first[2..]);
        results.extend(assembler.feed(&second));
        assert_eq!(results, vec![Ok(vec![0x21, b'h', b'i']), Ok(vec![0x21, b'o', b'k'])]);
    }
    #[test]
    fn assembler_accepts_initial_low_queue_delimiter() {
        let frame = encode_frame(&[0x21, b'o', b'k']);
        let mut stream = vec![0x02];
        stream.extend_from_slice(&frame);
        let mut assembler = FrameAssembler::default();
        assert_eq!(assembler.feed(&stream), vec![Ok(vec![0x21, b'o', b'k'])]);
    }

    #[test]
    fn assembler_preserves_interrupted_low_priority_frame() {
        let low = encode_frame(&[0x21, b'l', b'o', b'w']);
        let high = encode_frame_with_priority(&[0x01, b'h', b'i'], true);
        let mut stream = low[..low.len() - 1].to_vec();
        stream.extend_from_slice(&high);
        stream.push(0x02);
        let mut assembler = FrameAssembler::default();
        let results = assembler.feed(&stream);
        assert_eq!(results, vec![
            Ok(vec![0x01, b'h', b'i']),
            Ok(vec![0x21, b'l', b'o', b'w']),
        ]);
    }
}
