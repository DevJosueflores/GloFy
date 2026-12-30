#include <stdio.h>
#include <stdint.h>
static int64_t fib(int64_t n) { return n < 2 ? n : fib(n - 1) + fib(n - 2); }
int main(void) {
    int64_t total = 0, i = 0;
    while (i < 20000000) { total += i % 7; i++; }
    printf("loop: %lld\n", (long long)total);
    printf("fib: %lld\n", (long long)fib(28));
    return 0;
}
