ENTRY(Reset);
MEMORY
{
  /* 32 KiB (0x08000000..0x08007FFF) is reserved for LEGO's immutable DFU bootloader. */
  FLASH (rx) : ORIGIN = 0x08008000, LENGTH = 864K
  /* Sector 11 (128 KiB) stores uploaded native SPRB user programs. */
  USERSLOT (r) : ORIGIN = 0x080E0000, LENGTH = 128K
  RAM (rwx)  : ORIGIN = 0x20000000, LENGTH = 320K
}

_estack = ORIGIN(RAM) + LENGTH(RAM);
_user_slot_addr = ORIGIN(USERSLOT);

SECTIONS
{
  .vector_table ORIGIN(FLASH) :
  {
    LONG(_estack);
    KEEP(*(.vector_table.reset_vector));
    KEEP(*(.vector_table.exceptions));
    . = ALIGN(4);
  } > FLASH

  .text :
  {
    *(.text .text.*);
    . = ALIGN(4);
  } > FLASH

  .rodata :
  {
    *(.rodata .rodata.*);
    . = ALIGN(4);
  } > FLASH

  .data :
  {
    _sdata = .;
    *(.data .data.*);
    . = ALIGN(4);
    _edata = .;
  } > RAM AT > FLASH
  _sidata = LOADADDR(.data);

  .bss (NOLOAD) :
  {
    _sbss = .;
    *(.bss .bss.* COMMON);
    . = ALIGN(4);
    _ebss = .;
  } > RAM

  /DISCARD/ :
  {
    *(.ARM.exidx*);
    *(.ARM.extab*);
  }
}
