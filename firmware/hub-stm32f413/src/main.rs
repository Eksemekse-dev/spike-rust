#![no_std]
#![no_main]

//! Native bare-metal ARM Cortex-M4F firmware for the LEGO SPIKE Prime Large Hub
//! (STM32F413VGT6, flash base `0x0800_8000`, SRAM `0x2000_0000`).
//! Executes `SPRB` native binaries directly via `spikerust-runtime-core::Vm`
//! without MicroPython.

use core::arch::asm;
use core::panic::PanicInfo;
use core::ptr::{read_volatile, write_volatile};
use core::sync::atomic::{AtomicU32, Ordering};
use spikerust_runtime_core::{
    parse_sprb, HubIo, LightCommand, MotorCommand, Port, SensorKind, SensorValue, Vm,
    BUILTIN_HEARTBEAT_SPRB, SPRB_HEADER_LEN,
};

pub const USER_SLOT_BASE: usize = 0x080E_0000;
pub const USER_SLOT_SIZE: usize = 128 * 1024;

// STM32F413 register blocks (AHB1 / APB1 / APB2 / Cortex-M4 SCB + SysTick)
const CPACR: usize = 0xE000_ED88;
const SYST_CSR: usize = 0xE000_E010;
const SYST_RVR: usize = 0xE000_E014;
const SYST_CVR: usize = 0xE000_E018;

const RCC_BASE: usize = 0x4002_3800;
const RCC_AHB1ENR: usize = RCC_BASE + 0x30;
const RCC_APB1ENR: usize = RCC_BASE + 0x40;
const RCC_APB2ENR: usize = RCC_BASE + 0x44;

const TIM1_BASE: usize = 0x4001_0000;
const TIM3_BASE: usize = 0x4000_0400;
const TIM4_BASE: usize = 0x4000_0800;

const USART3_BASE: usize = 0x4000_4800;
const USART_SR: usize = 0x00;
const USART_DR: usize = 0x04;

const SPI1_BASE: usize = 0x4001_3000;

static MS_TICKS: AtomicU32 = AtomicU32::new(0);

extern "C" {
    static mut _sdata: u32;
    static mut _edata: u32;
    static _sidata: u32;
    static mut _sbss: u32;
    static mut _ebss: u32;
}

#[link_section = ".vector_table.reset_vector"]
#[no_mangle]
pub static __RESET_VECTOR: unsafe extern "C" fn() -> ! = Reset;

#[link_section = ".vector_table.exceptions"]
#[no_mangle]
pub static __EXCEPTIONS: [Option<unsafe extern "C" fn()>; 14] = [
    Some(DefaultHandler), // NMI
    Some(HardFault),      // HardFault
    Some(DefaultHandler), // MemManage
    Some(DefaultHandler), // BusFault
    Some(DefaultHandler), // UsageFault
    None,
    None,
    None,
    None,
    Some(DefaultHandler), // SVCall
    None,                 // DebugMon
    None,
    Some(DefaultHandler), // PendSV
    Some(SysTick),        // SysTick
];

#[no_mangle]
pub unsafe extern "C" fn Reset() -> ! {
    // Enable Cortex-M4 FPU (CP10 and CP11 full access)
    let cpacr = read_volatile(CPACR as *const u32);
    write_volatile(CPACR as *mut u32, cpacr | (0xF << 20));
    asm!("dsb", "isb", options(nomem, nostack));

    // Copy .data from FLASH to SRAM
    let mut src = &_sidata as *const u32;
    let mut dst = &raw mut _sdata;
    let end = &raw mut _edata;
    while dst < end {
        write_volatile(dst, read_volatile(src));
        src = src.add(1);
        dst = dst.add(1);
    }

    // Zero .bss in SRAM
    let mut bss = &raw mut _sbss;
    let bss_end = &raw mut _ebss;
    while bss < bss_end {
        write_volatile(bss, 0);
        bss = bss.add(1);
    }

    let mut hub = Stm32f413Hub::init();
    hub.log("SpikeRust Native Firmware (STM32F413 Cortex-M4F) boot OK");

    let user_prog = unsafe { load_user_slot_program() }.unwrap_or(&BUILTIN_HEARTBEAT_SPRB);
    if let Ok(mut vm) = Vm::new(user_prog) {
        let _ = vm.run(&mut hub, None);
    }

    // Keep idle heartbeat / watchdog safe state on return
    loop {
        hub.sleep_ms(500);
    }
}

#[no_mangle]
pub unsafe extern "C" fn SysTick() {
    MS_TICKS.fetch_add(1, Ordering::Relaxed);
}

#[no_mangle]
pub unsafe extern "C" fn HardFault() {
    loop {
        asm!("wfi", options(nomem, nostack));
    }
}

#[no_mangle]
pub unsafe extern "C" fn DefaultHandler() {
    loop {
        asm!("wfi", options(nomem, nostack));
    }
}

#[panic_handler]
fn panic(_info: &PanicInfo) -> ! {
    loop {
        unsafe { asm!("wfi", options(nomem, nostack)) };
    }
}

