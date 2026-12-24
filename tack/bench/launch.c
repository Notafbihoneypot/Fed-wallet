/* Runs a program and reports its own time and peak memory on stderr. Python
   can't do this directly: a child's peak starts at the size of its parent. */
#include <stdio.h>
#include <sys/resource.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>
int main(int argc, char **argv) {
    struct timespec a, b;
    struct rusage use;
    int status;
    clock_gettime(CLOCK_MONOTONIC, &a);
    if (fork() == 0) { execvp(argv[1], argv + 1); _exit(127); }
    wait4(-1, &status, 0, &use);
    clock_gettime(CLOCK_MONOTONIC, &b);
    fprintf(stderr, "%f %f\n", b.tv_sec - a.tv_sec + (b.tv_nsec - a.tv_nsec) / 1e9, use.ru_maxrss / 1024.0);
    return status != 0;
}
