#include <stdio.h>
int main(void) {
    long best = 0, best_n = 0;
    for (long n = 1; n < 3000000; n++) {
        long x = n, steps = 0;
        while (x != 1) {
            if (x % 2 == 0) x = x / 2; else x = 3 * x + 1;
            steps++;
        }
        if (steps > best) { best = steps; best_n = n; }
    }
    printf("%ld %ld\n", best_n, best);
}
