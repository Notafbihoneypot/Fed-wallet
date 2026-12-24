/* Tack runtime. Copied into the top of every generated program. */
#ifndef _GNU_SOURCE
#define _GNU_SOURCE
#endif
#include <errno.h>
#include <math.h>
#include <signal.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <unistd.h>

/* List lengths use a different C type from list elements, so the C optimizer
   knows that writing an element can't change a length. */
typedef long tk_int;
typedef long long tk_len;
_Static_assert(sizeof(long) == 8 && sizeof(void *) == 8, "Tack needs a 64-bit Unix target");

#define TK_INLINE static inline __attribute__((always_inline))
#define TK_COLD static __attribute__((cold, noinline, noreturn))
#define TK_UNLIKELY(x) __builtin_expect(!!(x), 0)

typedef struct { char *p; tk_len len, cap; } tk_str; /* cap 0: static text, never freed */

static const char *tk_file;

TK_COLD void tk_trap(int line, const char *msg) {
    fflush(stdout);
    fprintf(stderr, "%s:%d: stopped: %s\n", tk_file, line, msg);
    exit(1);
}
TK_COLD void tk_oob(int line, tk_int i, tk_len len) {
    fflush(stdout);
    fprintf(stderr, "%s:%d: stopped: index %ld is outside 0..%lld\n", tk_file, line, i, len);
    exit(1);
}
TK_COLD void tk_nomem(void) {
    fflush(stdout);
    fprintf(stderr, "%s: stopped: out of memory\n", tk_file);
    exit(1);
}

static void tk_segv(int sig) {
    static const char m[] = "stopped: stack overflow (a function calls itself too deeply)\n";
    (void)!write(2, m, sizeof m - 1);
    _exit(1);
}
static void tk_start(const char *file) {
    static char alt[65536];
    stack_t ss = {.ss_sp = alt, .ss_size = sizeof alt};
    struct sigaction sa;
    memset(&sa, 0, sizeof sa);
    sa.sa_handler = tk_segv;
    sa.sa_flags = SA_ONSTACK;
    tk_file = file;
    if (sigaltstack(&ss, NULL) == 0) {
        sigaction(SIGSEGV, &sa, NULL);
        sigaction(SIGBUS, &sa, NULL);
    }
}

/* ---- checked arithmetic ---- */
#define TK_ARITH(name, builtin)                                                \
    TK_INLINE tk_int name(tk_int a, tk_int b, int line) {                      \
        tk_int r;                                                              \
        if (TK_UNLIKELY(builtin(a, b, &r))) tk_trap(line, "int overflow");     \
        return r;                                                              \
    }
TK_ARITH(tk_add, __builtin_saddl_overflow)
TK_ARITH(tk_sub, __builtin_ssubl_overflow)
TK_ARITH(tk_mul, __builtin_smull_overflow)

TK_INLINE tk_int tk_div(tk_int a, tk_int b, int line) {
    if (TK_UNLIKELY(b == 0)) tk_trap(line, "division by zero");
    if (TK_UNLIKELY(b == -1)) return tk_sub(0, a, line);
    return a / b;
}
TK_INLINE tk_int tk_rem(tk_int a, tk_int b, int line) {
    if (TK_UNLIKELY(b == 0)) tk_trap(line, "division by zero");
    if (TK_UNLIKELY(b == -1)) return 0;
    return a % b;
}
TK_INLINE tk_int tk_shl(tk_int a, tk_int b, int line) {
    if (TK_UNLIKELY((uint64_t)b > 63)) tk_trap(line, "shift must be 0 to 63");
    return (tk_int)((uint64_t)a << b);
}
TK_INLINE tk_int tk_shr(tk_int a, tk_int b, int line) {
    if (TK_UNLIKELY((uint64_t)b > 63)) tk_trap(line, "shift must be 0 to 63");
    return a >> b;
}
TK_INLINE tk_int tk_f2i(double d, int line) {
    if (TK_UNLIKELY(!(d >= -9223372036854775808.0 && d < 9223372036854775808.0)))
        tk_trap(line, "this float doesn't fit in an int");
    return (tk_int)d;
}
TK_INLINE uint8_t tk_to_byte(tk_int v, int line) {
    if (TK_UNLIKELY((uint64_t)v > 255)) tk_trap(line, "this number doesn't fit in a byte (0 to 255)");
    return (uint8_t)v;
}
TK_INLINE int32_t tk_to_i32(tk_int v, int line) {
    if (TK_UNLIKELY(v != (int32_t)v)) tk_trap(line, "this number doesn't fit in an i32");
    return (int32_t)v;
}

/* ---- memory ---- */
static void *tk_grow(void *old, tk_len need, tk_len *cap, size_t size, bool owned) {
    tk_len c = *cap < 4 ? 4 : *cap + *cap / 2;
    size_t bytes;
    if (c < need) c = need;
    if (__builtin_mul_overflow((size_t)c, size, &bytes) || bytes > PTRDIFF_MAX) tk_nomem();
    void *p = owned ? realloc(old, bytes) : malloc(bytes);
    if (!p) tk_nomem();
    *cap = c;
    return p;
}

