/* The few libc declarations SQLite needs on wasm32-unknown-unknown, which has no C library.
 * The bodies are in crates/track-core/src/wasm.rs (memcpy, strlen and so on come from Rust's
 * compiler-builtins). Only for the browser demo; scripts/build-web.sh points clang here. */
#ifndef TRACK_WASM_LIBC_H
#define TRACK_WASM_LIBC_H
#include <stddef.h>
#include <stdint.h>
#include <stdarg.h>

typedef long off_t;
typedef long long time_t;
struct tm { int tm_sec, tm_min, tm_hour, tm_mday, tm_mon, tm_year, tm_wday, tm_yday, tm_isdst; };

void *malloc(size_t);
void free(void *);
void *realloc(void *, size_t);
void *memcpy(void *, const void *, size_t);
void *memmove(void *, const void *, size_t);
void *memset(void *, int, size_t);
int memcmp(const void *, const void *, size_t);
void *memchr(const void *, int, size_t);
size_t strlen(const char *);
int strcmp(const char *, const char *);
int strncmp(const char *, const char *, size_t);
char *strchr(const char *, int);
char *strrchr(const char *, int);
size_t strspn(const char *, const char *);
size_t strcspn(const char *, const char *);
int abs(int);
#define isnan(x) __builtin_isnan(x)
#define INFINITY __builtin_inff()
double fabs(double);
double log(double);
_Noreturn void abort(void);
#define assert(x) ((void)0)
#endif
