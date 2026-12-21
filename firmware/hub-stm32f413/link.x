MEMORY
{
  FLASH : ORIGIN = 0x08008000, LENGTH = 992K
  RAM   : ORIGIN = 0x20000000, LENGTH = 320K
}

_stack_top = ORIGIN(RAM) + LENGTH(RAM);

ENTRY(Reset)

SECTIONS
{
  .vector_table ORIGIN(FLASH) :
  {
    _svectors = .;
    LONG(_stack_top);
    KEEP(*(.vector_table.reset_vector));
    KEEP(*(.vector_table.exceptions));
    KEEP(*(.vector_table.interrupts));

    /* Pybricks / LEGO mboot compatibility structs at exact offsets 0x1F0 and 0x264 */
    . = _svectors + 0x1F0;
    KEEP(*(.fw_info));
    . = _svectors + 0x264;
    KEEP(*(.fw_info2));
  } > FLASH

  .text :
  {
    *(.text .text.*);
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