/* ---- text ---- */
static void tk_append(tk_str *s, const char *p, tk_len n) {
    if (n == 0) return;
    if (s->cap == 0 || s->cap - s->len < n) {
        bool owned = s->cap != 0;
        char *old = s->p;
        if (n > PTRDIFF_MAX - s->len) tk_nomem();
        if (!owned) s->cap = s->len;
        s->p = tk_grow(owned ? old : NULL, s->len + n, &s->cap, 1, owned);
        if (!owned && s->len) memcpy(s->p, old, s->len);
    }
    memcpy(s->p + s->len, p, n);
    s->len += n;
}
#define TK_LIT(text) ((tk_str){(char *)(text), sizeof(text) - 1, 0})

TK_INLINE void drop_str(tk_str *s) { if (s->cap) free(s->p); }
static tk_str copy_str(const tk_str *s) {
    tk_str r = {0};
    if (s->cap == 0) return *s;
    tk_append(&r, s->p, s->len);
    return r;
}
TK_INLINE bool eq_str(const tk_str *a, const tk_str *b) {
    return a->len == b->len && (a->len == 0 || memcmp(a->p, b->p, a->len) == 0);
}
static int cmp_str(const tk_str *a, const tk_str *b) {
    tk_len n = a->len < b->len ? a->len : b->len;
    int c = n ? memcmp(a->p, b->p, n) : 0;
    return c ? c : (a->len > b->len) - (a->len < b->len);
}
static void show_str(tk_str *o, const tk_str *s, bool quote) {
    if (!quote) { tk_append(o, s->p, s->len); return; }
    tk_append(o, "\"", 1);
    for (tk_len i = 0; i < s->len; i++) {
        char c = s->p[i];
        if (c == '\n') tk_append(o, "\\n", 2);
        else if (c == '\t') tk_append(o, "\\t", 2);
        else {
            if (c == '"' || c == '\\') tk_append(o, "\\", 1);
            tk_append(o, &c, 1);
        }
    }
    tk_append(o, "\"", 1);
}

#define TK_SCALAR(N, T)                                                        \
    TK_INLINE void drop_##N(T *v) {}                                           \
    TK_INLINE T copy_##N(const T *v) { return *v; }                            \
    TK_INLINE bool eq_##N(const T *a, const T *b) { return *a == *b; }
TK_SCALAR(int, tk_int)
TK_SCALAR(float, double)
TK_SCALAR(bool, bool)
TK_SCALAR(byte, uint8_t)
TK_SCALAR(i32, int32_t)

static void show_int(tk_str *o, const tk_int *v, bool q) {
    char b[24], *e = b + sizeof b, *p = e;
    uint64_t u = *v < 0 ? -(uint64_t)*v : (uint64_t)*v;
    do *--p = '0' + u % 10; while (u /= 10);
    if (*v < 0) *--p = '-';
    tk_append(o, p, e - p);
}
static void show_byte(tk_str *o, const uint8_t *v, bool q) { tk_int i = *v; show_int(o, &i, q); }
static void show_i32(tk_str *o, const int32_t *v, bool q) { tk_int i = *v; show_int(o, &i, q); }
static void show_bool(tk_str *o, const bool *v, bool q) {
    if (*v) tk_append(o, "true", 4); else tk_append(o, "false", 5);
}
static void show_float(tk_str *o, const double *v, bool q) {
    char b[40];
    int n = 0;
    if (isnan(*v)) { tk_append(o, "nan", 3); return; }
    for (int prec = 15; prec <= 17; prec++) {
        n = snprintf(b, sizeof b, "%.*g", prec, *v);
        if (strtod(b, NULL) == *v) break;
    }
    if (isfinite(*v) && !strpbrk(b, ".e")) { memcpy(b + n, ".0", 3); n += 2; }
    tk_append(o, b, n);
}

static tk_str tk_slice_str(const tk_str *s, tk_int a, tk_int b, int line) {
    tk_str r = {0};
    if (a < 0 || b < a || b > s->len) tk_trap(line, "slice is outside the text");
    tk_append(&r, s->p + a, b - a);
    return r;
}
static tk_str tk_repeat_str(const tk_str *s, tk_int n, int line) {
    tk_str r = {0};
    if (n < 0) tk_trap(line, "can't repeat a negative number of times");
    if (s->len) for (tk_int i = 0; i < n; i++) tk_append(&r, s->p, s->len);
    return r;
}
static tk_str tk_chr(uint8_t c) { tk_str r = {0}; tk_append(&r, (char *)&c, 1); return r; }

