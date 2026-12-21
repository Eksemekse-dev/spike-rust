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
pub const PROGRAM_ACTION_START: u8 = 0x00;
pub const PROGRAM_ACTION_STOP: u8 = 0x01;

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
    InvalidProgramSlot(u8),
    InvalidProgramAction(u8),
    InvalidFileName,
    InvalidChunkSize,
    ChunkTooLarge,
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
            Self::InvalidProgramSlot(v) => write!(f, "invalid SPIKE program slot: {v}"),
            Self::InvalidProgramAction(v) => write!(f, "invalid SPIKE program action: {v}"),
            Self::InvalidFileName => write!(f, "file name must be 1..31 UTF-8 bytes and contain no NUL"),
            Self::InvalidChunkSize => write!(f, "SPIKE maximum chunk size must be at least four bytes"),
            Self::ChunkTooLarge => write!(f, "transfer chunk exceeds the uint16 payload length"),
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


/// Calculates the SPIKE Prime CRC-32. The input is zero-padded to a
/// four-byte boundary before applying the reflected IEEE CRC-32 polynomial.
/// `previous` allows callers to continue a running checksum across chunks.
pub fn crc32_spike(data: &[u8], previous: u32) -> u32 {
    let mut crc = !previous;
    let padding = (4 - (data.len() % 4)) % 4;
    for byte in data.iter().copied().chain(core::iter::repeat(0).take(padding)) {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 != 0 { (crc >> 1) ^ 0xEDB8_8320 } else { crc >> 1 };
        }
    }
    !crc
}

/// Builds the StartFileUploadRequest payload (before frame encoding).
pub fn start_file_upload_payload(
    file_name: &str,
    slot: u8,
    file_data: &[u8],
) -> Result<Vec<u8>, ProtocolError> {
    if slot >= 20 { return Err(ProtocolError::InvalidProgramSlot(slot)); }
    let name = file_name.as_bytes();
    if name.is_empty() || name.len() > 31 || name.contains(&0) {
        return Err(ProtocolError::InvalidFileName);
    }

    let mut payload = Vec::with_capacity(38);
    payload.push(MSG_START_FILE_UPLOAD_REQUEST);
    let mut name_field = [0u8; 32];
    name_field[..name.len()].copy_from_slice(name);
    payload.extend_from_slice(&name_field);
    payload.push(slot);
    payload.extend_from_slice(&crc32_spike(file_data, 0).to_le_bytes());
    Ok(payload)
}

/// Builds one TransferChunkRequest payload (before frame encoding).
pub fn transfer_chunk_payload(chunk: &[u8], running_crc: u32) -> Result<Vec<u8>, ProtocolError> {
    if chunk.len() > u16::MAX as usize { return Err(ProtocolError::ChunkTooLarge); }
    let mut payload = Vec::with_capacity(7 + chunk.len());
    payload.push(MSG_TRANSFER_CHUNK_REQUEST);
    payload.extend_from_slice(&running_crc.to_le_bytes());
    payload.extend_from_slice(&(chunk.len() as u16).to_le_bytes());
    payload.extend_from_slice(chunk);
    Ok(payload)
}

/// Creates a complete, validated file-upload plan. Non-final chunks are kept
/// four-byte aligned so the running CRC matches the checksum of the padded file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UploadPlan {
    pub start_payload: Vec<u8>,
    pub transfer_payloads: Vec<Vec<u8>>,
    pub final_crc32: u32,
    pub total_bytes: usize,
}

pub fn build_upload_plan(
    file_name: &str,
    slot: u8,
    file_data: &[u8],
    max_chunk_size: u16,
) -> Result<UploadPlan, ProtocolError> {
    if max_chunk_size < 4 { return Err(ProtocolError::InvalidChunkSize); }
    let chunk_size = (usize::from(max_chunk_size) / 4) * 4;
    let final_crc32 = crc32_spike(file_data, 0);
    let start_payload = start_file_upload_payload(file_name, slot, file_data)?;
    let mut transfer_payloads = Vec::new();
    let mut running_crc = 0u32;

    for chunk in file_data.chunks(chunk_size) {
        running_crc = crc32_spike(chunk, running_crc);
        transfer_payloads.push(transfer_chunk_payload(chunk, running_crc)?);
    }

    debug_assert_eq!(running_crc, final_crc32);
    Ok(UploadPlan {
        start_payload,
        transfer_payloads,
        final_crc32,
        total_bytes: file_data.len(),
    })
}

/// Builds a ProgramFlowRequest payload. Slot indices are 0 through 19.
pub fn program_flow_payload(action: u8, slot: u8) -> Result<Vec<u8>, ProtocolError> {
    if slot >= 20 { return Err(ProtocolError::InvalidProgramSlot(slot)); }
    if action != PROGRAM_ACTION_START && action != PROGRAM_ACTION_STOP {
        return Err(ProtocolError::InvalidProgramAction(action));
    }
    Ok(vec![MSG_PROGRAM_FLOW_REQUEST, action, slot])
}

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
    fn spike_crc32_uses_four_byte_zero_padding() {
        assert_eq!(crc32_spike(b"123456789", 0), 0x77D5_5834);
    }
    #[test]
    fn upload_plan_has_aligned_running_crc_and_chunk_payloads() {
        let data = b"abcdefghijklmnopqrst";
        let plan = build_upload_plan("main.py", 3, data, 9).unwrap();
        assert_eq!(plan.total_bytes, data.len());
        assert_eq!(plan.final_crc32, crc32_spike(data, 0));
        assert_eq!(plan.transfer_payloads.len(), 3);
        assert_eq!(u16::from_le_bytes([plan.transfer_payloads[0][5], plan.transfer_payloads[0][6]]), 8);
        assert_eq!(u16::from_le_bytes([plan.transfer_payloads[1][5], plan.transfer_payloads[1][6]]), 8);
        assert_eq!(u16::from_le_bytes([plan.transfer_payloads[2][5], plan.transfer_payloads[2][6]]), 4);
        assert_eq!(u32::from_le_bytes(plan.transfer_payloads[2][1..5].try_into().unwrap()), plan.final_crc32);
    }
    #[test]
    fn upload_request_has_fixed_filename_field_and_crc() {
        let payload = start_file_upload_payload("main.py", 2, b"abc").unwrap();
        assert_eq!(payload.len(), 38);
        assert_eq!(payload[0], MSG_START_FILE_UPLOAD_REQUEST);
        assert_eq!(&payload[1..9], b"main.py\0");
        assert_eq!(payload[33], 2);
        assert_eq!(u32::from_le_bytes(payload[34..38].try_into().unwrap()), crc32_spike(b"abc", 0));
    }
    #[test]
    fn upload_plan_rejects_invalid_slot_and_too_small_chunk_size() {
        assert_eq!(build_upload_plan("main.py", 20, b"x", 8), Err(ProtocolError::InvalidProgramSlot(20)));
        assert_eq!(build_upload_plan("main.py", 0, b"x", 3), Err(ProtocolError::InvalidChunkSize));
    }
    #[test]
    fn program_flow_payload_checks_slot() {
        assert_eq!(program_flow_payload(PROGRAM_ACTION_START, 4).unwrap(), [MSG_PROGRAM_FLOW_REQUEST, 0, 4]);
        assert_eq!(program_flow_payload(PROGRAM_ACTION_STOP, 20), Err(ProtocolError::InvalidProgramSlot(20)));
    }

    #[test]
    fn program_flow_payload_rejects_unknown_action() {
        assert_eq!(program_flow_payload(2, 0), Err(ProtocolError::InvalidProgramAction(2)));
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
