/*
 * kazucpu.h — kazucpu 独自システムコールを C から呼ぶためのヘルパ。
 *
 * 使い方:
 *   #include <kazucpu.h>
 *   int main(void) { kazucpu_puts("Hello\n"); return 0; }
 *
 * ビルド(標準ライブラリなし):
 *   clang --target=riscv32 -march=rv32imc -mabi=ilp32 \
 *         -nostdlib -ffreestanding -e main -I include -O1 -o a.elf a.c
 *
 * ABI の詳細は SYSCALL.md を参照。
 */
#ifndef KAZUCPU_H
#define KAZUCPU_H

/* このヘッダは RISC-V ターゲット専用(ecall と a0/a7 レジスタを使うため)。 */
#if !defined(__riscv)
#error "kazucpu.h is for RISC-V targets only (use --target=riscv32)"
#endif

/* システムコール番号 */
#define KAZUCPU_SYS_PRINT_INT 1 /* a0=値                        */
#define KAZUCPU_SYS_WRITE     2 /* a0=fd, a1=buf, a2=len -> a0=n */
#define KAZUCPU_SYS_PUTCHAR   4 /* a0=文字                      */
#define KAZUCPU_SYS_EXIT      5 /* a0=終了コード                */

/* 標準ファイルディスクリプタ */
#define KAZUCPU_STDOUT 1
#define KAZUCPU_STDERR 2

/* ---- 低レベル: ecall を直接発行する 0〜3 引数版 ---- */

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

/* ---- 高レベル: 使いやすいラッパ ---- */

/* fd へ len バイト書き込む。書けたバイト数を返す。 */
static inline long kazucpu_write(long fd, const char *buf, long len) {
    return kazucpu_syscall3(KAZUCPU_SYS_WRITE, fd, (long)buf, len);
}

/* NUL 終端文字列の長さ(標準ライブラリ非依存の自前版)。 */
static inline long kazucpu_strlen(const char *s) {
    long n = 0;
    while (s[n]) n++;
    return n;
}

/* 文字列を標準出力へ(改行は付けない)。 */
static inline long kazucpu_puts(const char *s) {
    return kazucpu_write(KAZUCPU_STDOUT, s, kazucpu_strlen(s));
}

/* 1文字を標準出力へ。 */
static inline void kazucpu_putchar(char c) {
    kazucpu_syscall1(KAZUCPU_SYS_PUTCHAR, (unsigned char)c);
}

/* 整数を10進で表示(改行付き)。 */
static inline void kazucpu_print_int(long v) {
    kazucpu_syscall1(KAZUCPU_SYS_PRINT_INT, v);
}

/* プログラム終了(戻らない)。 */
static inline void kazucpu_exit(long code) {
    kazucpu_syscall1(KAZUCPU_SYS_EXIT, code);
    __builtin_unreachable();
}

#endif /* KAZUCPU_H */
