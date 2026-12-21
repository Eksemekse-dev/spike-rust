#![no_std]
#![no_main]

use core::arch::asm;
use core::panic::PanicInfo;
use core::ptr::{read_volatile, write_volatile};
use core::sync::atomic::{AtomicU32, Ordering};
use spikerust_runtime_core::{
    parse_sprb, HubIo, LightCommand, MotorCommand, Port, SensorKind, SensorValue, Vm,
    SPRB_HEADER_LEN,
};

const USER_SLOT_BASE: usize = 0x0808_0000;
const USER_SLOT_SIZE: usize = 128 * 1024;

// Cortex-M4F System Control & SysTick registers
const SCB_VTOR: usize = 0xE000_ED08;
const SYST_CSR: usize = 0xE000_E010;
const SYST_RVR: usize = 0xE000_E014;
const SYST_CVR: usize = 0xE000_E018;

// STM32F413 RCC registers
const RCC_AHB1ENR: usize = 0x4002_3830;
const RCC_APB1ENR: usize = 0x4002_3840;
const RCC_APB2ENR: usize = 0x4002_3844;

// STM32F413 GPIO base addresses
const GPIOA_BASE: usize = 0x4002_0000;
const GPIOB_BASE: usize = 0x4002_0400;
const GPIOC_BASE: usize = 0x4002_0800;
const GPIOE_BASE: usize = 0x4002_1000;

const GPIO_MODER_OFF: usize = 0x00;
const GPIO_OSPEEDR_OFF: usize = 0x08;
const GPIO_BSRR_OFF: usize = 0x18;
const GPIO_AFRL_OFF: usize = 0x20;
const GPIO_AFRH_OFF: usize = 0x24;

// ADC1 inputs used by the SPIKE Prime center power-button resistor ladder.
const ADC1_BASE: usize = 0x4001_2000;
const ADC_COMMON_CCR: usize = 0x4001_2304;
const ADC_SR_OFF: usize = 0x00;
const ADC_CR1_OFF: usize = 0x04;
const ADC_CR2_OFF: usize = 0x08;
const ADC_SMPR1_OFF: usize = 0x0C;
const ADC_SMPR2_OFF: usize = 0x10;
const ADC_SQR1_OFF: usize = 0x2C;
const ADC_SQR3_OFF: usize = 0x34;
const ADC_DR_OFF: usize = 0x4C;

// Peripherals matching Pybricks lib/pbio/platform/prime_hub_f4/platform.c
const SPI1_BASE: usize = 0x4001_3000;
const TIM1_BASE: usize = 0x4001_0000;
const TIM3_BASE: usize = 0x4000_0400;
const TIM4_BASE: usize = 0x4000_0800;
const TIM12_BASE: usize = 0x4000_1800;

// LEGO SPIKE Prime / Pybricks mboot compatibility header (offsets 0x1F0 and 0x264)
#[repr(C)]
pub struct LegoFwInfo {
    hub_ui_color: u8,
    mcu_name: [u8; 15],
    unknown: u8,
    board_name: [u8; 15],
}

const FW_INFO_VALUE: LegoFwInfo = LegoFwInfo {
    hub_ui_color: 0x0d, // Must be < 0x0F for mboot validation
    mcu_name: *b"STM32F413\0\0\0\0\0\0",
    unknown: 0x00,
    board_name: *b"SPIKE Prime\0\0\0\0",
};

#[link_section = ".fw_info"]
#[used]
pub static FW_INFO: LegoFwInfo = FW_INFO_VALUE;

#[link_section = ".fw_info2"]
#[used]
pub static FW_INFO2: LegoFwInfo = FW_INFO_VALUE;

static MS_TICKS: AtomicU32 = AtomicU32::new(0);
static POWER_BUTTON_HELD_AT: AtomicU32 = AtomicU32::new(u32::MAX);

#[link_section = ".vector_table.reset_vector"]
#[no_mangle]
pub static __RESET_VECTOR: unsafe extern "C" fn() -> ! = Reset;

