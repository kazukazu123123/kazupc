ENTRY(_start)
SECTIONS {
 . = 0;
 .text : { *(.text.start) *(.text*) }
 .rodata : { *(.rodata*) }
 .data : { *(.data*) *(.sdata*) }
 . = ALIGN(8);
 __bss_start = .;
 .bss : { *(.bss*) *(.sbss*) *(COMMON) }
 . = ALIGN(8);
 __bss_end = .;
 _image_end = .;
}