unsafe fn load_user_slot_program() -> Option<&'static [u8]> {
    let hdr = core::slice::from_raw_parts(USER_SLOT_BASE as *const u8, SPRB_HEADER_LEN);
    if hdr[0..4] != *b"SPRB" {
        return None;
    }
    let code_len = u32::from_le_bytes([hdr[12], hdr[13], hdr[14], hdr[15]]) as usize;
    let const_len = u32::from_le_bytes([hdr[16], hdr[17], hdr[18], hdr[19]]) as usize;
    let total = SPRB_HEADER_LEN.checked_add(code_len)?.checked_add(const_len)?;
    if total > USER_SLOT_SIZE {
        return None;
    }
    let full = core::slice::from_raw_parts(USER_SLOT_BASE as *const u8, total);
    if parse_sprb(full).is_ok() {
        Some(full)
    } else {
        None
    }
}

pub struct Stm32f413Hub {
    matrix: [u8; 25],
    motors: [i8; 6],
}

impl Stm32f413Hub {
    pub unsafe fn init() -> Self {
        // Enable GPIOA..GPIOE, TIM1/3/4, USART3, SPI1 clocks
        let ahb1 = read_volatile(RCC_AHB1ENR as *const u32);
        write_volatile(RCC_AHB1ENR as *mut u32, ahb1 | 0x1F);
        let apb1 = read_volatile(RCC_APB1ENR as *const u32);
        write_volatile(RCC_APB1ENR as *mut u32, apb1 | (1 << 1) | (1 << 2) | (1 << 18));
        let apb2 = read_volatile(RCC_APB2ENR as *const u32);
        write_volatile(RCC_APB2ENR as *mut u32, apb2 | (1 << 0) | (1 << 12));

        // Configure SysTick for 1ms tick on 16 MHz HSI reset clock
        write_volatile(SYST_RVR as *mut u32, 16_000 - 1);
        write_volatile(SYST_CVR as *mut u32, 0);
        write_volatile(SYST_CSR as *mut u32, 0x07);

        Self {
            matrix: [0; 25],
            motors: [0; 6],
        }
    }

    fn write_pwm_ccr(port: Port, speed_percent: i8) {
        let abs = speed_percent.unsigned_abs() as u32;
        let duty = (abs * 1000) / 100;
        let (timer, ccr_off) = match port {
            Port::A => (TIM1_BASE, 0x34usize),
            Port::B => (TIM1_BASE, 0x38usize),
            Port::C => (TIM3_BASE, 0x34usize),
            Port::D => (TIM3_BASE, 0x38usize),
            Port::E => (TIM4_BASE, 0x34usize),
            Port::F => (TIM4_BASE, 0x38usize),
        };
        unsafe {
            write_volatile((timer + ccr_off) as *mut u32, duty);
        }
    }

    fn uart_write_byte(byte: u8) {
        unsafe {
            let sr = read_volatile((USART3_BASE + USART_SR) as *const u32);
            if sr & (1 << 7) != 0 {
                write_volatile((USART3_BASE + USART_DR) as *mut u32, u32::from(byte));
            }
        }
    }

    fn spi_flush_matrix(pixels: &[u8; 25]) {
        unsafe {
            for &px in pixels {
                let sr = read_volatile((SPI1_BASE + 0x08) as *const u32);
                if sr & (1 << 1) != 0 {
                    write_volatile((SPI1_BASE + 0x0C) as *mut u32, u32::from(px));
                }
            }
        }
    }
}

impl HubIo for Stm32f413Hub {
    type Error = ();

    fn set_motor(&mut self, command: MotorCommand) -> Result<(), Self::Error> {
        self.motors[command.port as usize] = command.speed_percent;
        Self::write_pwm_ccr(command.port, command.speed_percent);
        Ok(())
    }

    fn read_sensor(&mut self, _port: Port, _kind: SensorKind) -> Result<Option<SensorValue>, Self::Error> {
        // LPF2 UART sensor protocol reader hook (returns None when no sensor active)
        Ok(None)
    }

    fn set_light_matrix(&mut self, command: LightCommand) -> Result<(), Self::Error> {
        self.matrix = command.pixels;
        Self::spi_flush_matrix(&self.matrix);
        Ok(())
    }

    fn set_pixel(&mut self, x: u8, y: u8, brightness: u8) -> Result<(), Self::Error> {
        if x < 5 && y < 5 && brightness <= 10 {
            self.matrix[usize::from(y) * 5 + usize::from(x)] = brightness;
            Self::spi_flush_matrix(&self.matrix);
        }
        Ok(())
    }

    fn write_text(&mut self, text: &str) -> Result<(), Self::Error> {
        // Simple 5x5 glyph indicator pulse per character
        self.matrix = [0; 25];
        for (idx, b) in text.bytes().take(5).enumerate() {
            let row = (usize::from(b) + idx) % 5;
            self.matrix[row * 5 + idx] = 10;
        }
        Self::spi_flush_matrix(&self.matrix);
        Ok(())
    }

    fn log(&mut self, message: &str) {
        for &b in message.as_bytes() {
            Self::uart_write_byte(b);
        }
        Self::uart_write_byte(b'\n');
    }

    fn sleep_ms(&mut self, ms: u32) {
        let start = MS_TICKS.load(Ordering::Relaxed);
        while MS_TICKS.load(Ordering::Relaxed).wrapping_sub(start) < ms {
            unsafe { asm!("wfi", options(nomem, nostack)) };
        }
    }
}
