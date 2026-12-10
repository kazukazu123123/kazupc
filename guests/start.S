.section .text.start
.global _start
_start:
 li sp, 0x08000000
 call main
1: wfi
 j 1b
