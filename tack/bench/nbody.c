#include <math.h>
#include <stdio.h>
typedef struct { double x, y, z, vx, vy, vz, mass; } Body;
static void advance(Body *b, long n, double dt) {
    for (long i = 0; i < n; i++)
        for (long j = i + 1; j < n; j++) {
            double dx = b[i].x - b[j].x, dy = b[i].y - b[j].y, dz = b[i].z - b[j].z;
            double d2 = dx * dx + dy * dy + dz * dz, mag = dt / (d2 * sqrt(d2));
            double mi = b[i].mass * mag, mj = b[j].mass * mag;
            b[i].vx -= dx * mj; b[i].vy -= dy * mj; b[i].vz -= dz * mj;
            b[j].vx += dx * mi; b[j].vy += dy * mi; b[j].vz += dz * mi;
        }
    for (long i = 0; i < n; i++) {
        b[i].x += dt * b[i].vx; b[i].y += dt * b[i].vy; b[i].z += dt * b[i].vz;
    }
}
static double energy(Body *b, long n) {
    double e = 0;
    for (long i = 0; i < n; i++) {
        e += 0.5 * b[i].mass * (b[i].vx * b[i].vx + b[i].vy * b[i].vy + b[i].vz * b[i].vz);
        for (long j = i + 1; j < n; j++) {
            double dx = b[i].x - b[j].x, dy = b[i].y - b[j].y, dz = b[i].z - b[j].z;
            e -= b[i].mass * b[j].mass / sqrt(dx * dx + dy * dy + dz * dz);
        }
    }
    return e;
}
int main(void) {
    Body b[] = {{0, 0, 0, 0, 0, 0, 39.5},
                {4.84, -1.16, -0.10, 0.60, 2.81, -0.02, 0.037},
                {8.34, 4.12, -0.40, -1.01, 1.82, 0.008, 0.011},
                {12.89, -15.11, -0.22, 1.08, 0.86, -0.01, 0.0017},
                {15.37, -25.9, 0.179, 0.979, 0.594, -0.034, 0.002}};
    for (long i = 0; i < 20000000; i++) advance(b, 5, 0.001);
    printf("%.15g\n", energy(b, 5));
}