#[link_section = ".vector_table.exceptions"]
#[no_mangle]
pub static __EXCEPTIONS: [Option<unsafe extern "C" fn()>; 14] = [
    Some(DefaultHandler), // NMI
    Some(HardFault),      // HardFault
    Some(HardFault),      // MemManage
    Some(HardFault),      // BusFault
    Some(HardFault),      // UsageFault
    None,
    None,
    None,
    None,
    Some(DefaultHandler), // SVCall
    Some(DefaultHandler), // DebugMonitor
    None,
    Some(DefaultHandler), // PendSV
    Some(SysTick),        // SysTick
];

// STM32F413 has 102 peripheral interrupts up to 0x1D8 before FW_INFO @ 0x1F0
#[link_section = ".vector_table.interrupts"]
#[no_mangle]
pub static __INTERRUPTS: [Option<unsafe extern "C" fn()>; 102] = [Some(DefaultHandler); 102];

extern "C" {
    static _svectors: u32;
    static _sidata: u32;
    static mut _sdata: u32;
    static mut _edata: u32;
    static mut _sbss: u32;
    static mut _ebss: u32;
}

// TI TLC5955 769-bit (97 byte) control latch: MC=3.2mA, BC=127, DC=127, DSPRPT=1, ESPWM=1, LSDVLT=1
const fn make_tlc5955_control_latch() -> [u8; 97] {
    let mut b = [0u8; 97];
    b[0] = 0x01; // bit 768 = 1 (control mode)
    b[1] = 0x96; // magic control latch header 0x96
    b[50] = 0x06; // lsdvlt=1, espwm=1, rfresh=0
    b[51] = 0x7F; // tmgrst=0, dsprpt=1, bc=127
    b[52] = 0xFF;
    b[53] = 0xFE; // bc=127, mc=0 (3.2mA)
    b[54] = 0x00;
    let mut i = 55usize;
    while i < 96 {
        b[i] = 0xFF; // dc = 127 across all 48 channels
        i += 1;
    }
    b[96] = (((127u8) << 7) | 127u8) & 0xFF; // equals 0xFF
    b
}

static TLC5955_CONTROL_LATCH: [u8; 97] = make_tlc5955_control_latch();

// Exact Pybricks prime_hub_f4 5x5 matrix -> TLC5955 channel index map
const MATRIX_TLC_CHANNELS: [u8; 25] = [
    38, 36, 41, 46, 33,
    37, 28, 39, 47, 21,
    24, 29, 31, 45, 23,
    26, 27, 32, 34, 22,
    25, 40, 30, 35, 9,
];

