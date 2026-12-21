//! Native compiler for SpikeRust -> STM32F413 `SPRB` binary executable.
//! Compiles SpikeRust directly to native hub machine bytecode (`SPRB`),
//! NOT MicroPython source code.

use spikerust_runtime_core::{
    crc32_ieee, encode_insn, Opcode, Port, SensorKind, SPRB_ARCH_STM32F413, SPRB_HEADER_LEN,
    SPRB_MAGIC, SPRB_VERSION,
};
use std::collections::HashMap;
use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompileError {
    pub line: usize,
    pub message: String,
}

impl fmt::Display for CompileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}: {}", self.line, self.message)
    }
}

impl std::error::Error for CompileError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompiledProgram {
    pub binary: Vec<u8>,
    pub disassembly: String,
    pub instruction_count: usize,
    pub const_pool_bytes: usize,
    pub crc32: u32,
}

#[derive(Debug)]
enum BlockKind {
    Main,
    Loop { start_pc: usize, break_jumps: Vec<usize> },
    For { reg: u8, cond_pc: usize, exit_jump: usize, break_jumps: Vec<usize> },
    If { exit_jump: usize },
}

pub fn compile_native(source: &str) -> Result<CompiledProgram, CompileError> {
    let mut code: Vec<u8> = Vec::new();
    let mut consts: Vec<u8> = Vec::new();
    let mut string_cache: HashMap<String, (u16, u16)> = HashMap::new();
    let mut vars: HashMap<String, u8> = HashMap::new();
    let mut next_reg: u8 = 0;

    let mut stack: Vec<BlockKind> = Vec::new();
    let mut saw_main = false;
    let mut finished_main = false;
    let mut statements = 0usize;
    let mut disasm: Vec<String> = Vec::new();

    let alloc_reg = |name: &str,
                     vars: &mut HashMap<String, u8>,
                     next_reg: &mut u8,
                     line_no: usize|
     -> Result<u8, CompileError> {
        if let Some(&r) = vars.get(name) {
            return Ok(r);
        }
        if *next_reg >= 16 {
            return Err(err(line_no, "too many local variables (max 16 registers r0..r15)"));
        }
        let r = *next_reg;
        *next_reg += 1;
        vars.insert(name.to_string(), r);
        Ok(r)
    };

    let intern_str = |text: &str,
                      consts: &mut Vec<u8>,
                      cache: &mut HashMap<String, (u16, u16)>,
                      line_no: usize|
     -> Result<u32, CompileError> {
        if let Some(&(off, len)) = cache.get(text) {
            return Ok((u32::from(off) << 16) | u32::from(len));
        }
        let bytes = text.as_bytes();
        let off = u16::try_from(consts.len())
            .map_err(|_| err(line_no, "constant string pool exceeded 64 KiB"))?;
        let len = u16::try_from(bytes.len())
            .map_err(|_| err(line_no, "string literal too long"))?;
        consts.extend_from_slice(bytes);
        cache.insert(text.to_string(), (off, len));
        Ok((u32::from(off) << 16) | u32::from(len))
    };

    let emit = |op: Opcode, a: u8, b: u8, c: u8, imm: u32, text: String, code: &mut Vec<u8>, disasm: &mut Vec<String>| {
        let pc = code.len();
        code.extend_from_slice(&encode_insn(op, a, b, c, imm));
        disasm.push(format!("{pc:04X}: {text}"));
        pc
    };

    for (idx, raw) in source.lines().enumerate() {
        let line_no = idx + 1;
        let line = strip_comment(raw).trim();
        if line.is_empty() {
            continue;
        }

        if !saw_main {
            if line == "fn main() {" {
                saw_main = true;
                stack.push(BlockKind::Main);
                continue;
            }
            return Err(err(line_no, "expected `fn main() {` before statements"));
        }

        if finished_main {
            return Err(err(line_no, "code outside `fn main()` is not supported"));
        }

        if line == "}" {
            let block = stack.pop().ok_or_else(|| err(line_no, "unexpected closing `}`"))?;
            match block {
                BlockKind::Main => {
                    emit(Opcode::Halt, 0, 0, 0, 0, "HALT".into(), &mut code, &mut disasm);
                    finished_main = true;
                }
                BlockKind::Loop { start_pc, break_jumps } => {
                    emit(Opcode::Jump, 0, 0, 0, start_pc as u32, format!("JMP {start_pc:04X}"), &mut code, &mut disasm);
                    let after_pc = code.len();
                    for jp in break_jumps {
                        patch_imm(&mut code, jp, after_pc as u32);
                        disasm[jp / 8] = format!("{jp:04X}: JMP {after_pc:04X} (break)");
                    }
                }
                BlockKind::For { reg, cond_pc, exit_jump, break_jumps } => {
                    emit(Opcode::AddReg, reg, 0, 0, 1, format!("ADD r{reg}, 1"), &mut code, &mut disasm);
                    emit(Opcode::Jump, 0, 0, 0, cond_pc as u32, format!("JMP {cond_pc:04X}"), &mut code, &mut disasm);
                    let after_pc = code.len();
                    patch_imm(&mut code, exit_jump, after_pc as u32);
                    disasm[exit_jump / 8] = format!("{exit_jump:04X}: JFALSE {after_pc:04X}");
                    for jp in break_jumps {
                        patch_imm(&mut code, jp, after_pc as u32);
                        disasm[jp / 8] = format!("{jp:04X}: JMP {after_pc:04X} (break)");
                    }
                }
                BlockKind::If { exit_jump } => {
                    let after_pc = code.len();
                    patch_imm(&mut code, exit_jump, after_pc as u32);
                    disasm[exit_jump / 8] = format!("{exit_jump:04X}: JFALSE {after_pc:04X}");
                }
            }
            continue;
        }

        if line == "loop {" {
            let start_pc = code.len();
            stack.push(BlockKind::Loop { start_pc, break_jumps: Vec::new() });
            statements += 1;
            continue;
        }

        if line == "break;" {
            let jp = emit(Opcode::Jump, 0, 0, 0, 0, "JMP <break>".into(), &mut code, &mut disasm);
            let mut found = false;
            for blk in stack.iter_mut().rev() {
                match blk {
                    BlockKind::Loop { break_jumps, .. } | BlockKind::For { break_jumps, .. } => {
                        break_jumps.push(jp);
                        found = true;
                        break;
                    }
                    _ => {}
                }
            }
            if !found {
                return Err(err(line_no, "`break;` used outside a loop"));
            }
            statements += 1;
            continue;
        }

        if let Some((var_name, start_val, end_val)) = parse_for_header(line) {
            let reg = alloc_reg(var_name, &mut vars, &mut next_reg, line_no)?;
            emit(Opcode::SetReg, reg, 0, 0, start_val as u32, format!("MOV r{reg}, {start_val}"), &mut code, &mut disasm);
            let cond_pc = code.len();
            emit(Opcode::CmpImm, reg, 0, 0, end_val as u32, format!("CMP r{reg} < {end_val}"), &mut code, &mut disasm);
            let exit_jump = emit(Opcode::JumpIfFalse, 0, 0, 0, 0, "JFALSE <end>".into(), &mut code, &mut disasm);
            stack.push(BlockKind::For { reg, cond_pc, exit_jump, break_jumps: Vec::new() });
            statements += 1;
            continue;
        }

        if let Some((var_name, cmp_op, rhs)) = parse_if_header(line) {
            let &reg = vars.get(var_name).ok_or_else(|| err(line_no, &format!("unknown variable `{var_name}` in `if`")))?;
            let cmp_sym = match cmp_op { 0 => "<", 1 => "==", 2 => ">", 3 => "!=", 4 => ">=", 5 => "<=", _ => "?" };
            emit(Opcode::CmpImm, reg, cmp_op, 0, rhs as u32, format!("CMP r{reg} {cmp_sym} {rhs}"), &mut code, &mut disasm);
            let exit_jump = emit(Opcode::JumpIfFalse, 0, 0, 0, 0, "JFALSE <endif>".into(), &mut code, &mut disasm);
            stack.push(BlockKind::If { exit_jump });
            statements += 1;
            continue;
        }

        if let Some((var_name, expr)) = parse_let_stmt(line) {
            let reg = alloc_reg(var_name, &mut vars, &mut next_reg, line_no)?;
            if let Ok(lit) = expr.parse::<i32>() {
                emit(Opcode::SetReg, reg, 0, 0, lit as u32, format!("MOV r{reg}, {lit}"), &mut code, &mut disasm);
            } else if let Some((port, kind)) = parse_sensor_expr(expr) {
                emit(Opcode::ReadSensor, port as u8, kind as u8, reg, 0, format!("SENSOR r{reg} <- Port::{} ({})", port.letter(), kind.name()), &mut code, &mut disasm);
            } else {
                return Err(err(line_no, "unsupported initializer for `let` (expected integer or sensor::* call)"));
            }
            statements += 1;
            continue;
        }

        if let Some((var_name, delta)) = parse_add_assign(line) {
            let &reg = vars.get(var_name).ok_or_else(|| err(line_no, &format!("unknown variable `{var_name}`")))?;
            emit(Opcode::AddReg, reg, 0, 0, delta as u32, format!("ADD r{reg}, {delta}"), &mut code, &mut disasm);
            statements += 1;
            continue;
        }

        if let Some(arg) = call_arg(line, "hub::log") {
            let text = parse_string(arg).ok_or_else(|| err(line_no, "hub::log expects a string literal"))?;
            let packed = intern_str(&text, &mut consts, &mut string_cache, line_no)?;
            emit(Opcode::Log, 0, 0, 0, packed, format!("LOG {:?}", text), &mut code, &mut disasm);
        } else if let Some(raw_args) = call_args(line, "hub::log_var") {
            let parts = split_args(raw_args);
            if parts.len() != 2 {
                return Err(err(line_no, "hub::log_var expects (label, var)"));
            }
            let label = parse_string(parts[0]).ok_or_else(|| err(line_no, "hub::log_var first arg must be string literal"))?;
            let &reg = vars.get(parts[1]).ok_or_else(|| err(line_no, "unknown variable in hub::log_var"))?;
            let packed = intern_str(&label, &mut consts, &mut string_cache, line_no)?;
            emit(Opcode::LogReg, reg, 0, 0, packed, format!("LOG_REG {:?}, r{reg}", label), &mut code, &mut disasm);
        } else if let Some(raw_args) = call_args(line, "motor::run") {
            let parts = split_args(raw_args);
            if parts.len() != 2 {
                return Err(err(line_no, "motor::run expects (Port::A..F, speed)"));
            }
            let port = parse_port(parts[0]).ok_or_else(|| err(line_no, "motor::run first argument must be Port::A..=Port::F"))?;
            let speed: i8 = parts[1].parse().map_err(|_| err(line_no, "motor speed must be an integer between -100 and 100"))?;
            if !(-100..=100).contains(&speed) {
                return Err(err(line_no, "motor speed must be between -100 and 100"));
            }
            emit(Opcode::MotorRun, port as u8, speed as u8, 0, 0, format!("MOTOR_RUN Port::{}, {speed}", port.letter()), &mut code, &mut disasm);
        } else if let Some(arg) = call_arg(line, "motor::stop") {
            let port = parse_port(arg).ok_or_else(|| err(line_no, "motor::stop expects Port::A..=Port::F"))?;
            emit(Opcode::MotorStop, port as u8, 0, 0, 0, format!("MOTOR_STOP Port::{}", port.letter()), &mut code, &mut disasm);
        } else if let Some(arg) = call_arg(line, "sensor::distance_mm") {
            let port = parse_port(arg).ok_or_else(|| err(line_no, "sensor::distance_mm expects Port::A..=Port::F"))?;
            emit(Opcode::ReadSensor, port as u8, SensorKind::DistanceMm as u8, 15, 0, format!("SENSOR r15 <- Port::{} (distance_mm)", port.letter()), &mut code, &mut disasm);
        } else if let Some(arg) = call_arg(line, "sensor::force_n") {
            let port = parse_port(arg).ok_or_else(|| err(line_no, "sensor::force_n expects Port::A..=Port::F"))?;
            emit(Opcode::ReadSensor, port as u8, SensorKind::ForceMilliNewtons as u8, 15, 0, format!("SENSOR r15 <- Port::{} (force_n)", port.letter()), &mut code, &mut disasm);
        } else if let Some(arg) = call_arg(line, "sensor::color") {
            let port = parse_port(arg).ok_or_else(|| err(line_no, "sensor::color expects Port::A..=Port::F"))?;
            emit(Opcode::ReadSensor, port as u8, SensorKind::ColorId as u8, 15, 0, format!("SENSOR r15 <- Port::{} (color)", port.letter()), &mut code, &mut disasm);
        } else if let Some(arg) = call_arg(line, "sensor::reflection") {
            let port = parse_port(arg).ok_or_else(|| err(line_no, "sensor::reflection expects Port::A..=Port::F"))?;
            emit(Opcode::ReadSensor, port as u8, SensorKind::ReflectedLight as u8, 15, 0, format!("SENSOR r15 <- Port::{} (reflection)", port.letter()), &mut code, &mut disasm);
        } else if let Some(arg) = call_arg(line, "light::write") {
            let text = parse_string(arg).ok_or_else(|| err(line_no, "light::write expects a string literal"))?;
            let packed = intern_str(&text, &mut consts, &mut string_cache, line_no)?;
            emit(Opcode::LightWrite, 0, 0, 0, packed, format!("LIGHT_WRITE {:?}", text), &mut code, &mut disasm);
        } else if let Some(raw_args) = call_args(line, "light::pixel") {
            let parts = split_args(raw_args);
            if parts.len() != 3 {
                return Err(err(line_no, "light::pixel expects (x, y, brightness)"));
            }
            let x: u8 = parts[0].parse().map_err(|_| err(line_no, "pixel x must be 0..=4"))?;
            let y: u8 = parts[1].parse().map_err(|_| err(line_no, "pixel y must be 0..=4"))?;
            let br: u8 = parts[2].parse().map_err(|_| err(line_no, "brightness must be 0..=10"))?;
            if x > 4 || y > 4 || br > 10 {
                return Err(err(line_no, "light::pixel coordinates must be 0..=4 and brightness 0..=10"));
            }
            emit(Opcode::LightPixel, x, y, br, 0, format!("LIGHT_PIXEL ({x}, {y}) = {br}"), &mut code, &mut disasm);
        } else if line == "light::clear();" {
            emit(Opcode::LightClear, 0, 0, 0, 0, "LIGHT_CLEAR".into(), &mut code, &mut disasm);
        } else if let Some(arg) = call_arg(line, "sleep_ms") {
            let ms: u32 = arg.parse().map_err(|_| err(line_no, "sleep_ms expects a positive integer literal"))?;
            if ms == 0 || ms > 600_000 {
                return Err(err(line_no, "sleep_ms must be between 1 and 600000"));
            }
            emit(Opcode::SleepMs, 0, 0, 0, ms, format!("SLEEP_MS {ms}"), &mut code, &mut disasm);
        } else {
            return Err(err(
                line_no,
                "unsupported statement; supported: hub::log, hub::log_var, motor::run, motor::stop, sensor::*, light::write, light::pixel, light::clear, sleep_ms, let, for, loop, if, break",
            ));
        }
        statements += 1;
    }

    if !saw_main {
        return Err(err(1, "missing `fn main() {` entry point"));
    }
    if !finished_main || !stack.is_empty() {
        return Err(err(source.lines().count().max(1), "missing closing `}`"));
    }
    if statements == 0 {
        return Err(err(1, "main must contain at least one supported statement"));
    }

    let mut binary = Vec::with_capacity(SPRB_HEADER_LEN + code.len() + consts.len());
    binary.extend_from_slice(&SPRB_MAGIC);
    binary.extend_from_slice(&SPRB_VERSION.to_le_bytes());
    binary.extend_from_slice(&SPRB_ARCH_STM32F413.to_le_bytes());
    binary.extend_from_slice(&0u32.to_le_bytes());
    binary.extend_from_slice(&(code.len() as u32).to_le_bytes());
    binary.extend_from_slice(&(consts.len() as u32).to_le_bytes());
    let crc = crc32_ieee(&binary, 0);
    let crc = crc32_ieee(&code, crc);
    let crc = crc32_ieee(&consts, crc);
    binary.extend_from_slice(&crc.to_le_bytes());
    binary.extend_from_slice(&code);
    binary.extend_from_slice(&consts);

    let instruction_count = code.len() / 8;
    let const_pool_bytes = consts.len();
    let header_summary = format!(
        "; SpikeRust Native Binary (SPRB v{SPRB_VERSION} · STM32F413 Cortex-M4F 0x{SPRB_ARCH_STM32F413:04X})\n; Rozmiar: {} B (kod {} B, stałe {} B, CRC-32 0x{crc:08X})\n\n{}",
        binary.len(),
        code.len(),
        const_pool_bytes,
        disasm.join("\n")
    );

    Ok(CompiledProgram {
        binary,
        disassembly: header_summary,
        instruction_count,
        const_pool_bytes,
        crc32: crc,
    })
}

