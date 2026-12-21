//! SpikeRust's first source compiler.
//!
//! This is deliberately a restricted, documented Rust-like language subset,
//! not a general Rust compiler. It emits MicroPython source for the stock
//! LEGO SPIKE Prime hub firmware. It does not emit native hub machine code.

use std::fmt::Write;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompileError {
    pub line: usize,
    pub message: String,
}

impl std::fmt::Display for CompileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "line {}: {}", self.line, self.message)
    }
}
impl std::error::Error for CompileError {}

fn err(line: usize, message: impl Into<String>) -> CompileError {
    CompileError { line, message: message.into() }
}

/// Compiles the supported SpikeRust subset to a standalone SPIKE Prime
/// MicroPython program. Unsupported Rust syntax is rejected, never guessed.
pub fn compile(source: &str) -> Result<String, CompileError> {
    let mut lines = source.lines().enumerate();
    let mut saw_main = false;
    let mut in_main = false;
    let mut output = String::from(
        "import runloop\nimport motor\nimport color_sensor\nimport distance_sensor\nimport force_sensor\nfrom hub import port, light_matrix\n\nasync def main():\n",
    );
    let mut statements = 0usize;

    for (index, raw) in lines.by_ref() {
        let line_no = index + 1;
        let line = raw.trim();
        if line.is_empty() || line.starts_with("//") { continue; }

        if !saw_main {
            if line == "fn main() {" {
                saw_main = true;
                in_main = true;
                continue;
            }
            return Err(err(line_no, "expected `fn main() {` as the program entry point"));
        }

        if in_main && line == "}" {
            in_main = false;
            continue;
        }
        if !in_main {
            return Err(err(line_no, "only one main function is supported"));
        }

        if let Some(value) = call_arg(line, "hub::log") {
            let text = parse_string(value).ok_or_else(|| err(line_no, "hub::log expects one string literal"))?;
            writeln!(output, "    print({})", py_string(&text)).unwrap();
        } else if let Some(args) = call_args(line, "motor::run") {
            let parts = split_args(args);
            if parts.len() != 2 {
                return Err(err(line_no, "motor::run expects (Port::A, speed)"));
            }
            let port = parse_port(parts[0]).ok_or_else(|| err(line_no, "port must be Port::A through Port::F"))?;
            let speed: i16 = parts[1].parse().map_err(|_| err(line_no, "motor speed must be an integer from -100 to 100"))?;
            if !(-100..=100).contains(&speed) {
                return Err(err(line_no, "motor speed must be between -100 and 100"));
            }
            writeln!(output, "    motor.run(port.{port}, {speed})").unwrap();
        } else if let Some(args) = call_args(line, "motor::stop") {
            let port = parse_port(args.trim()).ok_or_else(|| err(line_no, "motor::stop expects Port::A through Port::F"))?;
            writeln!(output, "    motor.stop(port.{port})").unwrap();
        } else if let Some(args) = call_args(line, "sensor::distance_mm") {
            let port = parse_port(args).ok_or_else(|| err(line_no, "sensor::distance_mm expects Port::A through Port::F"))?;
            writeln!(output, "    print(distance_sensor.distance(port.{port}))").unwrap();
        } else if let Some(args) = call_args(line, "sensor::force_n") {
            let port = parse_port(args).ok_or_else(|| err(line_no, "sensor::force_n expects Port::A through Port::F"))?;
            writeln!(output, "    print(force_sensor.force(port.{port}))").unwrap();
        } else if let Some(args) = call_args(line, "sensor::color") {
            let port = parse_port(args).ok_or_else(|| err(line_no, "sensor::color expects Port::A through Port::F"))?;
            writeln!(output, "    print(color_sensor.color(port.{port}))").unwrap();
        } else if let Some(args) = call_args(line, "sensor::reflection") {
            let port = parse_port(args).ok_or_else(|| err(line_no, "sensor::reflection expects Port::A through Port::F"))?;
            writeln!(output, "    print(color_sensor.reflection(port.{port}))").unwrap();
        } else if let Some(value) = call_arg(line, "light::write") {
            let text = parse_string(value).ok_or_else(|| err(line_no, "light::write expects one string literal"))?;
            writeln!(output, "    await light_matrix.write({})", py_string(&text)).unwrap();
        } else if let Some(value) = call_arg(line, "sleep_ms") {
            let ms: u32 = value.trim().parse().map_err(|_| err(line_no, "sleep_ms expects a positive integer"))?;
            if ms == 0 || ms > 600_000 {
                return Err(err(line_no, "sleep_ms must be between 1 and 600000"));
            }
            writeln!(output, "    await runloop.sleep_ms({ms})").unwrap();
        } else {
            return Err(err(line_no, "unsupported statement; supported: hub::log, motor::run, motor::stop, sensor::distance_mm, sensor::force_n, sensor::color, sensor::reflection, light::write, sleep_ms"));
        }
        statements += 1;
    }

    if !saw_main { return Err(err(1, "missing `fn main() {` entry point")); }
    if in_main { return Err(err(source.lines().count().max(1), "missing closing `}` for main")); }
    if statements == 0 { return Err(err(1, "main must contain at least one supported statement")); }

    output.push_str("\nrunloop.run(main())\n");
    Ok(output)
}