static tk_str tk_input(void) {
    tk_str r = {0};
    int c;
    fflush(stdout);
    while ((c = getchar()) != EOF && c != '\n') { char ch = c; tk_append(&r, &ch, 1); }
    return r;
}
static tk_str tk_read_file(const tk_str *path, int line) {
    tk_str r = {0}, name = {0};
    char buf[65536];
    size_t n;
    tk_append(&name, path->p, path->len);
    tk_append(&name, "", 1);
    FILE *f = strlen(name.p) == (size_t)path->len ? fopen(name.p, "rb") : NULL;
    if (!f) tk_trap(line, "can't open this file");
    while ((n = fread(buf, 1, sizeof buf, f)) > 0) tk_append(&r, buf, n);
    if (ferror(f)) tk_trap(line, "can't read this file");
    fclose(f);
    free(name.p);
    return r;
}
/* Whole text must be a number: no leading space, no trailing junk. */
static void tk_numtext(const tk_str *s, char out[64], int line, const char *msg) {
    if (s->len == 0 || s->len > 63 || s->p[0] == ' ' || (s->p[0] >= 9 && s->p[0] <= 13)) tk_trap(line, msg);
    memcpy(out, s->p, s->len);
    out[s->len] = 0;
}
static tk_int tk_parse_int(const tk_str *s, int line) {
    static const char msg[] = "this text isn't a whole number that fits in an int";
    char b[64], *end;
    tk_numtext(s, b, line, msg);
    errno = 0;
    tk_int v = strtol(b, &end, 10);
    if (errno || end != b + s->len) tk_trap(line, msg);
    return v;
}
static double tk_parse_float(const tk_str *s, int line) {
    static const char msg[] = "this text isn't a number";
    char b[64], *end;
    tk_numtext(s, b, line, msg);
    double v = strtod(b, &end);
    if (end != b + s->len) tk_trap(line, msg);
    return v;
}
static double tk_clock(void) {
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return t.tv_sec + t.tv_nsec / 1e9;
}

/* ---- lists ---- */
#define TK_LIST(N, T, E)                                                       \
    TK_INLINE void push_##N(N *l, T v) {                                       \
        if (TK_UNLIKELY(l->len == l->cap))                                     \
            l->p = tk_grow(l->p, l->len + 1, &l->cap, sizeof(T), true);        \
        l->p[l->len++] = v;                                                    \
    }                                                                          \
    static void reserve_##N(N *l, tk_len extra) {                              \
        if (extra > PTRDIFF_MAX - l->len) tk_nomem();                          \
        if (l->cap - l->len < extra)                                           \
            l->p = tk_grow(l->p, l->len + extra, &l->cap, sizeof(T), true);    \
    }                                                                          \
    TK_INLINE T pop_##N(N *l, int line) {                                      \
        if (TK_UNLIKELY(l->len == 0)) tk_trap(line, "pop from an empty list"); \
        return l->p[--l->len];                                                 \
    }                                                                          \
    static void clear_##N(N *l) {                                              \
        for (tk_len i = 0; i < l->len; i++) drop_##E(&l->p[i]);                \
        l->len = 0;                                                            \
    }                                                                          \
    static void drop_##N(N *l) { clear_##N(l); free(l->p); }                   \
    static void append_##N(N *l, const T *p, tk_len n) {                       \
        reserve_##N(l, n);                                                     \
        for (tk_len i = 0; i < n; i++) l->p[l->len + i] = copy_##E(&p[i]);     \
        l->len += n;                                                           \
    }                                                                          \
    static N copy_##N(const N *l) {                                            \
        N r = {0};                                                             \
        append_##N(&r, l->p, l->len);                                          \
        return r;                                                              \
    }                                                                          \
    static N slice_##N(const N *l, tk_int a, tk_int b, int line) {             \
        N r = {0};                                                             \
        if (a < 0 || b < a || b > l->len)                                      \
            tk_trap(line, "slice is outside the list");                        \
        append_##N(&r, l->p + a, b - a);                                       \
        return r;                                                              \
    }                                                                          \
    static N repeat_##N(const N *l, tk_int n, int line) {                      \
        N r = {0};                                                             \
        tk_len total;                                                          \
        if (n < 0) tk_trap(line, "can't repeat a negative number of times");   \
        if (__builtin_mul_overflow(l->len, n, &total)) tk_nomem();             \
        if (total == 0) return r;                                              \
        reserve_##N(&r, total);                                                \
        if (l->len == 1)                                                       \
            for (tk_len i = 0; i < total; i++) r.p[i] = copy_##E(&l->p[0]);    \
        else                                                                   \
            for (tk_len i = 0; i < total; i++)                                 \
                r.p[i] = copy_##E(&l->p[i % l->len]);                          \
        r.len = total;                                                         \
        return r;                                                              \
    }                                                                          \
    static bool eq_##N(const N *a, const N *b) {                               \
        if (a->len != b->len) return false;                                    \
        for (tk_len i = 0; i < a->len; i++)                                    \
            if (!eq_##E(&a->p[i], &b->p[i])) return false;                     \
        return true;                                                           \
    }                                                                          \
    static void show_##N(tk_str *o, const N *l, bool q) {                      \
        tk_append(o, "[", 1);                                                  \
        for (tk_len i = 0; i < l->len; i++) {                                  \
            if (i) tk_append(o, ", ", 2);                                      \
            show_##E(o, &l->p[i], true);                                       \
        }                                                                      \
        tk_append(o, "]", 1);                                                  \
    }
