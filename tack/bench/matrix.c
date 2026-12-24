#include <stdio.h>
#include <stdlib.h>
static double **zero(long n) {
    double **m = malloc(n * sizeof *m);
    for (long i = 0; i < n; i++) m[i] = calloc(n, sizeof **m);
    return m;
}
static double **make(long n) {
    double **m = zero(n);
    for (long i = 0; i < n; i++)
        for (long j = 0; j < n; j++) m[i][j] = (double)(i * j % 7) + 0.5;
    return m;
}
int main(void) {
    long n = 1000;
    double **a = make(n), **b = make(n), **c = zero(n), total = 0;
    for (long i = 0; i < n; i++)
        for (long k = 0; k < n; k++) {
            double x = a[i][k];
            for (long j = 0; j < n; j++) c[i][j] += x * b[k][j];
        }
    for (long i = 0; i < n; i++)
        for (long j = 0; j < n; j++) total += c[i][j];
    printf("%.1f\n", total);
}
