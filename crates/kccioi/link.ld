ENTRY(_start)
SECTIONS {
 . = 0x100000000;
 .text : { *(.text.start) *(.text*) }
 .rodata : { *(.rodata*) *(.srodata*) }
 .data : { *(.data*) *(.sdata*) *(.got*) }
 .bss : { *(.bss*) *(.sbss*) }
 /DISCARD/ : { *(.eh_frame*) }
}