#[no_mangle]
pub unsafe extern "C" fn Reset() -> ! {
    // 1. Point Cortex-M4 VTOR to relocated firmware vector table BEFORE enabling IRQs/SysTick!
    write_volatile(SCB_VTOR as *mut u32, (&raw const _svectors) as u32);

    // 2. Enable GPIOA..GPIOE clocks immediately and latch PA13 HIGH (main hub power keep)!
    let ahb1 = read_volatile(RCC_AHB1ENR as *const u32);
    write_volatile(RCC_AHB1ENR as *mut u32, ahb1 | 0x1F);
    gpio_set_output(GPIOA_BASE, 13, 0);
    gpio_write(GPIOA_BASE, 13, true); // PA13 = POWER_EN HIGH
    gpio_set_output(GPIOA_BASE, 14, 0);
    gpio_write(GPIOA_BASE, 14, true); // PA14 = PORT_VCC 3.3V HIGH

    // 3. Copy .data from FLASH to SRAM
    let mut src = &raw const _sidata;
    let mut dst = &raw mut _sdata;
    let end = &raw mut _edata;
    while dst < end {
        write_volatile(dst, read_volatile(src));
        src = src.add(1);
        dst = dst.add(1);
    }

    // 4. Zero .bss in SRAM
    let mut bss = &raw mut _sbss;
    let bss_end = &raw mut _ebss;
    while bss < bss_end {
        write_volatile(bss, 0);
        bss = bss.add(1);
    }

    let mut hub = Stm32f413Hub::init();
    hub.log("SpikeRust Native Firmware (STM32F413 Cortex-M4F) boot OK");

    if let Some(user_prog) = unsafe { load_user_slot_program() } {
        if let Ok(mut vm) = Vm::new(user_prog) {
            let _ = vm.run(&mut hub, None);
        }
    } else {
        // Default visible emerald animation pattern when flashed without user program yet
        let _ = hub.set_pixel(2, 2, 10);
        let _ = hub.set_pixel(1, 2, 6);
        let _ = hub.set_pixel(3, 2, 6);
        let _ = hub.set_pixel(2, 1, 6);
        let _ = hub.set_pixel(2, 3, 6);
    }

    // Heartbeat loop on center matrix dot so user always sees firmware is alive
    let mut bright = true;
    loop {
        hub.sleep_ms(600);
        if unsafe { load_user_slot_program() }.is_none() {
            bright = !bright;
            let _ = hub.set_pixel(2, 2, if bright { 10 } else { 2 });
        }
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

#[inline]
unsafe fn gpio_set_output(port_base: usize, pin: u32, speed: u32) {
    let shift = pin * 2;
    let moder = read_volatile((port_base + GPIO_MODER_OFF) as *const u32);
    write_volatile((port_base + GPIO_MODER_OFF) as *mut u32, (moder & !(0b11 << shift)) | (0b01 << shift));
    let spd = read_volatile((port_base + GPIO_OSPEEDR_OFF) as *const u32);
    write_volatile((port_base + GPIO_OSPEEDR_OFF) as *mut u32, (spd & !(0b11 << shift)) | ((speed & 0b11) << shift));
}

#[inline]
unsafe fn gpio_set_af(port_base: usize, pin: u32, af: u32, speed: u32) {
    let shift = pin * 2;
    let moder = read_volatile((port_base + GPIO_MODER_OFF) as *const u32);
    write_volatile((port_base + GPIO_MODER_OFF) as *mut u32, (moder & !(0b11 << shift)) | (0b10 << shift));
    let spd = read_volatile((port_base + GPIO_OSPEEDR_OFF) as *const u32);
    write_volatile((port_base + GPIO_OSPEEDR_OFF) as *mut u32, (spd & !(0b11 << shift)) | ((speed & 0b11) << shift));
    let afr_off = if pin < 8 { GPIO_AFRL_OFF } else { GPIO_AFRH_OFF };
    let af_shift = (pin % 8) * 4;
    let afr = read_volatile((port_base + afr_off) as *const u32);
    write_volatile((port_base + afr_off) as *mut u32, (afr & !(0xF << af_shift)) | ((af & 0xF) << af_shift));
}

#[inline]
unsafe fn gpio_write(port_base: usize, pin: u32, high: bool) {
    let bit = if high { 1u32 << pin } else { 1u32 << (pin + 16) };
    write_volatile((port_base + GPIO_BSRR_OFF) as *mut u32, bit);
}

pub struct Stm32f413Hub {
    matrix: [u8; 25],
    motors: [i8; 6],
    gs_latch: [u8; 97],
}

impl Stm32f413Hub {
    pub unsafe fn init() -> Self {
        let ahb1 = read_volatile(RCC_AHB1ENR as *const u32);
        write_volatile(RCC_AHB1ENR as *mut u32, ahb1 | 0x1F); // GPIOA..E

        // APB1: TIM3 (bit1), TIM4 (bit2), TIM12 (bit6)
        let apb1 = read_volatile(RCC_APB1ENR as *const u32);
        write_volatile(RCC_APB1ENR as *mut u32, apb1 | (1 << 1) | (1 << 2) | (1 << 6));

        // APB2: TIM1 (bit0), SPI1 (bit12), SYSCFG (bit14)
        let apb2 = read_volatile(RCC_APB2ENR as *const u32);
        write_volatile(RCC_APB2ENR as *mut u32, apb2 | (1 << 0) | (1 << 12) | (1 << 14));

        // Initialize ADC1 for the center power-button resistor ladder (PC4 / channel 14).
        Self::init_button_adc();

        // Configure SysTick for 1ms tick on 16 MHz HSI clock
        write_volatile(SYST_RVR as *mut u32, 16_000 - 1);
        write_volatile(SYST_CVR as *mut u32, 0);
        write_volatile(SYST_CSR as *mut u32, 0x07);

        // Configure motor H-bridge PWM pins (matching Pybricks prime_hub_f4/platform.c)
        // Port A/B: PE9, PE11, PE13, PE14 -> TIM1 AF1
        for pin in [9u32, 11, 13, 14] {
            gpio_set_af(GPIOE_BASE, pin, 1, 1);
        }
        // Port C/D: PB6, PB7, PB8, PB9 -> TIM4 AF2
        for pin in [6u32, 7, 8, 9] {
            gpio_set_af(GPIOB_BASE, pin, 2, 1);
        }
        // Port E/F: PC6, PC7, PC8, PB1 -> TIM3 AF2
        for pin in [6u32, 7, 8] {
            gpio_set_af(GPIOC_BASE, pin, 2, 1);
        }
        gpio_set_af(GPIOB_BASE, 1, 2, 1);

        Self::init_pwm_timer(TIM1_BASE, true);
        Self::init_pwm_timer(TIM3_BASE, false);
        Self::init_pwm_timer(TIM4_BASE, false);

        // Configure TLC5955 LED controller:
        // PA15 = LAT (output PP), PA5/PA6/PA7 = SPI1 AF5, PB15 = TIM12_CH2 GSCLK AF9
        gpio_set_output(GPIOA_BASE, 15, 0);
        gpio_write(GPIOA_BASE, 15, false);
        gpio_set_af(GPIOA_BASE, 5, 5, 3);
        gpio_set_af(GPIOA_BASE, 6, 5, 3);
        gpio_set_af(GPIOA_BASE, 7, 5, 3);
        gpio_set_af(GPIOB_BASE, 15, 9, 1);

        // TIM12 CH2 @ 50% duty (~3.2 MHz GSCLK from 16 MHz APB1)
        write_volatile((TIM12_BASE + 0x28) as *mut u32, 0); // PSC = 0 (/1)
        write_volatile((TIM12_BASE + 0x2C) as *mut u32, 4); // ARR = 4 (3.2 MHz)
        write_volatile((TIM12_BASE + 0x38) as *mut u32, 2); // CCR2 = 2 (50%)
        write_volatile((TIM12_BASE + 0x18) as *mut u32, 0x6800); // CCMR1 OC2M=PWM1 + OC2PE
        write_volatile((TIM12_BASE + 0x20) as *mut u32, 0x0010); // CCER CC2E
        write_volatile((TIM12_BASE + 0x00) as *mut u32, 0x0081); // CR1 ARPE + CEN

        // SPI1: Master, SSM + SSI, BR=/4 (4 MHz), 8-bit, SPE
        write_volatile((SPI1_BASE + 0x04) as *mut u32, 0);
        write_volatile((SPI1_BASE + 0x00) as *mut u32, (1 << 9) | (1 << 8) | (1 << 6) | (0b001 << 3) | (1 << 2));

        // Send TLC5955 control latch twice (per Pybricks pwm_tlc5955_stm32.c)
        Self::spi1_send_latch(&TLC5955_CONTROL_LATCH);
        Self::spi1_send_latch(&TLC5955_CONTROL_LATCH);

        let mut hub = Self {
            matrix: [0; 25],
            motors: [0; 6],
            gs_latch: [0; 97],
        };
        // Light Status Button LED green (top g=ch4, bottom g=ch7) so user sees firmware booted!
        hub.set_tlc_channel(4, 0x2200);
        hub.set_tlc_channel(7, 0x2200);
        hub.flush_tlc_grayscale();
        hub
    }

    unsafe fn init_button_adc() {
        // The SPIKE Prime center button is on resistor ladder DEV_0:
        // PC4 -> ADC1_IN14. Use the same 12-bit thresholds as Pybricks.
        let apb2 = read_volatile(RCC_APB2ENR as *const u32);
        write_volatile(RCC_APB2ENR as *mut u32, apb2 | (1 << 8));

        for (port, pin) in [(GPIOC_BASE, 4u32), (GPIOA_BASE, 1u32)] {
            let shift = pin * 2;
            let moder = read_volatile((port + GPIO_MODER_OFF) as *const u32);
            write_volatile(
                (port + GPIO_MODER_OFF) as *mut u32,
                (moder & !(0b11 << shift)) | (0b11 << shift),
            );
        }

        // ADC clock = PCLK2 / 4. Configure long sampling times for the
        // high-impedance resistor ladder and single-channel conversions.
        let ccr = read_volatile(ADC_COMMON_CCR as *const u32);
        write_volatile(ADC_COMMON_CCR as *mut u32, (ccr & !(0b11 << 16)) | (0b01 << 16));
        write_volatile((ADC1_BASE + ADC_CR1_OFF) as *mut u32, 0);
        write_volatile((ADC1_BASE + ADC_CR2_OFF) as *mut u32, 0);
        let smpr1 = read_volatile((ADC1_BASE + ADC_SMPR1_OFF) as *const u32);
        write_volatile(
            (ADC1_BASE + ADC_SMPR1_OFF) as *mut u32,
            (smpr1 & !(0b111 << 12)) | (0b111 << 12), // channel 14, 480 cycles
        );
        let smpr2 = read_volatile((ADC1_BASE + ADC_SMPR2_OFF) as *const u32);
        write_volatile(
            (ADC1_BASE + ADC_SMPR2_OFF) as *mut u32,
            (smpr2 & !(0b111 << 3)) | (0b111 << 3), // channel 1, 480 cycles
        );
        write_volatile((ADC1_BASE + ADC_SQR1_OFF) as *mut u32, 0);
        write_volatile((ADC1_BASE + ADC_SQR3_OFF) as *mut u32, 14);
        write_volatile((ADC1_BASE + ADC_CR2_OFF) as *mut u32, 1); // ADON
    }

    unsafe fn read_button_adc(channel: u32) -> Option<u16> {
        write_volatile((ADC1_BASE + ADC_SQR3_OFF) as *mut u32, channel & 0x1F);
        write_volatile((ADC1_BASE + ADC_CR2_OFF) as *mut u32, (1 << 0) | (1 << 30));
        let mut timeout = 100_000u32;
        while read_volatile((ADC1_BASE + ADC_SR_OFF) as *const u32) & (1 << 1) == 0 {
            if timeout == 0 {
                return None;
            }
            timeout -= 1;
            core::hint::spin_loop();
        }
        Some(read_volatile((ADC1_BASE + ADC_DR_OFF) as *const u32) as u16)
    }

    unsafe fn poll_power_button() {
        // Pybricks resistor-ladder DEV_0 levels for the SPIKE Prime hub.
        // CH_1 is the center button; inputs are active-low.
        let pressed = Self::read_button_adc(14).is_some_and(|value| {
            (value <= 3142 && value > 2634) || (value <= 2209 && value > 1800)
        });
        let now = MS_TICKS.load(Ordering::Relaxed);
        if pressed {
            let held_at = POWER_BUTTON_HELD_AT.load(Ordering::Relaxed);
            if held_at == u32::MAX {
                POWER_BUTTON_HELD_AT.store(now, Ordering::Relaxed);
            } else if now.wrapping_sub(held_at) >= 10_000 {
                // Stop external port power first, then release the hardware
                // power latch. The hub turns fully off when PA13 goes low.
                gpio_write(GPIOA_BASE, 14, false);
                gpio_write(GPIOA_BASE, 13, false);
                loop {
                    asm!("wfi", options(nomem, nostack));
                }
            }
        } else {
            POWER_BUTTON_HELD_AT.store(u32::MAX, Ordering::Relaxed);
        }
    }

    unsafe fn init_pwm_timer(tim_base: usize, has_bdtr: bool) {
        write_volatile((tim_base + 0x28) as *mut u32, 0);    // PSC = 0 (/1)
        write_volatile((tim_base + 0x2C) as *mut u32, 1000); // ARR = 1000 (~16 kHz PWM)
        write_volatile((tim_base + 0x18) as *mut u32, 0x6868); // CCMR1 CH1/CH2 PWM1 + preload
        write_volatile((tim_base + 0x1C) as *mut u32, 0x6868); // CCMR2 CH3/CH4 PWM1 + preload
        write_volatile((tim_base + 0x20) as *mut u32, 0x1111); // CCER enable CH1..CH4
        if has_bdtr {
            write_volatile((tim_base + 0x44) as *mut u32, 1 << 15); // TIM1 BDTR MOE = 1
        }
        write_volatile((tim_base + 0x00) as *mut u32, 0x0081); // CR1 ARPE + CEN
    }

    unsafe fn spi1_send_latch(bytes: &[u8; 97]) {
        for &b in bytes {
            while read_volatile((SPI1_BASE + 0x08) as *const u32) & (1 << 1) == 0 {}
            write_volatile((SPI1_BASE + 0x0C) as *mut u32, u32::from(b));
        }
        while read_volatile((SPI1_BASE + 0x08) as *const u32) & (1 << 7) != 0 {} // BSY
        gpio_write(GPIOA_BASE, 15, true);
        for _ in 0..32 {
            core::hint::spin_loop();
        }
        gpio_write(GPIOA_BASE, 15, false);
    }

    fn set_tlc_channel(&mut self, ch: u8, duty: u16) {
        let idx = usize::from(ch) * 2 + 1;
        if idx + 1 < self.gs_latch.len() {
            self.gs_latch[idx] = (duty >> 8) as u8;
            self.gs_latch[idx + 1] = duty as u8;
        }
    }

    fn flush_tlc_grayscale(&mut self) {
        self.gs_latch[0] = 0x00; // bit 768 = 0 (grayscale latch)
        for i in 0..25 {
            let duty = (u16::from(self.matrix[i].min(10)) * 0xFFFF) / 10;
            self.set_tlc_channel(MATRIX_TLC_CHANNELS[i], duty);
        }
        unsafe { Self::spi1_send_latch(&self.gs_latch) };
    }

    fn write_pwm_ccr(port: Port, speed_percent: i8) {
        let duty = (u32::from(speed_percent.unsigned_abs().min(100)) * 1000) / 100;
        let (pin1_duty, pin2_duty) = if speed_percent >= 0 {
            (duty, 0)
        } else {
            (0, duty)
        };
        let (timer, ccr1_off, ccr2_off) = match port {
            Port::A => (TIM1_BASE, 0x34usize, 0x38usize),
            Port::B => (TIM1_BASE, 0x3Cusize, 0x40usize),
            Port::C => (TIM4_BASE, 0x34usize, 0x38usize),
            Port::D => (TIM4_BASE, 0x3Cusize, 0x40usize),
            Port::E => (TIM3_BASE, 0x34usize, 0x38usize),
            Port::F => (TIM3_BASE, 0x3Cusize, 0x40usize),
        };
        unsafe {
            write_volatile((timer + ccr1_off) as *mut u32, pin1_duty);
            write_volatile((timer + ccr2_off) as *mut u32, pin2_duty);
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
        Ok(None)
    }

    fn set_light_matrix(&mut self, command: LightCommand) -> Result<(), Self::Error> {
        self.matrix = command.pixels;
        self.flush_tlc_grayscale();
        Ok(())
    }

    fn set_pixel(&mut self, x: u8, y: u8, brightness: u8) -> Result<(), Self::Error> {
        if x < 5 && y < 5 && brightness <= 10 {
            self.matrix[usize::from(y) * 5 + usize::from(x)] = brightness;
            self.flush_tlc_grayscale();
        }
        Ok(())
    }

    fn write_text(&mut self, text: &str) -> Result<(), Self::Error> {
        self.matrix = [0; 25];
        for (idx, b) in text.bytes().take(5).enumerate() {
            let row = (usize::from(b) + idx) % 5;
            self.matrix[row * 5 + idx] = 10;
        }
        self.flush_tlc_grayscale();
        Ok(())
    }

    fn log(&mut self, _message: &str) {}

    fn sleep_ms(&mut self, ms: u32) {
        let start = MS_TICKS.load(Ordering::Relaxed);
        let mut last_button_poll = start;
        while MS_TICKS.load(Ordering::Relaxed).wrapping_sub(start) < ms {
            let now = MS_TICKS.load(Ordering::Relaxed);
            if now.wrapping_sub(last_button_poll) >= 10 {
                last_button_poll = now;
                unsafe { Self::poll_power_button() };
            }
            unsafe { asm!("wfi", options(nomem, nostack)) };
        }
    }
}