fn patch_imm(code: &mut [u8], insn_pc: usize, imm: u32) {
    code[insn_pc + 4..insn_pc + 8].copy_from_slice(&imm.to_le_bytes());
}

fn err(line: usize, message: &str) -> CompileError {
    CompileError { line, message: message.to_string() }
}

fn strip_comment(line: &str) -> &str {
    let mut in_str = false;
    let mut escape = false;
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if escape {
            escape = false;
        } else if b == b'\\' && in_str {
            escape = true;
        } else if b == b'"' {
            in_str = !in_str;
        } else if !in_str && b == b'/' && bytes.get(i + 1) == Some(&b'/') {
            return &line[..i];
        }
        i += 1;
    }
    line
}

fn parse_for_header(line: &str) -> Option<(&str, i32, i32)> {
    let rest = line.strip_prefix("for ")?.strip_suffix('{')?.trim();
    let (var_part, range_part) = rest.split_once(" in ")?;
    let var_name = var_part.trim();
    if var_name.is_empty() || !var_name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return None;
    }
    let (start_s, end_s) = range_part.trim().split_once("..")?;
    let start_v: i32 = start_s.trim().parse().ok()?;
    let end_v: i32 = end_s.trim().parse().ok()?;
    if end_v < start_v { return None; }
    Some((var_name, start_v, end_v))
}

