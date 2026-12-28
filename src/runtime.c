/* Tock v0.1 runtime. This file is embedded into every program Tock generates.
 *
 * Memory model: strings and lists are reference counted and freed when the
 * last reference goes away. There is no tracing garbage collector.
 * String literals are immortal (rc = TK_IMMORTAL) and never freed.
 */
#include <stdio.h>
#include <stdlib.h>
#include <stdint.h>
#include <stdbool.h>
#include <string.h>

#define TK_IMMORTAL ((int64_t)1 << 60)
#define TK_ELEM_PLAIN 0
#define TK_ELEM_STR 1
#define TK_ELEM_LIST 2

typedef struct TkStr {
    int64_t rc;
    int64_t len;
    int64_t cap;
    char *data;
} TkStr;

typedef struct TkList {
    int64_t rc;
    int64_t len;
    int64_t cap;
    int64_t elem_tag;
    void *data;
} TkList;

static int tk_argc = 0;
static char **tk_argv = NULL;

static void tk_die(const char *msg, int64_t line) {
    fflush(stdout);
    fprintf(stderr, "runtime error: %s (line %lld)\n", msg, (long long)line);
    exit(1);
}

static void tk_die_path(const char *msg, const char *path, int64_t line) {
    fflush(stdout);
    fprintf(stderr, "runtime error: %s: %s (line %lld)\n", msg, path, (long long)line);
    exit(1);
}

static void *tk_xmalloc(size_t n) {
    void *p = malloc(n ? n : 1);
    if (!p) tk_die("out of memory", 0);
    return p;
}

static void *tk_xrealloc(void *p, size_t n) {
    void *q = realloc(p, n ? n : 1);
    if (!q) tk_die("out of memory", 0);
    return q;
}

/* ---------------- strings ---------------- */

static TkStr *tk_str_alloc(int64_t len) {
    TkStr *s = (TkStr *)tk_xmalloc(sizeof(TkStr));
    s->rc = 1;
    s->len = len;
    s->cap = len + 1;
    s->data = (char *)tk_xmalloc((size_t)len + 1);
    s->data[len] = '\0';
    return s;
}

static TkStr *tk_str_new(const char *d, int64_t len) {
    TkStr *s = tk_str_alloc(len);
    if (len > 0) memcpy(s->data, d, (size_t)len);
    return s;
}

static TkStr *tk_str_retain(TkStr *s) {
    s->rc++;
    return s;
}

static int64_t tk_str_len(const TkStr *s) { return s->len; }

static void tk_str_release(TkStr *s) {
    if (--s->rc == 0) {
        free(s->data);
        free(s);
    }
}

/* Join two owned strings. If `a` is uniquely owned (rc == 1), grow it in place. */
static TkStr *tk_str_concat(TkStr *a, TkStr *b) {
    if (a->rc == 1) {
        int64_t need = a->len + b->len + 1;
        if (a->cap < need) {
            int64_t nc = a->cap * 2;
            if (nc < need) nc = need;
            if (nc < 16) nc = 16;
            a->data = (char *)tk_xrealloc(a->data, (size_t)nc);
            a->cap = nc;
        }
        memcpy(a->data + a->len, b->data, (size_t)b->len + 1);
        a->len += b->len;
        tk_str_release(b);
        return a;
    }
    TkStr *r = tk_str_alloc(a->len + b->len);
    memcpy(r->data, a->data, (size_t)a->len);
    memcpy(r->data + a->len, b->data, (size_t)b->len + 1);
    tk_str_release(a);
    tk_str_release(b);
    return r;
}

static TkStr *tk_int_to_str(int64_t v) {
    char buf[32];
    int n = snprintf(buf, sizeof buf, "%lld", (long long)v);
    return tk_str_new(buf, (int64_t)n);
}

static TkStr *tk_float_to_str(double v) {
    char buf[64];
    int n = snprintf(buf, sizeof buf, "%.15g", v);
    return tk_str_new(buf, (int64_t)n);
}

static TkStr *tk_bool_to_str(bool v) {
    if (v) return tk_str_new("true", 4);
    return tk_str_new("false", 5);
}

static bool tk_str_eq(const TkStr *a, const TkStr *b) {
    if (a->len != b->len) return false;
    if (a->len == 0) return true;
    return memcmp(a->data, b->data, (size_t)a->len) == 0;
}

static int tk_str_cmp(const TkStr *a, const TkStr *b) {
    int64_t n = a->len < b->len ? a->len : b->len;
    int c = n > 0 ? memcmp(a->data, b->data, (size_t)n) : 0;
    if (c != 0) return c;
    if (a->len < b->len) return -1;
    if (a->len > b->len) return 1;
    return 0;
}

static TkStr *tk_read_file(const TkStr *path, int64_t line) {
    FILE *f = fopen(path->data, "rb");
    if (!f) tk_die_path("cannot read file", path->data, line);
    size_t cap = 4096, len = 0;
    char *buf = (char *)tk_xmalloc(cap);
    for (;;) {
        if (len == cap) {
            cap *= 2;
            buf = (char *)tk_xrealloc(buf, cap);
        }
        size_t n = fread(buf + len, 1, cap - len, f);
        len += n;
        if (n == 0) break;
    }
    if (ferror(f)) {
        fclose(f);
        free(buf);
        tk_die_path("cannot read file", path->data, line);
    }
    fclose(f);
    TkStr *s = tk_str_new(buf, (int64_t)len);
    free(buf);
    return s;
}

