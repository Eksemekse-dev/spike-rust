#![no_std]
//! Hardware-independent runtime contracts. This crate is not a hub firmware
//! image and intentionally contains no MCU register access or flash routines.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Port { A = 0, B = 1, C = 2, D = 3, E = 4, F = 5 }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MotorCommand {
    pub port: Port,
    /// Signed percentage in the inclusive range -100..=100.
    pub speed_percent: i8,
}

impl MotorCommand {
    pub const fn new(port: Port, speed_percent: i8) -> Option<Self> {
        if speed_percent < -100 || speed_percent > 100 { None }
        else { Some(Self { port, speed_percent }) }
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LightCommand {
    /// 5x5 display brightness, each value 0..=10.
    pub pixels: [u8; 25],
}

impl LightCommand {
    pub const fn new(pixels: [u8; 25]) -> Option<Self> {
        let mut i = 0;
        while i < 25 {
            if pixels[i] > 10 { return None; }
            i += 1;
        }
        Some(Self { pixels })
    }
}

/// Board support packages implement this trait only after the exact hardware
/// revision and electrical interface have been verified.
pub trait HubIo {
    type Error;
    fn set_motor(&mut self, command: MotorCommand) -> Result<(), Self::Error>;
    fn read_sensor(&mut self, port: Port) -> Result<Option<SensorValue>, Self::Error>;
    fn set_light_matrix(&mut self, command: LightCommand) -> Result<(), Self::Error>;
}

#[cfg(test)]
extern crate std;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_motor_speed() {
        assert!(MotorCommand::new(Port::A, 100).is_some());
        assert!(MotorCommand::new(Port::F, -100).is_some());
        assert!(MotorCommand::new(Port::A, 101).is_none());
    }

    #[test]
    fn validates_matrix_brightness() {
        assert!(LightCommand::new([10; 25]).is_some());
        assert!(LightCommand::new([11; 25]).is_none());
    }
}
