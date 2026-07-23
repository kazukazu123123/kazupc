/*
 * kazucpu.h - helpers to call kazucpu's custom system calls from C.
 *
 * Usage:
 *   #include <kazucpu.h>
 *   int main(void) { kazucpu_puts("Hello\n"); return 0; }
 *
 * Build (without the standard library):
 *   clang --target=riscv32 -march=rv32imc -mabi=ilp32 \
 *         -nostdlib -ffreestanding -e main -I include -O1 -o a.elf a.c
 *
 * See SYSCALL.md for the ABI details.
 */
#ifndef KAZUCPU_H
#define KAZUCPU_H

/* This header is RISC-V only (it uses ecall and the a0/a7 registers). */
#if !defined(__riscv)
#error "kazucpu.h is for RISC-V targets only (use --target=riscv32)"
#endif

/* System call numbers */
#define KAZUCPU_SYS_PRINT_INT 1 /* a0=value                     */
#define KAZUCPU_SYS_WRITE     2 /* a0=fd, a1=buf, a2=len -> a0=n */
#define KAZUCPU_SYS_PUTCHAR   4 /* a0=char                      */
#define KAZUCPU_SYS_EXIT      5 /* a0=exit code                 */
#define KAZUCPU_SYS_READ      6 /* a0=fd, a1=buf, a2=len -> a0=n */

/* Standard file descriptors */
#define KAZUCPU_STDIN  0
#define KAZUCPU_STDOUT 1
#define KAZUCPU_STDERR 2

/* ---- Low level: emit ecall directly, 0..3 argument variants ---- */

static inline long kazucpu_syscall0(long n) {
    register long a7 asm("a7") = n;
    register long a0 asm("a0");
    asm volatile("ecall" : "=r"(a0) : "r"(a7) : "memory");
    return a0;
}
static inline long kazucpu_syscall1(long n, long arg0) {
    register long a7 asm("a7") = n;
    register long a0 asm("a0") = arg0;
    asm volatile("ecall" : "+r"(a0) : "r"(a7) : "memory");
    return a0;
}
static inline long kazucpu_syscall3(long n, long arg0, long arg1, long arg2) {
    register long a7 asm("a7") = n;
    register long a0 asm("a0") = arg0;
    register long a1 asm("a1") = arg1;
    register long a2 asm("a2") = arg2;
    asm volatile("ecall" : "+r"(a0) : "r"(a1), "r"(a2), "r"(a7) : "memory");
    return a0;
}

/* ---- High level: convenient wrappers ---- */

/* Write len bytes to fd. Returns the number of bytes written. */
static inline long kazucpu_write(long fd, const char *buf, long len) {
    return kazucpu_syscall3(KAZUCPU_SYS_WRITE, fd, (long)buf, len);
}

/* Read up to len bytes from fd into buf. Returns the number of bytes read. */
static inline long kazucpu_read(long fd, char *buf, long len) {
    return kazucpu_syscall3(KAZUCPU_SYS_READ, fd, (long)buf, len);
}

/* Length of a NUL-terminated string (self-contained, no libc). */
static inline long kazucpu_strlen(const char *s) {
    long n = 0;
    while (s[n]) n++;
    return n;
}

/* Write a string to standard output (no trailing newline). */
static inline long kazucpu_puts(const char *s) {
    return kazucpu_write(KAZUCPU_STDOUT, s, kazucpu_strlen(s));
}

/* Write a single character to standard output. */
static inline void kazucpu_putchar(char c) {
    kazucpu_syscall1(KAZUCPU_SYS_PUTCHAR, (unsigned char)c);
}

/* Print an integer in decimal (with a trailing newline). */
static inline void kazucpu_print_int(long v) {
    kazucpu_syscall1(KAZUCPU_SYS_PRINT_INT, v);
}

/* Terminate the program (does not return). */
static inline void kazucpu_exit(long code) {
    kazucpu_syscall1(KAZUCPU_SYS_EXIT, code);
    __builtin_unreachable();
}

#endif /* KAZUCPU_H */