fn parse_if_header(line: &str) -> Option<(&str, u8, i32)> {
    let rest = line.strip_prefix("if ")?.strip_suffix('{')?.trim();
    for (sym, op) in [("==", 1u8), ("!=", 3u8), (">=", 4u8), ("<=", 5u8), ("<", 0u8), (">", 2u8)] {
        if let Some((l, r)) = rest.split_once(sym) {
            let var = l.trim();
            if var.is_empty() || !var.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                return None;
            }
            let rhs: i32 = r.trim().parse().ok()?;
            return Some((var, op, rhs));
        }
    }
    None
}

fn parse_let_stmt(line: &str) -> Option<(&str, &str)> {
    let rest = line.strip_prefix("let ")?.strip_suffix(';')?.trim();
    let rest = rest.strip_prefix("mut ").unwrap_or(rest).trim();
    let (name, expr) = rest.split_once('=')?;
    let name = name.trim();
    if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return None;
    }
    Some((name, expr.trim()))
}

fn parse_add_assign(line: &str) -> Option<(&str, i32)> {
    let rest = line.strip_suffix(';')?.trim();
    if let Some((name, val)) = rest.split_once("+=") {
        let v: i32 = val.trim().parse().ok()?;
        return Some((name.trim(), v));
    }
    if let Some((name, val)) = rest.split_once("-=") {
        let v: i32 = val.trim().parse().ok()?;
        return Some((name.trim(), -v));
    }
    None
}

