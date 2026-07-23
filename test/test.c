/* test.c — comprehensive test for kazucpu */
#include <kazucpu.h>

/* integer tests (I + M) */
long test_add(void)       { return 10 + 32; }
long test_mul(void)       { return 7 * 8; }
long test_div(void)       { return 100 / 7; }
long test_rem(void)       { return 100 % 7; }
long test_fib(int n) {
    if (n <= 1) return n;
    return test_fib(n - 1) + test_fib(n - 2);
}

/* float tests (F + D) */
double test_sqrt_newton(double x) {
    if (x <= 0.0) return 0.0;
    double g = x / 2.0;
    for (int i = 0; i < 20; i++)
        g = (g + x / g) / 2.0;
    return g;
}

float test_float_mul(float a, float b) { return a * b; }

int main(void) {
    int pass = 0, fail = 0;

    /* I extension */
    kazucpu_puts("== I extension ==");
    {
        long r = test_add();
        kazucpu_print_int(r);
        if (r == 42) { pass++; } else { fail++; }
    }

    /* M extension */
    kazucpu_puts("== M extension ==");
    {
        long r = test_mul();
        kazucpu_print_int(r);
        if (r == 56) { pass++; } else { fail++; }
    }
    {
        long r = test_div();
        kazucpu_print_int(r);
        if (r == 14) { pass++; } else { fail++; }
    }
    {
        long r = test_rem();
        kazucpu_print_int(r);
        if (r == 2) { pass++; } else { fail++; }
    }

    /* C extension (recursion = call/ret with compressed instructions) */
    kazucpu_puts("== C extension ==");
    {
        long r = test_fib(10);
        kazucpu_print_int(r);
        if (r == 55) { pass++; } else { fail++; }
    }

    /* F/D extension */
    kazucpu_puts("== F/D extension ==");
    {
        float r = test_float_mul(1.5f, 2.0f);
        kazucpu_print_int((long)r);
        if (r == 3.0f) { pass++; } else { fail++; }
    }
    {
        double r = test_sqrt_newton(25.0);
        kazucpu_print_int((long)r);
        if (r > 4.99 && r < 5.01) { pass++; } else { fail++; }
    }

    /* summary */
    kazucpu_puts("== result ==");
    kazucpu_print_int(pass);
    kazucpu_print_int(fail);

    return fail;
}
