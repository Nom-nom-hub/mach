/* Mach v0.2 runtime. This file is embedded into every program Mach generates.
 *
 * Memory model: strings, lists, maps and json values are reference counted
 * and freed when the last reference goes away. There is no tracing garbage
 * collector. String literals are immortal (rc = TK_IMMORTAL) and never freed.
 */
#ifndef _WIN32
#define _POSIX_C_SOURCE 200809L
#endif
#include <stdio.h>
#include <stdlib.h>
#include <stdint.h>
#include <stdbool.h>
#include <string.h>
#include <errno.h>
#ifndef _WIN32
#include <sys/wait.h>
#endif
#if defined(__GNUC__) || defined(__clang__)
#pragma GCC diagnostic ignored "-Wunused-function"
#endif

#define TK_IMMORTAL ((int64_t)1 << 60)
#define TK_ELEM_PLAIN 0
#define TK_ELEM_STR 1
#define TK_ELEM_LIST 2
#define TK_ELEM_MAP 3
#define TK_ELEM_JSON 4

typedef struct TkMap TkMap;
typedef struct TkJson TkJson;
static void tk_map_release(TkMap *m);
static void tk_json_release(TkJson *j);
static TkMap *tk_map_retain(TkMap *m);
static TkJson *tk_json_retain(TkJson *j);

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
        } else if (l->elem_tag == TK_ELEM_MAP) {
            TkMap **p = (TkMap **)l->data;
            for (int64_t i = 0; i < l->len; i++) tk_map_release(p[i]);
        } else if (l->elem_tag == TK_ELEM_JSON) {
            TkJson **p = (TkJson **)l->data;
            for (int64_t i = 0; i < l->len; i++) tk_json_release(p[i]);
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
static TkMap *tk_list_get_map(const TkList *l, int64_t i, int64_t line) {
    if (i < 0 || i >= l->len) tk_list_oob(line);
    TkMap *v = ((TkMap *const *)l->data)[i];
    tk_map_retain(v);
    return v;
}
static TkJson *tk_list_get_json(const TkList *l, int64_t i, int64_t line) {
    if (i < 0 || i >= l->len) tk_list_oob(line);
    TkJson *v = ((TkJson *const *)l->data)[i];
    tk_json_retain(v);
    return v;
}

/* ---------------- list mutation ---------------- */

static void tk_list_grow(TkList *l) {
    if (l->len < l->cap) return;
    int64_t nc = l->cap * 2;
    if (nc < 4) nc = 4;
    l->data = tk_xrealloc(l->data, (size_t)nc * 8);
    l->cap = nc;
}

/* push takes ownership of the reference for pointer elements. */
static void tk_list_push_int(TkList *l, int64_t v) {
    tk_list_grow(l);
    ((int64_t *)l->data)[l->len++] = v;
}
static void tk_list_push_float(TkList *l, double v) {
    tk_list_grow(l);
    ((double *)l->data)[l->len++] = v;
}
static void tk_list_push_bool(TkList *l, bool v) {
    tk_list_grow(l);
    ((bool *)l->data)[l->len++] = v;
}
static void tk_list_push_ptr(TkList *l, void *v) {
    tk_list_grow(l);
    ((void **)l->data)[l->len++] = v;
}

static void tk_list_release_slot(TkList *l, void *v) {
    if (l->elem_tag == TK_ELEM_STR) tk_str_release((TkStr *)v);
    else if (l->elem_tag == TK_ELEM_LIST) tk_list_release((TkList *)v);
    else if (l->elem_tag == TK_ELEM_MAP) tk_map_release((TkMap *)v);
    else if (l->elem_tag == TK_ELEM_JSON) tk_json_release((TkJson *)v);
}

static void tk_list_set_at_int(TkList *l, int64_t i, int64_t v, int64_t line) {
    if (i < 0 || i >= l->len) tk_list_oob(line);
    ((int64_t *)l->data)[i] = v;
}
static void tk_list_set_at_float(TkList *l, int64_t i, double v, int64_t line) {
    if (i < 0 || i >= l->len) tk_list_oob(line);
    ((double *)l->data)[i] = v;
}
static void tk_list_set_at_bool(TkList *l, int64_t i, bool v, int64_t line) {
    if (i < 0 || i >= l->len) tk_list_oob(line);
    ((bool *)l->data)[i] = v;
}
static void tk_list_set_at_ptr(TkList *l, int64_t i, void *v, int64_t line) {
    if (i < 0 || i >= l->len) tk_list_oob(line);
    void **p = (void **)l->data;
    tk_list_release_slot(l, p[i]);
    p[i] = v;
}

/* ---------------- strings: split and join ---------------- */

static TkList *tk_str_split(const TkStr *s, TkStr *sep, int64_t line) {
    if (sep->len == 0) tk_die("split separator cannot be empty", line);
    TkList *l = tk_list_new(0, TK_ELEM_STR);
    int64_t start = 0;
    int64_t i = 0;
    while (i + sep->len <= s->len) {
        if (memcmp(s->data + i, sep->data, (size_t)sep->len) == 0) {
            tk_list_push_ptr(l, tk_str_new(s->data + start, i - start));
            i += sep->len;
            start = i;
        } else {
            i++;
        }
    }
    tk_list_push_ptr(l, tk_str_new(s->data + start, s->len - start));
    return l;
}

static TkStr *tk_str_join(const TkList *l, TkStr *sep) {
    TkStr *out = tk_str_new("", 0);
    for (int64_t i = 0; i < l->len; i++) {
        if (i > 0) out = tk_str_concat(out, tk_str_retain(sep));
        out = tk_str_concat(out, tk_str_retain(((TkStr *const *)l->data)[i]));
    }
    return out;
}

/* ---------------- maps (str keys, one value type) ---------------- */

struct TkMap {
    int64_t rc;
    int64_t len;
    int64_t cap;
    int64_t elem_tag;
    TkStr **keys;
    void *vals;
};

static uint64_t tk_hash_str(const TkStr *s) {
    uint64_t h = 1469598103934665603ULL;
    for (int64_t i = 0; i < s->len; i++) {
        h ^= (unsigned char)s->data[i];
        h *= 1099511628211ULL;
    }
    return h;
}

static TkMap *tk_map_new(int64_t elem_tag) {
    TkMap *m = (TkMap *)tk_xmalloc(sizeof(TkMap));
    m->rc = 1;
    m->len = 0;
    m->cap = 8;
    m->elem_tag = elem_tag;
    m->keys = (TkStr **)calloc((size_t)m->cap, sizeof(TkStr *));
    if (!m->keys) tk_die("out of memory", 0);
    m->vals = tk_xmalloc((size_t)m->cap * 8);
    return m;
}

static TkMap *tk_map_retain(TkMap *m) {
    m->rc++;
    return m;
}

static int64_t tk_map_len(const TkMap *m) { return m->len; }

static void tk_map_release(TkMap *m) {
    if (--m->rc == 0) {
        for (int64_t i = 0; i < m->cap; i++) {
            if (m->keys[i] == NULL) continue;
            tk_str_release(m->keys[i]);
            if (m->elem_tag != TK_ELEM_PLAIN) {
                void *v = ((void **)m->vals)[i];
                if (m->elem_tag == TK_ELEM_STR) tk_str_release((TkStr *)v);
                else if (m->elem_tag == TK_ELEM_LIST) tk_list_release((TkList *)v);
                else if (m->elem_tag == TK_ELEM_MAP) tk_map_release((TkMap *)v);
                else if (m->elem_tag == TK_ELEM_JSON) tk_json_release((TkJson *)v);
            }
        }
        free(m->keys);
        free(m->vals);
        free(m);
    }
}

static int64_t tk_map_slot(const TkMap *m, const TkStr *key) {
    uint64_t mask = (uint64_t)m->cap - 1;
    uint64_t i = tk_hash_str(key) & mask;
    while (m->keys[i] != NULL) {
        if (tk_str_eq(m->keys[i], key)) return (int64_t)i;
        i = (i + 1) & mask;
    }
    return -1;
}

static void tk_map_grow(TkMap *m) {
    int64_t old_cap = m->cap;
    TkStr **old_keys = m->keys;
    void *old_vals = m->vals;
    m->cap = old_cap * 2;
    m->keys = (TkStr **)calloc((size_t)m->cap, sizeof(TkStr *));
    if (!m->keys) tk_die("out of memory", 0);
    m->vals = tk_xmalloc((size_t)m->cap * 8);
    uint64_t mask = (uint64_t)m->cap - 1;
    for (int64_t s = 0; s < old_cap; s++) {
        if (old_keys[s] == NULL) continue;
        uint64_t i = tk_hash_str(old_keys[s]) & mask;
        while (m->keys[i] != NULL) i = (i + 1) & mask;
        m->keys[i] = old_keys[s];
        memcpy((char *)m->vals + i * 8, (char *)old_vals + s * 8, 8);
    }
    free(old_keys);
    free(old_vals);
}

/* Find the slot for `key`, growing the table if the key is new. */
static int64_t tk_map_slot_for_set(TkMap *m, const TkStr *key, bool *created) {
    int64_t found = tk_map_slot(m, key);
    if (found >= 0) {
        *created = false;
        return found;
    }
    if ((m->len + 1) * 10 > m->cap * 7) tk_map_grow(m);
    uint64_t mask = (uint64_t)m->cap - 1;
    uint64_t i = tk_hash_str(key) & mask;
    while (m->keys[i] != NULL) i = (i + 1) & mask;
    m->keys[i] = tk_str_retain((TkStr *)key);
    m->len++;
    *created = true;
    return (int64_t)i;
}

/* The ptr setter takes ownership of the reference in `v`. */
static void tk_map_set_int(TkMap *m, const TkStr *key, int64_t v) {
    bool created;
    int64_t s = tk_map_slot_for_set(m, key, &created);
    (void)created;
    ((int64_t *)m->vals)[s] = v;
}
static void tk_map_set_float(TkMap *m, const TkStr *key, double v) {
    bool created;
    int64_t s = tk_map_slot_for_set(m, key, &created);
    (void)created;
    ((double *)m->vals)[s] = v;
}
static void tk_map_set_bool(TkMap *m, const TkStr *key, bool v) {
    bool created;
    int64_t s = tk_map_slot_for_set(m, key, &created);
    (void)created;
    ((bool *)m->vals)[s] = v;
}
static void tk_map_set_ptr(TkMap *m, const TkStr *key, void *v) {
    bool created;
    int64_t s = tk_map_slot_for_set(m, key, &created);
    void **p = (void **)m->vals;
    if (!created) {
        if (m->elem_tag == TK_ELEM_STR) tk_str_release((TkStr *)p[s]);
        else if (m->elem_tag == TK_ELEM_LIST) tk_list_release((TkList *)p[s]);
        else if (m->elem_tag == TK_ELEM_MAP) tk_map_release((TkMap *)p[s]);
        else if (m->elem_tag == TK_ELEM_JSON) tk_json_release((TkJson *)p[s]);
    }
    p[s] = v;
}

static int64_t tk_map_missing(const TkStr *key, int64_t line) {
    tk_die_path("key not found", key->data, line);
    return 0;
}

static int64_t tk_map_get_int(const TkMap *m, const TkStr *key, int64_t line) {
    int64_t s = tk_map_slot(m, key);
    if (s < 0) return tk_map_missing(key, line);
    return ((const int64_t *)m->vals)[s];
}
static double tk_map_get_float(const TkMap *m, const TkStr *key, int64_t line) {
    int64_t s = tk_map_slot(m, key);
    if (s < 0) return (double)tk_map_missing(key, line);
    return ((const double *)m->vals)[s];
}
static bool tk_map_get_bool(const TkMap *m, const TkStr *key, int64_t line) {
    int64_t s = tk_map_slot(m, key);
    if (s < 0) return tk_map_missing(key, line) != 0;
    return ((const bool *)m->vals)[s];
}
static void *tk_map_get_ptr(const TkMap *m, const TkStr *key, int64_t line) {
    int64_t s = tk_map_slot(m, key);
    if (s < 0) return (void *)(intptr_t)tk_map_missing(key, line);
    return ((void *const *)m->vals)[s];
}
static TkStr *tk_map_get_str(const TkMap *m, const TkStr *key, int64_t line) {
    return tk_str_retain((TkStr *)tk_map_get_ptr(m, key, line));
}
static TkList *tk_map_get_list(const TkMap *m, const TkStr *key, int64_t line) {
    return tk_list_retain((TkList *)tk_map_get_ptr(m, key, line));
}
static TkMap *tk_map_get_map(const TkMap *m, const TkStr *key, int64_t line) {
    return tk_map_retain((TkMap *)tk_map_get_ptr(m, key, line));
}
static TkJson *tk_map_get_json(const TkMap *m, const TkStr *key, int64_t line) {
    return tk_json_retain((TkJson *)tk_map_get_ptr(m, key, line));
}

static bool tk_map_has(const TkMap *m, const TkStr *key) {
    return tk_map_slot(m, key) >= 0;
}

static TkList *tk_map_keys(const TkMap *m) {
    TkList *l = tk_list_new(0, TK_ELEM_STR);
    for (int64_t i = 0; i < m->cap; i++) {
        if (m->keys[i] != NULL) tk_list_push_ptr(l, tk_str_retain(m->keys[i]));
    }
    return l;
}

static TkList *tk_map_values(const TkMap *m) {
    TkList *l = tk_list_new(0, m->elem_tag);
    for (int64_t i = 0; i < m->cap; i++) {
        if (m->keys[i] == NULL) continue;
        if (m->elem_tag == TK_ELEM_PLAIN) {
            int64_t bits;
            memcpy(&bits, (const char *)m->vals + i * 8, 8);
            tk_list_push_int(l, bits);
        } else {
            void *v = ((void *const *)m->vals)[i];
            if (m->elem_tag == TK_ELEM_STR) v = tk_str_retain((TkStr *)v);
            else if (m->elem_tag == TK_ELEM_LIST) v = tk_list_retain((TkList *)v);
            else if (m->elem_tag == TK_ELEM_MAP) v = tk_map_retain((TkMap *)v);
            else if (m->elem_tag == TK_ELEM_JSON) v = tk_json_retain((TkJson *)v);
            tk_list_push_ptr(l, v);
        }
    }
    return l;
}

/* ---------------- json values ---------------- */

enum {
    TK_JSON_NULL = 0,
    TK_JSON_BOOL,
    TK_JSON_INT,
    TK_JSON_FLOAT,
    TK_JSON_STR,
    TK_JSON_ARR,
    TK_JSON_OBJ
};

struct TkJson {
    int64_t rc;
    int64_t tag;
    bool b;
    int64_t i;
    double f;
    TkStr *s;
    TkList *arr;
    TkMap *obj;
};

enum {
    TK_TD_INT = 0,
    TK_TD_FLOAT,
    TK_TD_BOOL,
    TK_TD_STR,
    TK_TD_JSON,
    TK_TD_LIST,
    TK_TD_MAP
};

typedef struct TkTypeDesc {
    int kind;
    const struct TkTypeDesc *inner;
} TkTypeDesc;

static TkJson *tk_json_alloc(int64_t tag) {
    TkJson *j = (TkJson *)tk_xmalloc(sizeof(TkJson));
    j->rc = 1;
    j->tag = tag;
    j->b = false;
    j->i = 0;
    j->f = 0;
    j->s = NULL;
    j->arr = NULL;
    j->obj = NULL;
    return j;
}
static TkJson *tk_json_new_null(void) { return tk_json_alloc(TK_JSON_NULL); }
static TkJson *tk_json_new_bool(bool v) {
    TkJson *j = tk_json_alloc(TK_JSON_BOOL);
    j->b = v;
    return j;
}
static TkJson *tk_json_new_int(int64_t v) {
    TkJson *j = tk_json_alloc(TK_JSON_INT);
    j->i = v;
    return j;
}
static TkJson *tk_json_new_float(double v) {
    TkJson *j = tk_json_alloc(TK_JSON_FLOAT);
    j->f = v;
    return j;
}
static TkJson *tk_json_new_str(TkStr *s) {
    TkJson *j = tk_json_alloc(TK_JSON_STR);
    j->s = tk_str_retain(s);
    return j;
}
/* Takes ownership of the string reference. */
static TkJson *tk_json_new_str_owned(TkStr *s) {
    TkJson *j = tk_json_alloc(TK_JSON_STR);
    j->s = s;
    return j;
}
static TkJson *tk_json_new_arr(TkList *arr) {
    TkJson *j = tk_json_alloc(TK_JSON_ARR);
    j->arr = arr;
    return j;
}
static TkJson *tk_json_new_obj(TkMap *obj) {
    TkJson *j = tk_json_alloc(TK_JSON_OBJ);
    j->obj = obj;
    return j;
}
static TkJson *tk_json_retain(TkJson *j) {
    j->rc++;
    return j;
}
static void tk_json_release(TkJson *j) {
    if (--j->rc == 0) {
        if (j->tag == TK_JSON_STR) tk_str_release(j->s);
        else if (j->tag == TK_JSON_ARR) tk_list_release(j->arr);
        else if (j->tag == TK_JSON_OBJ) tk_map_release(j->obj);
        free(j);
    }
}

static const char *tk_json_type_name(int64_t tag) {
    switch (tag) {
        case TK_JSON_NULL: return "null";
        case TK_JSON_BOOL: return "bool";
        case TK_JSON_INT: return "number";
        case TK_JSON_FLOAT: return "number";
        case TK_JSON_STR: return "string";
        case TK_JSON_ARR: return "array";
        case TK_JSON_OBJ: return "object";
        default: return "unknown";
    }
}

static void tk_json_die(const TkJson *j, const char *want, int64_t line) {
    char buf[160];
    snprintf(buf, sizeof buf, "expected a json %s, found %s", want, tk_json_type_name(j->tag));
    tk_die(buf, line);
}

/* ---- Mach values to json (used when a value is assigned to json) ---- */

static TkJson *tk_json_enc_list(TkList *l, const TkTypeDesc *d);
static TkJson *tk_json_enc_map(TkMap *m, const TkTypeDesc *d);

static TkJson *tk_json_enc_elem(const TkTypeDesc *d, const void *vals, int64_t i) {
    switch (d->kind) {
        case TK_TD_INT: return tk_json_new_int(((const int64_t *)vals)[i]);
        case TK_TD_FLOAT: return tk_json_new_float(((const double *)vals)[i]);
        case TK_TD_BOOL: return tk_json_new_bool(((const bool *)vals)[i]);
        case TK_TD_STR: return tk_json_new_str(((TkStr *const *)vals)[i]);
        case TK_TD_JSON: return tk_json_retain(((TkJson *const *)vals)[i]);
        case TK_TD_LIST: return tk_json_enc_list(((TkList *const *)vals)[i], d);
        case TK_TD_MAP: return tk_json_enc_map(((TkMap *const *)vals)[i], d);
        default: return tk_json_new_null();
    }
}

static TkJson *tk_json_enc_int(int64_t v) { return tk_json_new_int(v); }
static TkJson *tk_json_enc_float(double v) { return tk_json_new_float(v); }
static TkJson *tk_json_enc_bool(bool v) { return tk_json_new_bool(v); }
static TkJson *tk_json_enc_str(TkStr *s) { return tk_json_new_str(s); }

static TkJson *tk_json_enc_list(TkList *l, const TkTypeDesc *d) {
    TkList *arr = tk_list_new(l->len, TK_ELEM_JSON);
    for (int64_t i = 0; i < l->len; i++) {
        tk_list_set_ptr(arr, i, tk_json_enc_elem(d->inner, l->data, i));
    }
    return tk_json_new_arr(arr);
}

static TkJson *tk_json_enc_map(TkMap *m, const TkTypeDesc *d) {
    TkMap *o = tk_map_new(TK_ELEM_JSON);
    for (int64_t i = 0; i < m->cap; i++) {
        if (m->keys[i] == NULL) continue;
        tk_map_set_ptr(o, m->keys[i], tk_json_enc_elem(d->inner, m->vals, i));
    }
    return tk_json_new_obj(o);
}

/* ---- json to Mach values (used when a json value is assigned to a type) ---- */

static TkList *tk_json_dec_list(TkJson *j, int64_t line, const TkTypeDesc *d);
static TkMap *tk_json_dec_map(TkJson *j, int64_t line, const TkTypeDesc *d);

static int64_t tk_json_dec_int(TkJson *j, int64_t line) {
    if (j->tag != TK_JSON_INT) tk_json_die(j, "integer", line);
    return j->i;
}
static double tk_json_dec_float(TkJson *j, int64_t line) {
    if (j->tag == TK_JSON_INT) return (double)j->i;
    if (j->tag == TK_JSON_FLOAT) return j->f;
    tk_json_die(j, "number", line);
    return 0;
}
static bool tk_json_dec_bool(TkJson *j, int64_t line) {
    if (j->tag != TK_JSON_BOOL) tk_json_die(j, "bool", line);
    return j->b;
}
static TkStr *tk_json_dec_str(TkJson *j, int64_t line) {
    if (j->tag != TK_JSON_STR) tk_json_die(j, "string", line);
    return tk_str_retain(j->s);
}

static int64_t tk_desc_elem_tag(int kind) {
    switch (kind) {
        case TK_TD_STR: return TK_ELEM_STR;
        case TK_TD_JSON: return TK_ELEM_JSON;
        case TK_TD_LIST: return TK_ELEM_LIST;
        case TK_TD_MAP: return TK_ELEM_MAP;
        default: return TK_ELEM_PLAIN;
    }
}

static TkList *tk_json_dec_list(TkJson *j, int64_t line, const TkTypeDesc *d) {
    if (j->tag != TK_JSON_ARR) tk_json_die(j, "array", line);
    if (d->kind != TK_TD_LIST || d->inner == NULL) {
        tk_die("internal error: bad list type descriptor", line);
    }
    const TkTypeDesc *ed = d->inner;
    TkJson **src = (TkJson **)j->arr->data;
    int64_t n = j->arr->len;
    TkList *out = tk_list_new(n, tk_desc_elem_tag(ed->kind));
    for (int64_t i = 0; i < n; i++) {
        TkJson *e = src[i];
        switch (ed->kind) {
            case TK_TD_INT: tk_list_set_int(out, i, tk_json_dec_int(e, line)); break;
            case TK_TD_FLOAT: tk_list_set_float(out, i, tk_json_dec_float(e, line)); break;
            case TK_TD_BOOL: tk_list_set_bool(out, i, tk_json_dec_bool(e, line)); break;
            case TK_TD_STR: tk_list_set_ptr(out, i, tk_json_dec_str(e, line)); break;
            case TK_TD_JSON: tk_list_set_ptr(out, i, tk_json_retain(e)); break;
            case TK_TD_LIST: tk_list_set_ptr(out, i, tk_json_dec_list(e, line, ed)); break;
            case TK_TD_MAP: tk_list_set_ptr(out, i, tk_json_dec_map(e, line, ed)); break;
            default: break;
        }
    }
    return out;
}

static TkMap *tk_json_dec_map(TkJson *j, int64_t line, const TkTypeDesc *d) {
    if (j->tag != TK_JSON_OBJ) tk_json_die(j, "object", line);
    if (d->kind != TK_TD_MAP || d->inner == NULL) {
        tk_die("internal error: bad map type descriptor", line);
    }
    const TkTypeDesc *vd = d->inner;
    TkMap *src = j->obj;
    TkMap *out = tk_map_new(tk_desc_elem_tag(vd->kind));
    for (int64_t i = 0; i < src->cap; i++) {
        if (src->keys[i] == NULL) continue;
        TkJson *e = ((TkJson **)src->vals)[i];
        switch (vd->kind) {
            case TK_TD_INT: tk_map_set_int(out, src->keys[i], tk_json_dec_int(e, line)); break;
            case TK_TD_FLOAT: tk_map_set_float(out, src->keys[i], tk_json_dec_float(e, line)); break;
            case TK_TD_BOOL: tk_map_set_bool(out, src->keys[i], tk_json_dec_bool(e, line)); break;
            case TK_TD_STR: tk_map_set_ptr(out, src->keys[i], tk_json_dec_str(e, line)); break;
            case TK_TD_JSON: tk_map_set_ptr(out, src->keys[i], tk_json_retain(e)); break;
            case TK_TD_LIST: tk_map_set_ptr(out, src->keys[i], tk_json_dec_list(e, line, vd)); break;
            case TK_TD_MAP: tk_map_set_ptr(out, src->keys[i], tk_json_dec_map(e, line, vd)); break;
            default: break;
        }
    }
    return out;
}

/* ---------------- json parser ---------------- */

typedef struct {
    const char *s;
    int64_t len;
    int64_t i;
    int64_t line;
} TkJsonParser;

static void tk_json_parse_die(TkJsonParser *p, const char *why) {
    char buf[160];
    snprintf(buf, sizeof buf, "invalid json: %s", why);
    tk_die(buf, p->line);
}

static void tk_jp_ws(TkJsonParser *p) {
    while (p->i < p->len) {
        char c = p->s[p->i];
        if (c == ' ' || c == '\t' || c == '\n' || c == '\r') p->i++;
        else break;
    }
}

static int tk_hex_val(char c) {
    if (c >= '0' && c <= '9') return c - '0';
    if (c >= 'a' && c <= 'f') return c - 'a' + 10;
    if (c >= 'A' && c <= 'F') return c - 'A' + 10;
    return -1;
}

static void tk_buf_push(char **buf, size_t *len, size_t *cap, char c) {
    if (*len == *cap) {
        *cap = *cap ? *cap * 2 : 32;
        *buf = (char *)tk_xrealloc(*buf, *cap);
    }
    (*buf)[(*len)++] = c;
}

static void tk_utf8_push(char **buf, size_t *len, size_t *cap, unsigned cp) {
    if (cp < 0x80) {
        tk_buf_push(buf, len, cap, (char)cp);
    } else if (cp < 0x800) {
        tk_buf_push(buf, len, cap, (char)(0xC0 | (cp >> 6)));
        tk_buf_push(buf, len, cap, (char)(0x80 | (cp & 0x3F)));
    } else if (cp < 0x10000) {
        tk_buf_push(buf, len, cap, (char)(0xE0 | (cp >> 12)));
        tk_buf_push(buf, len, cap, (char)(0x80 | ((cp >> 6) & 0x3F)));
        tk_buf_push(buf, len, cap, (char)(0x80 | (cp & 0x3F)));
    } else {
        tk_buf_push(buf, len, cap, (char)(0xF0 | (cp >> 18)));
        tk_buf_push(buf, len, cap, (char)(0x80 | ((cp >> 12) & 0x3F)));
        tk_buf_push(buf, len, cap, (char)(0x80 | ((cp >> 6) & 0x3F)));
        tk_buf_push(buf, len, cap, (char)(0x80 | (cp & 0x3F)));
    }
}

static int tk_jp_hex4(TkJsonParser *p) {
    if (p->i + 4 > p->len) tk_json_parse_die(p, "short \\u escape");
    int v = 0;
    for (int k = 0; k < 4; k++) {
        int h = tk_hex_val(p->s[p->i + k]);
        if (h < 0) tk_json_parse_die(p, "bad \\u escape");
        v = v * 16 + h;
    }
    p->i += 4;
    return v;
}

/* Parse a string, starting at its opening quote. Returns an owned string. */
static TkStr *tk_jp_string(TkJsonParser *p) {
    if (p->i >= p->len || p->s[p->i] != '"') tk_json_parse_die(p, "expected a string");
    p->i++;
    char *buf = NULL;
    size_t len = 0, cap = 0;
    for (;;) {
        if (p->i >= p->len) tk_json_parse_die(p, "unterminated string");
        unsigned char c = (unsigned char)p->s[p->i++];
        if (c == '"') break;
        if (c < 0x20) tk_json_parse_die(p, "control character in string");
        if (c != '\\') {
            tk_buf_push(&buf, &len, &cap, (char)c);
            continue;
        }
        if (p->i >= p->len) tk_json_parse_die(p, "unterminated string");
        char e = p->s[p->i++];
        switch (e) {
            case '"': tk_buf_push(&buf, &len, &cap, '"'); break;
            case '\\': tk_buf_push(&buf, &len, &cap, '\\'); break;
            case '/': tk_buf_push(&buf, &len, &cap, '/'); break;
            case 'b': tk_buf_push(&buf, &len, &cap, '\b'); break;
            case 'f': tk_buf_push(&buf, &len, &cap, '\f'); break;
            case 'n': tk_buf_push(&buf, &len, &cap, '\n'); break;
            case 'r': tk_buf_push(&buf, &len, &cap, '\r'); break;
            case 't': tk_buf_push(&buf, &len, &cap, '\t'); break;
            case 'u': {
                unsigned cp = (unsigned)tk_jp_hex4(p);
                if (cp >= 0xD800 && cp <= 0xDBFF) {
                    if (p->i + 2 <= p->len && p->s[p->i] == '\\' && p->s[p->i + 1] == 'u') {
                        p->i += 2;
                        unsigned lo = (unsigned)tk_jp_hex4(p);
                        if (lo >= 0xDC00 && lo <= 0xDFFF) {
                            cp = 0x10000 + ((cp - 0xD800) << 10) + (lo - 0xDC00);
                        } else {
                            tk_json_parse_die(p, "bad surrogate pair");
                        }
                    } else {
                        tk_json_parse_die(p, "bad surrogate pair");
                    }
                } else if (cp >= 0xDC00 && cp <= 0xDFFF) {
                    tk_json_parse_die(p, "bad surrogate pair");
                }
                tk_utf8_push(&buf, &len, &cap, cp);
                break;
            }
            default: tk_json_parse_die(p, "unknown string escape");
        }
    }
    TkStr *s = tk_str_new(buf ? buf : "", (int64_t)len);
    free(buf);
    return s;
}

static int tk_jp_match(TkJsonParser *p, const char *lit) {
    int64_t n = (int64_t)strlen(lit);
    if (p->i + n <= p->len && memcmp(p->s + p->i, lit, (size_t)n) == 0) {
        p->i += n;
        return 1;
    }
    return 0;
}

static TkJson *tk_jp_number(TkJsonParser *p) {
    int64_t start = p->i;
    if (p->i < p->len && p->s[p->i] == '-') p->i++;
    int64_t ds = p->i;
    while (p->i < p->len && p->s[p->i] >= '0' && p->s[p->i] <= '9') p->i++;
    if (p->i == ds) tk_json_parse_die(p, "bad number");
    if (p->i - ds > 1 && p->s[ds] == '0') tk_json_parse_die(p, "leading zero in number");
    int is_float = 0;
    if (p->i < p->len && p->s[p->i] == '.') {
        p->i++;
        int64_t fs = p->i;
        while (p->i < p->len && p->s[p->i] >= '0' && p->s[p->i] <= '9') p->i++;
        if (p->i == fs) tk_json_parse_die(p, "bad number");
        is_float = 1;
    }
    if (p->i < p->len && (p->s[p->i] == 'e' || p->s[p->i] == 'E')) {
        p->i++;
        if (p->i < p->len && (p->s[p->i] == '+' || p->s[p->i] == '-')) p->i++;
        int64_t es = p->i;
        while (p->i < p->len && p->s[p->i] >= '0' && p->s[p->i] <= '9') p->i++;
        if (p->i == es) tk_json_parse_die(p, "bad number");
        is_float = 1;
    }
    int64_t n = p->i - start;
    if (n > 63) tk_json_parse_die(p, "number is too long");
    char buf[64];
    memcpy(buf, p->s + start, (size_t)n);
    buf[n] = '\0';
    if (!is_float) {
        errno = 0;
        char *end = NULL;
        long long v = strtoll(buf, &end, 10);
        if (errno == 0 && end && *end == '\0') return tk_json_new_int((int64_t)v);
    }
    errno = 0;
    char *end2 = NULL;
    double d = strtod(buf, &end2);
    if (errno != 0 || !end2 || *end2 != '\0') tk_json_parse_die(p, "number out of range");
    return tk_json_new_float(d);
}

static TkJson *tk_jp_value(TkJsonParser *p, int depth) {
    if (depth > 256) tk_json_parse_die(p, "nested too deeply");
    tk_jp_ws(p);
    if (p->i >= p->len) tk_json_parse_die(p, "unexpected end of input");
    char c = p->s[p->i];
    if (c == '{') {
        p->i++;
        TkMap *obj = tk_map_new(TK_ELEM_JSON);
        tk_jp_ws(p);
        if (p->i < p->len && p->s[p->i] == '}') {
            p->i++;
            return tk_json_new_obj(obj);
        }
        for (;;) {
            tk_jp_ws(p);
            if (p->i >= p->len || p->s[p->i] != '"') {
                tk_map_release(obj);
                tk_json_parse_die(p, "expected a string key");
                return NULL;
            }
            TkStr *key = tk_jp_string(p);
            tk_jp_ws(p);
            if (p->i >= p->len || p->s[p->i] != ':') {
                tk_str_release(key);
                tk_map_release(obj);
                tk_json_parse_die(p, "expected `:` after object key");
                return NULL;
            }
            p->i++;
            TkJson *val = tk_jp_value(p, depth + 1);
            tk_map_set_ptr(obj, key, val);
            tk_str_release(key);
            tk_jp_ws(p);
            if (p->i < p->len && p->s[p->i] == ',') {
                p->i++;
                continue;
            }
            if (p->i < p->len && p->s[p->i] == '}') {
                p->i++;
                break;
            }
            tk_map_release(obj);
            tk_json_parse_die(p, "expected `,` or `}` in object");
            return NULL;
        }
        return tk_json_new_obj(obj);
    }
    if (c == '[') {
        p->i++;
        TkList *arr = tk_list_new(0, TK_ELEM_JSON);
        tk_jp_ws(p);
        if (p->i < p->len && p->s[p->i] == ']') {
            p->i++;
            return tk_json_new_arr(arr);
        }
        for (;;) {
            TkJson *val = tk_jp_value(p, depth + 1);
            tk_list_push_ptr(arr, val);
            tk_jp_ws(p);
            if (p->i < p->len && p->s[p->i] == ',') {
                p->i++;
                continue;
            }
            if (p->i < p->len && p->s[p->i] == ']') {
                p->i++;
                break;
            }
            tk_list_release(arr);
            tk_json_parse_die(p, "expected `,` or `]` in array");
            return NULL;
        }
        return tk_json_new_arr(arr);
    }
    if (c == '"') return tk_json_new_str_owned(tk_jp_string(p));
    if (tk_jp_match(p, "true")) return tk_json_new_bool(true);
    if (tk_jp_match(p, "false")) return tk_json_new_bool(false);
    if (tk_jp_match(p, "null")) return tk_json_new_null();
    if (c == '-' || (c >= '0' && c <= '9')) return tk_jp_number(p);
    tk_json_parse_die(p, "unexpected character");
    return NULL;
}

static TkJson *tk_json_parse(const TkStr *text, int64_t line) {
    TkJsonParser p;
    p.s = text->data;
    p.len = text->len;
    p.i = 0;
    p.line = line;
    TkJson *j = tk_jp_value(&p, 0);
    tk_jp_ws(&p);
    if (p.i != p.len) {
        tk_json_release(j);
        tk_json_parse_die(&p, "trailing characters after value");
    }
    return j;
}

/* ---------------- json writer ---------------- */

static void tk_jw_add(TkStr **out, const char *s, int64_t n) {
    *out = tk_str_concat(*out, tk_str_new(s, n));
}

static void tk_jw_c(TkStr **out, char c) { tk_jw_add(out, &c, 1); }

static void tk_jw_string(TkStr **out, const TkStr *s) {
    tk_jw_c(out, '"');
    for (int64_t i = 0; i < s->len; i++) {
        unsigned char c = (unsigned char)s->data[i];
        switch (c) {
            case '"': tk_jw_add(out, "\\\"", 2); break;
            case '\\': tk_jw_add(out, "\\\\", 2); break;
            case '\b': tk_jw_add(out, "\\b", 2); break;
            case '\f': tk_jw_add(out, "\\f", 2); break;
            case '\n': tk_jw_add(out, "\\n", 2); break;
            case '\r': tk_jw_add(out, "\\r", 2); break;
            case '\t': tk_jw_add(out, "\\t", 2); break;
            default:
                if (c < 0x20) {
                    char buf[7];
                    snprintf(buf, sizeof buf, "\\u%04x", (unsigned)c);
                    tk_jw_add(out, buf, 6);
                } else {
                    tk_jw_c(out, (char)c);
                }
        }
    }
    tk_jw_c(out, '"');
}

static void tk_jw_value(TkStr **out, const TkJson *j) {
    char buf[64];
    switch (j->tag) {
        case TK_JSON_NULL: tk_jw_add(out, "null", 4); break;
        case TK_JSON_BOOL: tk_jw_add(out, j->b ? "true" : "false", j->b ? 4 : 5); break;
        case TK_JSON_INT: {
            int n = snprintf(buf, sizeof buf, "%lld", (long long)j->i);
            tk_jw_add(out, buf, n);
            break;
        }
        case TK_JSON_FLOAT: {
            if (!(j->f >= -1.7976931348623157e308 && j->f <= 1.7976931348623157e308)) {
                tk_die("cannot write an infinite or nan float as json", 0);
            }
            int n = snprintf(buf, sizeof buf, "%.15g", j->f);
            tk_jw_add(out, buf, n);
            break;
        }
        case TK_JSON_STR: tk_jw_string(out, j->s); break;
        case TK_JSON_ARR: {
            tk_jw_c(out, '[');
            TkJson **p = (TkJson **)j->arr->data;
            for (int64_t i = 0; i < j->arr->len; i++) {
                if (i > 0) tk_jw_c(out, ',');
                tk_jw_value(out, p[i]);
            }
            tk_jw_c(out, ']');
            break;
        }
        case TK_JSON_OBJ: {
            tk_jw_c(out, '{');
            int first = 1;
            for (int64_t i = 0; i < j->obj->cap; i++) {
                if (j->obj->keys[i] == NULL) continue;
                if (!first) tk_jw_c(out, ',');
                first = 0;
                tk_jw_string(out, j->obj->keys[i]);
                tk_jw_c(out, ':');
                tk_jw_value(out, ((TkJson **)j->obj->vals)[i]);
            }
            tk_jw_c(out, '}');
            break;
        }
        default: break;
    }
}

static TkStr *tk_json_write(const TkJson *j) {
    TkStr *out = tk_str_new("", 0);
    tk_jw_value(&out, j);
    return out;
}

static void tk_print_json(const TkJson *j) {
    TkStr *s = tk_json_write(j);
    tk_print_str(s);
    tk_str_release(s);
}

/* ---------------- json operations ---------------- */

static TkJson *tk_json_get(TkJson *j, const TkStr *key, int64_t line) {
    if (j->tag != TK_JSON_OBJ) tk_json_die(j, "object", line);
    return tk_map_get_json(j->obj, key, line);
}
static TkJson *tk_json_get_idx(TkJson *j, int64_t i, int64_t line) {
    if (j->tag != TK_JSON_ARR) tk_json_die(j, "array", line);
    if (i < 0 || i >= j->arr->len) tk_die("json array index out of range", line);
    return tk_json_retain(((TkJson **)j->arr->data)[i]);
}
/* set takes ownership of `val`. */
static void tk_json_set(TkJson *j, const TkStr *key, TkJson *val, int64_t line) {
    if (j->tag != TK_JSON_OBJ) tk_json_die(j, "object", line);
    tk_map_set_ptr(j->obj, key, val);
}
static void tk_json_set_idx(TkJson *j, int64_t i, TkJson *val, int64_t line) {
    if (j->tag != TK_JSON_ARR) tk_json_die(j, "array", line);
    if (i < 0 || i >= j->arr->len) tk_die("json array index out of range", line);
    TkJson **p = (TkJson **)j->arr->data;
    tk_json_release(p[i]);
    p[i] = val;
}
static bool tk_json_has(const TkJson *j, const TkStr *key) {
    if (j->tag != TK_JSON_OBJ) return false;
    return tk_map_has(j->obj, key);
}
static int64_t tk_json_len(const TkJson *j, int64_t line) {
    if (j->tag == TK_JSON_OBJ) return j->obj->len;
    if (j->tag == TK_JSON_ARR) return j->arr->len;
    if (j->tag == TK_JSON_STR) return j->s->len;
    tk_die("json value has no length", line);
    return 0;
}
static TkList *tk_json_keys(TkJson *j, int64_t line) {
    if (j->tag != TK_JSON_OBJ) tk_json_die(j, "object", line);
    return tk_map_keys(j->obj);
}
static TkJson *tk_json_values(TkJson *j, int64_t line) {
    if (j->tag != TK_JSON_OBJ) tk_json_die(j, "object", line);
    TkList *out = tk_list_new(j->obj->len, TK_ELEM_JSON);
    int64_t k = 0;
    for (int64_t i = 0; i < j->obj->cap; i++) {
        if (j->obj->keys[i] == NULL) continue;
        tk_list_set_ptr(out, k++, tk_json_retain(((TkJson **)j->obj->vals)[i]));
    }
    return tk_json_new_arr(out);
}
static int64_t tk_json_array_len(TkJson *j, int64_t line) {
    if (j->tag != TK_JSON_ARR) tk_json_die(j, "array", line);
    return j->arr->len;
}
static TkJson *tk_json_array_get(TkJson *j, int64_t i, int64_t line) {
    if (j->tag != TK_JSON_ARR) tk_json_die(j, "array", line);
    if (i < 0 || i >= j->arr->len) tk_die("json array index out of range", line);
    return tk_json_retain(((TkJson **)j->arr->data)[i]);
}

/* ---------------- run a shell command ---------------- */

static TkMap *tk_run_cmd(const TkStr *cmd, int64_t line) {
#ifdef _WIN32
    FILE *f = _popen(cmd->data, "rb");
#else
    FILE *f = popen(cmd->data, "r");
#endif
    if (!f) tk_die("cannot run shell command", line);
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
#ifdef _WIN32
    int st = _pclose(f);
#else
    int st = pclose(f);
#endif
    int code = 1;
    if (st != -1) {
#ifdef _WIN32
        code = st;
#else
        if (WIFEXITED(st)) code = WEXITSTATUS(st);
        else if (WIFSIGNALED(st)) code = 128 + WTERMSIG(st);
#endif
    }
    TkStr *out = tk_str_new(buf, (int64_t)len);
    free(buf);
    TkMap *m = tk_map_new(TK_ELEM_JSON);
    TkStr *k1 = tk_str_new("code", 4);
    tk_map_set_ptr(m, k1, tk_json_new_int((int64_t)code));
    tk_str_release(k1);
    TkStr *k2 = tk_str_new("out", 3);
    tk_map_set_ptr(m, k2, tk_json_new_str(out));
    tk_str_release(k2);
    tk_str_release(out);
    return m;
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