fn parse_sensor_expr(expr: &str) -> Option<(Port, SensorKind)> {
    let semi = format!("{expr};");
    if let Some(arg) = call_arg(&semi, "sensor::distance_mm") {
        return Some((parse_port(arg)?, SensorKind::DistanceMm));
    }
    if let Some(arg) = call_arg(&semi, "sensor::force_n") {
        return Some((parse_port(arg)?, SensorKind::ForceMilliNewtons));
    }
    if let Some(arg) = call_arg(&semi, "sensor::color") {
        return Some((parse_port(arg)?, SensorKind::ColorId));
    }
    if let Some(arg) = call_arg(&semi, "sensor::reflection") {
        return Some((parse_port(arg)?, SensorKind::ReflectedLight));
    }
    None
}

fn call_arg<'a>(line: &'a str, name: &str) -> Option<&'a str> {
    let rest = line.strip_prefix(name)?.trim();
    let inner = rest.strip_prefix('(')?.strip_suffix(");")?;
    if inner.contains(',') {
        return None;
    }
    Some(inner.trim())
}

fn call_args<'a>(line: &'a str, name: &str) -> Option<&'a str> {
    let rest = line.strip_prefix(name)?.trim();
    Some(rest.strip_prefix('(')?.strip_suffix(");")?.trim())
}