static int64_t tk_write_file(const TkStr *path, const TkStr *content, int64_t line) {
    FILE *f = fopen(path->data, "wb");
    if (!f) tk_die_path("cannot write file", path->data, line);
    size_t n = content->len > 0 ? fwrite(content->data, 1, (size_t)content->len, f) : 0;
    if (n != (size_t)content->len) {
        fclose(f);
        tk_die_path("cannot write file", path->data, line);
    }
    if (fclose(f) != 0) tk_die_path("cannot write file", path->data, line);
    return (int64_t)content->len;
}

/* One-character strings for ASCII are cached, so scanning text is allocation free. */
static TkStr tk_char_cache[128];
static bool tk_char_cache_ready = false;

static void tk_char_cache_init(void) {
    for (int i = 0; i < 128; i++) {
        tk_char_cache[i].rc = TK_IMMORTAL;
        tk_char_cache[i].len = 1;
        tk_char_cache[i].cap = 0;
        char *d = (char *)tk_xmalloc(2);
        d[0] = (char)i;
        d[1] = '\0';
        tk_char_cache[i].data = d;
    }
    tk_char_cache_ready = true;
}

static TkStr *tk_str_char(const TkStr *s, int64_t i, int64_t line) {
    if (i < 0 || i >= s->len) tk_die("string index out of range", line);
    unsigned char c = (unsigned char)s->data[i];
    if (c < 128) {
        if (!tk_char_cache_ready) tk_char_cache_init();
        return &tk_char_cache[c];
    }
    return tk_str_new(s->data + i, 1);
}

/* ---------------- printing ---------------- */

static void tk_print_str(const TkStr *s) {
    if (s->len > 0) fwrite(s->data, 1, (size_t)s->len, stdout);
}
static void tk_print_int(int64_t v) { printf("%lld", (long long)v); }
static void tk_print_float(double v) { printf("%.15g", v); }
static void tk_print_bool(bool v) { fputs(v ? "true" : "false", stdout); }
static void tk_print_sep(void) { putchar(' '); }
static void tk_print_nl(void) { putchar('\n'); }

/* ---------------- integer helpers ---------------- */

static int64_t tk_div_int(int64_t a, int64_t b, int64_t line) {
    if (b == 0) tk_die("division by zero", line);
    if (a == INT64_MIN && b == -1) return INT64_MIN;
    return a / b;
}

static int64_t tk_mod_int(int64_t a, int64_t b, int64_t line) {
    if (b == 0) tk_die("modulo by zero", line);
    if (a == INT64_MIN && b == -1) return 0;
    return a % b;
}

/* ---------------- lists ---------------- */

static TkList *tk_list_new(int64_t len, int64_t elem_tag) {
    TkList *l = (TkList *)tk_xmalloc(sizeof(TkList));
    l->rc = 1;
    l->len = len;
    l->cap = len > 0 ? len : 4;
    l->elem_tag = elem_tag;
    l->data = tk_xmalloc((size_t)l->cap * 8);
    return l;
}

static TkList *tk_list_retain(TkList *l) {
    l->rc++;
    return l;
}

static int64_t tk_list_len(const TkList *l) { return l->len; }

static void tk_list_release(TkList *l) {
    if (--l->rc == 0) {
        if (l->elem_tag == TK_ELEM_STR) {
            TkStr **p = (TkStr **)l->data;
            for (int64_t i = 0; i < l->len; i++) tk_str_release(p[i]);
        } else if (l->elem_tag == TK_ELEM_LIST) {
            TkList **p = (TkList **)l->data;
            for (int64_t i = 0; i < l->len; i++) tk_list_release(p[i]);
        }
        free(l->data);
        free(l);
    }
}

static void tk_list_set_int(TkList *l, int64_t i, int64_t v) { ((int64_t *)l->data)[i] = v; }
static void tk_list_set_float(TkList *l, int64_t i, double v) { ((double *)l->data)[i] = v; }
static void tk_list_set_bool(TkList *l, int64_t i, bool v) { ((bool *)l->data)[i] = v; }
static void tk_list_set_ptr(TkList *l, int64_t i, void *v) { ((void **)l->data)[i] = v; }

static void tk_list_oob(int64_t line) { tk_die("list index out of range", line); }

static int64_t tk_list_get_int(const TkList *l, int64_t i, int64_t line) {
    if (i < 0 || i >= l->len) tk_list_oob(line);
    return ((const int64_t *)l->data)[i];
}
static double tk_list_get_float(const TkList *l, int64_t i, int64_t line) {
    if (i < 0 || i >= l->len) tk_list_oob(line);
    return ((const double *)l->data)[i];
}
static bool tk_list_get_bool(const TkList *l, int64_t i, int64_t line) {
    if (i < 0 || i >= l->len) tk_list_oob(line);
    return ((const bool *)l->data)[i];
}
static TkStr *tk_list_get_str(const TkList *l, int64_t i, int64_t line) {
    if (i < 0 || i >= l->len) tk_list_oob(line);
    TkStr *v = ((TkStr *const *)l->data)[i];
    tk_str_retain(v);
    return v;
}
static TkList *tk_list_get_list(const TkList *l, int64_t i, int64_t line) {
    if (i < 0 || i >= l->len) tk_list_oob(line);
    TkList *v = ((TkList *const *)l->data)[i];
    tk_list_retain(v);
    return v;
}

/* ---------------- command line arguments ---------------- */

static TkList *tk_args(void) {
    int64_t n = tk_argc > 1 ? (int64_t)(tk_argc - 1) : 0;
    TkList *l = tk_list_new(n, TK_ELEM_STR);
    TkStr **p = (TkStr **)l->data;
    for (int64_t i = 0; i < n; i++) {
        const char *a = tk_argv[i + 1];
        p[i] = tk_str_new(a, (int64_t)strlen(a));
    }
    return l;
}