fn call_arg<'a>(line: &'a str, name: &str) -> Option<&'a str> {
    let rest = line.strip_prefix(name)?.trim();
    let inner = rest.strip_prefix('(')?.strip_suffix(");")?;
    if inner.contains(',') { return None; }
    Some(inner.trim())
}

fn call_args<'a>(line: &'a str, name: &str) -> Option<&'a str> {
    let rest = line.strip_prefix(name)?.trim();
    Some(rest.strip_prefix('(')?.strip_suffix(");")?.trim())
}

fn split_args(value: &str) -> Vec<&str> {
    value.split(',').map(str::trim).collect()
}

fn parse_port(value: &str) -> Option<char> {
    let suffix = value.strip_prefix("Port::")?;
    let mut chars = suffix.chars();
    let port = chars.next()?;
    if chars.next().is_none() && ('A'..='F').contains(&port) { Some(port) } else { None }
}

fn parse_string(value: &str) -> Option<String> {
    let value = value.trim();
    if value.len() < 2 || !value.starts_with('"') || !value.ends_with('"') { return None; }
    let inner = &value[1..value.len()-1];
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

fn py_string(value: &str) -> String {
    let mut out = String::from("\"");
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compiles_basic_large_hub_program() {
        let source = r#"fn main() {
    hub::log("start");
    motor::run(Port::A, 50);
    sleep_ms(250);
    motor::stop(Port::A);
    light::write("SPIKE");
}"#;
        let py = compile(source).unwrap();
        assert!(py.contains("motor.run(port.A, 50)"));
        assert!(py.contains("await runloop.sleep_ms(250)"));
        assert!(py.contains("await light_matrix.write(\"SPIKE\")"));
        assert!(py.ends_with("runloop.run(main())\n"));
    }

    #[test]
    fn rejects_general_rust_instead_of_emitting_broken_code() {
        let error = compile("fn main() {\n    let x = 1;\n}").unwrap_err();
        assert!(error.message.contains("unsupported statement"));
    }

    #[test]
    fn compiles_sensor_reads_for_all_supported_sensor_families() {\n        let source = "fn main() {\\n    sensor::distance_mm(Port::B);\\n    sensor::force_n(Port::C);\\n    sensor::color(Port::D);\\n    sensor::reflection(Port::E);\\n}";\n        let py = compile(source).unwrap();\n        assert!(py.contains("distance_sensor.distance(port.B)"));\n        assert!(py.contains("force_sensor.force(port.C)"));\n        assert!(py.contains("color_sensor.color(port.D)"));\n        assert!(py.contains("color_sensor.reflection(port.E)"));\n    }\n\n    #[test]\n    fn rejects_invalid_motor_speed() {
        let error = compile("fn main() {\n    motor::run(Port::A, 150);\n}").unwrap_err();
        assert!(error.message.contains("between -100 and 100"));
    }
}
