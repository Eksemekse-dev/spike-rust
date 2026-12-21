#![no_std]

//! Hardware-independent native runtime, binary executable format (`SPRB`),
//! and deterministic bytecode VM for LEGO SPIKE Prime (STM32F413 Cortex-M4F).

pub const SPRB_MAGIC: [u8; 4] = *b"SPRB";
pub const SPRB_VERSION: u16 = 1;
pub const SPRB_ARCH_STM32F413: u16 = 0x413F;
pub const SPRB_HEADER_LEN: usize = 24;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Port {
    A = 0,
    B = 1,
    C = 2,
    D = 3,
    E = 4,
    F = 5,
}

impl Port {
    pub const fn from_u8(v: u8) -> Option<Self> {
        match v {
            0 => Some(Self::A),
            1 => Some(Self::B),
            2 => Some(Self::C),
            3 => Some(Self::D),
            4 => Some(Self::E),
            5 => Some(Self::F),
            _ => None,
        }
    }

    pub const fn letter(self) -> char {
        match self {
            Self::A => 'A',
            Self::B => 'B',
            Self::C => 'C',
            Self::D => 'D',
            Self::E => 'E',
            Self::F => 'F',
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MotorCommand {
    pub port: Port,
    /// Signed percentage in the inclusive range -100..=100.
    pub speed_percent: i8,
}

impl MotorCommand {
    pub const fn new(port: Port, speed_percent: i8) -> Option<Self> {
        if speed_percent < -100 || speed_percent > 100 {
            None
        } else {
            Some(Self { port, speed_percent })
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum SensorKind {
    DistanceMm = 0,
    ForceMilliNewtons = 1,
    ColorId = 2,
    ReflectedLight = 3,
}

impl SensorKind {
    pub const fn from_u8(v: u8) -> Option<Self> {
        match v {
            0 => Some(Self::DistanceMm),
            1 => Some(Self::ForceMilliNewtons),
            2 => Some(Self::ColorId),
            3 => Some(Self::ReflectedLight),
            _ => None,
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::DistanceMm => "distance_mm",
            Self::ForceMilliNewtons => "force_n",
            Self::ColorId => "color",
            Self::ReflectedLight => "reflection",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SensorValue {
    ForceMilliNewtons(u16),
    DistanceMillimeters(u16),
    ReflectedLightPercent(u8),
    ColorId(u8),
    MotorPositionDegrees(i32),
}

impl SensorValue {
    pub const fn as_i32(self) -> i32 {
        match self {
            Self::ForceMilliNewtons(v) => v as i32,
            Self::DistanceMillimeters(v) => v as i32,
            Self::ReflectedLightPercent(v) => v as i32,
            Self::ColorId(v) => v as i32,
            Self::MotorPositionDegrees(v) => v,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LightCommand {
    /// 5x5 display brightness, each value 0..=10.
    pub pixels: [u8; 25],
}

impl LightCommand {
    pub const fn new(pixels: [u8; 25]) -> Option<Self> {
        let mut i = 0;
        while i < 25 {
            if pixels[i] > 10 {
                return None;
            }
            i += 1;
        }
        Some(Self { pixels })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RuntimeError {
    InvalidProgram,
    BadMagic,
    UnsupportedVersion,
    UnsupportedArch,
    BadChecksum,
    InvalidOpcode(u8),
    TruncatedInstruction,
    OutOfBoundsJump,
    InvalidOperand,
    StepLimitExceeded,
}

/// Hardware contract implemented by the STM32F413 bare-metal BSP and desktop test mocks.
pub trait HubIo {
    type Error;

    fn set_motor(&mut self, command: MotorCommand) -> Result<(), Self::Error>;
    fn read_sensor(&mut self, port: Port, kind: SensorKind) -> Result<Option<SensorValue>, Self::Error>;
    fn set_light_matrix(&mut self, command: LightCommand) -> Result<(), Self::Error>;
    fn set_pixel(&mut self, x: u8, y: u8, brightness: u8) -> Result<(), Self::Error>;
    fn write_text(&mut self, text: &str) -> Result<(), Self::Error>;
    fn log(&mut self, message: &str);
    fn sleep_ms(&mut self, ms: u32);
}

/// Opcodes for the native `SPRB` program image (fixed-width 8-byte instruction words).
/// Layout per instruction: `[opcode, a, b, c, imm_le0, imm_le1, imm_le2, imm_le3]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Opcode {
    Nop = 0x00,
    Halt = 0x01,
    Log = 0x02,
    MotorRun = 0x03,
    MotorStop = 0x04,
    ReadSensor = 0x05,
    LightWrite = 0x06,
    LightPixel = 0x07,
    LightClear = 0x08,
    SleepMs = 0x09,
    SetReg = 0x0A,
    AddReg = 0x0B,
    Jump = 0x0C,
    CmpImm = 0x0D,
    JumpIfTrue = 0x0E,
    JumpIfFalse = 0x0F,
    LogReg = 0x10,
}

impl Opcode {
    pub const fn from_u8(v: u8) -> Option<Self> {
        match v {
            0x00 => Some(Self::Nop),
            0x01 => Some(Self::Halt),
            0x02 => Some(Self::Log),
            0x03 => Some(Self::MotorRun),
            0x04 => Some(Self::MotorStop),
            0x05 => Some(Self::ReadSensor),
            0x06 => Some(Self::LightWrite),
            0x07 => Some(Self::LightPixel),
            0x08 => Some(Self::LightClear),
            0x09 => Some(Self::SleepMs),
            0x0A => Some(Self::SetReg),
            0x0B => Some(Self::AddReg),
            0x0C => Some(Self::Jump),
            0x0D => Some(Self::CmpImm),
            0x0E => Some(Self::JumpIfTrue),
            0x0F => Some(Self::JumpIfFalse),
            0x10 => Some(Self::LogReg),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SprbHeader {
    pub version: u16,
    pub arch: u16,
    pub flags: u32,
    pub code_len: u32,
    pub const_len: u32,
    pub crc32: u32,
}

/// IEEE 802.3 CRC-32 (`no_std`, no lookup table required).
pub fn crc32_ieee(bytes: &[u8], initial: u32) -> u32 {
    let mut crc = !initial;
    for &b in bytes {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

pub const fn encode_insn(op: Opcode, a: u8, b: u8, c: u8, imm: u32) -> [u8; 8] {
    let bytes = imm.to_le_bytes();
    [op as u8, a, b, c, bytes[0], bytes[1], bytes[2], bytes[3]]
}

pub fn parse_sprb<'a>(image: &'a [u8]) -> Result<(SprbHeader, &'a [u8], &'a [u8]), RuntimeError> {
    if image.len() < SPRB_HEADER_LEN {
        return Err(RuntimeError::InvalidProgram);
    }
    if image[0..4] != SPRB_MAGIC {
        return Err(RuntimeError::BadMagic);
    }
    let u16_at = |i: usize| u16::from_le_bytes([image[i], image[i + 1]]);
    let u32_at = |i: usize| u32::from_le_bytes([image[i], image[i + 1], image[i + 2], image[i + 3]]);

    let header = SprbHeader {
        version: u16_at(4),
        arch: u16_at(6),
        flags: u32_at(8),
        code_len: u32_at(12),
        const_len: u32_at(16),
        crc32: u32_at(20),
    };

    if header.version != SPRB_VERSION {
        return Err(RuntimeError::UnsupportedVersion);
    }
    if header.arch != SPRB_ARCH_STM32F413 {
        return Err(RuntimeError::UnsupportedArch);
    }

    let code_len = header.code_len as usize;
    let const_len = header.const_len as usize;
    if code_len % 8 != 0 {
        return Err(RuntimeError::TruncatedInstruction);
    }
    let expected_total = SPRB_HEADER_LEN
        .checked_add(code_len)
        .and_then(|n| n.checked_add(const_len))
        .ok_or(RuntimeError::InvalidProgram)?;
    if image.len() != expected_total {
        return Err(RuntimeError::InvalidProgram);
    }

    let crc = crc32_ieee(&image[0..20], 0);
    let crc = crc32_ieee(&image[SPRB_HEADER_LEN..], crc);
    if crc != header.crc32 {
        return Err(RuntimeError::BadChecksum);
    }

    let code = &image[SPRB_HEADER_LEN..SPRB_HEADER_LEN + code_len];
    let consts = &image[SPRB_HEADER_LEN + code_len..];
    Ok((header, code, consts))
}

/// Deterministic `no_std` VM that executes compiled `SPRB` programs directly on the hub.
pub struct Vm<'a> {
    code: &'a [u8],
    consts: &'a [u8],
    pc: usize,
    regs: [i32; 16],
    cond: bool,
    steps: u64,
}

impl<'a> Vm<'a> {
    pub fn new(image: &'a [u8]) -> Result<Self, RuntimeError> {
        let (_, code, consts) = parse_sprb(image)?;
        Ok(Self {
            code,
            consts,
            pc: 0,
            regs: [0; 16],
            cond: false,
            steps: 0,
        })
    }

    pub const fn regs(&self) -> &[i32; 16] {
        &self.regs
    }

    pub const fn steps(&self) -> u64 {
        self.steps
    }

    pub fn run<H: HubIo>(&mut self, hub: &mut H, max_steps: Option<u64>) -> Result<(), RuntimeError> {
        while self.pc < self.code.len() {
            if let Some(limit) = max_steps {
                if self.steps >= limit {
                    return Err(RuntimeError::StepLimitExceeded);
                }
            }
            if self.pc + 8 > self.code.len() {
                return Err(RuntimeError::TruncatedInstruction);
            }
            let word = &self.code[self.pc..self.pc + 8];
            let op = Opcode::from_u8(word[0]).ok_or(RuntimeError::InvalidOpcode(word[0]))?;
            let a = word[1];
            let b = word[2];
            let c = word[3];
            let imm = u32::from_le_bytes([word[4], word[5], word[6], word[7]]);
            self.steps += 1;

            match op {
                Opcode::Nop => self.pc += 8,
                Opcode::Halt => break,
                Opcode::Log => {
                    let s = self.read_str(imm)?;
                    hub.log(s);
                    self.pc += 8;
                }
                Opcode::MotorRun => {
                    let port = Port::from_u8(a).ok_or(RuntimeError::InvalidOperand)?;
                    let cmd = MotorCommand::new(port, b as i8).ok_or(RuntimeError::InvalidOperand)?;
                    let _ = hub.set_motor(cmd);
                    self.pc += 8;
                }
                Opcode::MotorStop => {
                    let port = Port::from_u8(a).ok_or(RuntimeError::InvalidOperand)?;
                    let cmd = MotorCommand { port, speed_percent: 0 };
                    let _ = hub.set_motor(cmd);
                    self.pc += 8;
                }
                Opcode::ReadSensor => {
                    let port = Port::from_u8(a).ok_or(RuntimeError::InvalidOperand)?;
                    let kind = SensorKind::from_u8(b).ok_or(RuntimeError::InvalidOperand)?;
                    let reg = usize::from(c);
                    if reg >= self.regs.len() {
                        return Err(RuntimeError::InvalidOperand);
                    }
                    if let Ok(Some(val)) = hub.read_sensor(port, kind) {
                        self.regs[reg] = val.as_i32();
                    } else {
                        self.regs[reg] = -1;
                    }
                    self.pc += 8;
                }
                Opcode::LightWrite => {
                    let s = self.read_str(imm)?;
                    let _ = hub.write_text(s);
                    self.pc += 8;
                }
                Opcode::LightPixel => {
                    if a >= 5 || b >= 5 || c > 10 {
                        return Err(RuntimeError::InvalidOperand);
                    }
                    let _ = hub.set_pixel(a, b, c);
                    self.pc += 8;
                }
                Opcode::LightClear => {
                    let _ = hub.set_light_matrix(LightCommand { pixels: [0; 25] });
                    self.pc += 8;
                }
                Opcode::SleepMs => {
                    hub.sleep_ms(imm);
                    self.pc += 8;
                }
                Opcode::SetReg => {
                    let reg = usize::from(a);
                    if reg >= self.regs.len() {
                        return Err(RuntimeError::InvalidOperand);
                    }
                    self.regs[reg] = imm as i32;
                    self.pc += 8;
                }
                Opcode::AddReg => {
                    let reg = usize::from(a);
                    if reg >= self.regs.len() {
                        return Err(RuntimeError::InvalidOperand);
                    }
                    self.regs[reg] = self.regs[reg].wrapping_add(imm as i32);
                    self.pc += 8;
                }
                Opcode::Jump => {
                    let target = imm as usize;
                    if target % 8 != 0 || target > self.code.len() {
                        return Err(RuntimeError::OutOfBoundsJump);
                    }
                    self.pc = target;
                }
                Opcode::CmpImm => {
                    let reg = usize::from(a);
                    if reg >= self.regs.len() {
                        return Err(RuntimeError::InvalidOperand);
                    }
                    let lhs = self.regs[reg];
                    let rhs = imm as i32;
                    self.cond = match b {
                        0 => lhs < rhs,
                        1 => lhs == rhs,
                        2 => lhs > rhs,
                        3 => lhs != rhs,
                        4 => lhs >= rhs,
                        5 => lhs <= rhs,
                        _ => return Err(RuntimeError::InvalidOperand),
                    };
                    self.pc += 8;
                }
                Opcode::JumpIfTrue => {
                    if self.cond {
                        let target = imm as usize;
                        if target % 8 != 0 || target > self.code.len() {
                            return Err(RuntimeError::OutOfBoundsJump);
                        }
                        self.pc = target;
                    } else {
                        self.pc += 8;
                    }
                }
                Opcode::JumpIfFalse => {
                    if !self.cond {
                        let target = imm as usize;
                        if target % 8 != 0 || target > self.code.len() {
                            return Err(RuntimeError::OutOfBoundsJump);
                        }
                        self.pc = target;
                    } else {
                        self.pc += 8;
                    }
                }
                Opcode::LogReg => {
                    let reg = usize::from(a);
                    if reg >= self.regs.len() {
                        return Err(RuntimeError::InvalidOperand);
                    }
                    let mut buf = [0u8; 64];
                    let label = self.read_str(imm)?;
                    let val = self.regs[reg];
                    let len = format_log_reg(&mut buf, label, val);
                    if let Ok(s) = core::str::from_utf8(&buf[..len]) {
                        hub.log(s);
                    }
                    self.pc += 8;
                }
            }
        }
        Ok(())
    }

    fn read_str(&self, packed: u32) -> Result<&'a str, RuntimeError> {
        let off = (packed >> 16) as usize;
        let len = (packed & 0xFFFF) as usize;
        let end = off.checked_add(len).ok_or(RuntimeError::InvalidOperand)?;
        let slice = self.consts.get(off..end).ok_or(RuntimeError::InvalidOperand)?;
        core::str::from_utf8(slice).map_err(|_| RuntimeError::InvalidOperand)
    }
}

fn format_log_reg(buf: &mut [u8; 64], label: &str, mut val: i32) -> usize {
    let mut pos = 0usize;
    for &b in label.as_bytes() {
        if pos >= 44 { break; }
        buf[pos] = b;
        pos += 1;
    }
    for &b in b": " {
        if pos < 64 { buf[pos] = b; pos += 1; }
    }
    if val < 0 {
        if pos < 64 { buf[pos] = b'-'; pos += 1; }
        val = val.wrapping_neg();
    }
    let mut digits = [0u8; 12];
    let mut d = 0usize;
    let mut u = val as u32;
    if u == 0 {
        digits[0] = b'0';
        d = 1;
    } else {
        while u > 0 {
            digits[d] = b'0' + (u % 10) as u8;
            u /= 10;
            d += 1;
        }
    }
    while d > 0 && pos < 64 {
        d -= 1;
        buf[pos] = digits[d];
        pos += 1;
    }
    pos
}

/// Built-in default native heartbeat program baked into flash when slot 0 is empty.
/// Blinks center LED pixel `(2,2)` smoothly without MicroPython.
pub const BUILTIN_HEARTBEAT_SPRB: [u8; SPRB_HEADER_LEN + 5 * 8] = {
    let i0 = encode_insn(Opcode::LightPixel, 2, 2, 10, 0);
    let i1 = encode_insn(Opcode::SleepMs, 0, 0, 0, 300);
    let i2 = encode_insn(Opcode::LightClear, 0, 0, 0, 0);
    let i3 = encode_insn(Opcode::SleepMs, 0, 0, 0, 300);
    let i4 = encode_insn(Opcode::Jump, 0, 0, 0, 0);
    let hdr_prefix = [
        b'S', b'P', b'R', b'B',
        1, 0,
        0x3F, 0x41,
        0, 0, 0, 0,
        40, 0, 0, 0,
        0, 0, 0, 0,
    ];
    let mut crc = 0xFFFF_FFFFu32;
    let mut idx = 0;
    while idx < 20 {
        crc ^= hdr_prefix[idx] as u32;
        let mut bit = 0;
        while bit < 8 {
            crc = if crc & 1 != 0 { (crc >> 1) ^ 0xEDB8_8320 } else { crc >> 1 };
            bit += 1;
        }
        idx += 1;
    }
    let code = [
        i0[0], i0[1], i0[2], i0[3], i0[4], i0[5], i0[6], i0[7],
        i1[0], i1[1], i1[2], i1[3], i1[4], i1[5], i1[6], i1[7],
        i2[0], i2[1], i2[2], i2[3], i2[4], i2[5], i2[6], i2[7],
        i3[0], i3[1], i3[2], i3[3], i3[4], i3[5], i3[6], i3[7],
        i4[0], i4[1], i4[2], i4[3], i4[4], i4[5], i4[6], i4[7],
    ];
    idx = 0;
    while idx < 40 {
        crc ^= code[idx] as u32;
        let mut bit = 0;
        while bit < 8 {
            crc = if crc & 1 != 0 { (crc >> 1) ^ 0xEDB8_8320 } else { crc >> 1 };
            bit += 1;
        }
        idx += 1;
    }
    let c = (!crc).to_le_bytes();
    [
        hdr_prefix[0], hdr_prefix[1], hdr_prefix[2], hdr_prefix[3],
        hdr_prefix[4], hdr_prefix[5], hdr_prefix[6], hdr_prefix[7],
        hdr_prefix[8], hdr_prefix[9], hdr_prefix[10], hdr_prefix[11],
        hdr_prefix[12], hdr_prefix[13], hdr_prefix[14], hdr_prefix[15],
        hdr_prefix[16], hdr_prefix[17], hdr_prefix[18], hdr_prefix[19],
        c[0], c[1], c[2], c[3],
        code[0], code[1], code[2], code[3], code[4], code[5], code[6], code[7],
        code[8], code[9], code[10], code[11], code[12], code[13], code[14], code[15],
        code[16], code[17], code[18], code[19], code[20], code[21], code[22], code[23],
        code[24], code[25], code[26], code[27], code[28], code[29], code[30], code[31],
        code[32], code[33], code[34], code[35], code[36], code[37], code[38], code[39],
    ]
};

#[cfg(test)]
extern crate std;

#[cfg(test)]
mod tests {
    use super::*;
    use std::{string::String, vec::Vec};

    #[derive(Default)]
    struct MockHub {
        logs: Vec<String>,
        motors: Vec<(Port, i8)>,
        sleeps: Vec<u32>,
        texts: Vec<String>,
        pixels: Vec<(u8, u8, u8)>,
        clears: usize,
        distance: u16,
    }

    impl HubIo for MockHub {
        type Error = ();

        fn set_motor(&mut self, command: MotorCommand) -> Result<(), Self::Error> {
            self.motors.push((command.port, command.speed_percent));
            Ok(())
        }

        fn read_sensor(&mut self, _port: Port, kind: SensorKind) -> Result<Option<SensorValue>, Self::Error> {
            Ok(Some(match kind {
                SensorKind::DistanceMm => SensorValue::DistanceMillimeters(self.distance),
                SensorKind::ForceMilliNewtons => SensorValue::ForceMilliNewtons(1200),
                SensorKind::ColorId => SensorValue::ColorId(9),
                SensorKind::ReflectedLight => SensorValue::ReflectedLightPercent(42),
            }))
        }

        fn set_light_matrix(&mut self, command: LightCommand) -> Result<(), Self::Error> {
            if command.pixels == [0; 25] {
                self.clears += 1;
            }
            Ok(())
        }

        fn set_pixel(&mut self, x: u8, y: u8, brightness: u8) -> Result<(), Self::Error> {
            self.pixels.push((x, y, brightness));
            Ok(())
        }

        fn write_text(&mut self, text: &str) -> Result<(), Self::Error> {
            self.texts.push(String::from(text));
            Ok(())
        }

        fn log(&mut self, message: &str) {
            self.logs.push(String::from(message));
        }

        fn sleep_ms(&mut self, ms: u32) {
            self.sleeps.push(ms);
        }
    }

    #[test]
    fn validates_motor_speed_and_matrix() {
        assert!(MotorCommand::new(Port::A, 100).is_some());
        assert!(MotorCommand::new(Port::F, -100).is_some());
        assert!(MotorCommand::new(Port::A, 101).is_none());
        assert!(LightCommand::new([10; 25]).is_some());
        assert!(LightCommand::new([11; 25]).is_none());
    }

    #[test]
    fn builtin_heartbeat_sprb_verifies_and_runs_cleanly() {
        let mut vm = Vm::new(&BUILTIN_HEARTBEAT_SPRB).expect("valid built-in SPRB");
        let mut hub = MockHub::default();
        let err = vm.run(&mut hub, Some(10)).unwrap_err();
        assert_eq!(err, RuntimeError::StepLimitExceeded);
        assert_eq!(hub.pixels, std::vec![(2, 2, 10), (2, 2, 10)]);
        assert_eq!(hub.clears, 2);
        assert_eq!(hub.sleeps, std::vec![300, 300, 300, 300]);
    }

    #[test]
    fn rejects_corrupted_crc() {
        let mut corrupted = BUILTIN_HEARTBEAT_SPRB;
        corrupted[30] ^= 0xFF;
        assert_eq!(parse_sprb(&corrupted).unwrap_err(), RuntimeError::BadChecksum);
    }
}