fn split_args(value: &str) -> Vec<&str> {
    value.split(',').map(str::trim).collect()
}

fn parse_port(value: &str) -> Option<Port> {
    match value.strip_prefix("Port::")? {
        "A" => Some(Port::A),
        "B" => Some(Port::B),
        "C" => Some(Port::C),
        "D" => Some(Port::D),
        "E" => Some(Port::E),
        "F" => Some(Port::F),
        _ => None,
    }
}

fn parse_string(value: &str) -> Option<String> {
    let value = value.trim();
    if value.len() < 2 || !value.starts_with('"') || !value.ends_with('"') {
        return None;
    }
    let inner = &value[1..value.len() - 1];
    let mut result = String::new();
    let mut chars = inner.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next()? {
                'n' => result.push('\n'),
                'r' => result.push('\r'),
                't' => result.push('\t'),
                '"' => result.push('"'),
                '\\' => result.push('\\'),
                _ => return None,
            }
        } else {
            result.push(ch);
        }
    }
    Some(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use spikerust_runtime_core::{parse_sprb, HubIo, LightCommand, MotorCommand, SensorValue, Vm};

    #[derive(Default)]
    struct TestHub {
        logs: Vec<String>,
        motors: Vec<(Port, i8)>,
        sleeps: Vec<u32>,
        texts: Vec<String>,
        pixels: Vec<(u8, u8, u8)>,
    }

    impl HubIo for TestHub {
        type Error = ();
        fn set_motor(&mut self, command: MotorCommand) -> Result<(), ()> {
            self.motors.push((command.port, command.speed_percent));
            Ok(())
        }
        fn read_sensor(&mut self, _port: Port, kind: SensorKind) -> Result<Option<SensorValue>, ()> {
            Ok(Some(match kind {
                SensorKind::DistanceMm => SensorValue::DistanceMillimeters(120),
                SensorKind::ForceMilliNewtons => SensorValue::ForceMilliNewtons(400),
                SensorKind::ColorId => SensorValue::ColorId(5),
                SensorKind::ReflectedLight => SensorValue::ReflectedLightPercent(77),
            }))
        }
        fn set_light_matrix(&mut self, _command: LightCommand) -> Result<(), ()> { Ok(()) }
        fn set_pixel(&mut self, x: u8, y: u8, b: u8) -> Result<(), ()> {
            self.pixels.push((x, y, b));
            Ok(())
        }
        fn write_text(&mut self, text: &str) -> Result<(), ()> {
            self.texts.push(text.to_string());
            Ok(())
        }
        fn log(&mut self, message: &str) {
            self.logs.push(message.to_string());
        }
        fn sleep_ms(&mut self, ms: u32) {
            self.sleeps.push(ms);
        }
    }

    #[test]
    fn compiles_to_native_sprb_and_never_emits_micropython() {
        let source = r#"fn main() {
    hub::log("start");
    motor::run(Port::A, 50);
    sleep_ms(250);
    motor::stop(Port::A);
    light::write("SPIKE");
}"#;
        let compiled = compile_native(source).unwrap();
        assert!(compiled.binary.starts_with(b"SPRB"));
        assert!(!compiled.disassembly.contains("runloop"));
        assert!(!compiled.disassembly.contains("import "));
        parse_sprb(&compiled.binary).unwrap();

        let mut hub = TestHub::default();
        let mut vm = Vm::new(&compiled.binary).unwrap();
        vm.run(&mut hub, None).unwrap();
        assert_eq!(hub.logs, vec!["start"]);
        assert_eq!(hub.motors, vec![(Port::A, 50), (Port::A, 0)]);
        assert_eq!(hub.sleeps, vec![250]);
        assert_eq!(hub.texts, vec!["SPIKE"]);
    }

    #[test]
    fn compiles_and_executes_loops_sensors_and_conditionals() {
        let source = r#"fn main() {
    for i in 0..3 {
        let dist = sensor::distance_mm(Port::B);
        if dist < 150 {
            light::pixel(2, 2, 10);
            hub::log_var("dist", dist);
        }
    }
}"#;
        let compiled = compile_native(source).unwrap();
        let mut hub = TestHub::default();
        let mut vm = Vm::new(&compiled.binary).unwrap();
        vm.run(&mut hub, Some(200)).unwrap();
        assert_eq!(hub.pixels.len(), 3);
        assert_eq!(hub.logs, vec!["dist: 120", "dist: 120", "dist: 120"]);
    }

    #[test]
    fn rejects_invalid_syntax_and_speeds() {
        assert!(compile_native("fn main() {\n    unknown::call();\n}").is_err());
        let err = compile_native("fn main() {\n    motor::run(Port::A, 150);\n}").unwrap_err();
        assert!(err.message.contains("between -100 and 100"));
    }
}
