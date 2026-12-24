#include <stdio.h>
#include <stdlib.h>
#include <stdbool.h>
int main(void) {
    long n = 100000000, count = 0;
    bool *composite = calloc(n + 1, 1);
    for (long i = 2; i <= n; i++) {
        if (composite[i]) continue;
        count++;
        for (long j = i * i; j <= n; j += i) composite[j] = true;
    }
    printf("%ld\n", count);
    free(composite);
}
