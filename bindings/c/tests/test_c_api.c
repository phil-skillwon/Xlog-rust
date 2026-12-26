#define _POSIX_C_SOURCE 200809L
#include "Xlog.h"

#include <assert.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#if defined(_WIN32)
#  include <windows.h>
static void sleep_ms(unsigned int ms) { Sleep(ms); }
#else
#  include <time.h>
static void sleep_ms(unsigned int ms)
{
    struct timespec ts;
    ts.tv_sec = (time_t)(ms / 1000);
    ts.tv_nsec = (long)((ms % 1000) * 1000000L);
    nanosleep(&ts, NULL);
}
#endif

static char* read_entire_file(const char* path)
{
    FILE* f = fopen(path, "rb");
    assert(f != NULL);
    assert(fseek(f, 0, SEEK_END) == 0);
    long sz = ftell(f);
    assert(sz >= 0);
    rewind(f);
    char* buf = (char*)malloc((size_t)sz + 1);
    assert(buf != NULL);
    size_t n = fread(buf, 1, (size_t)sz, f);
    buf[n] = '\0';
    fclose(f);
    return buf;
}

static int count_substr(const char* haystack, const char* needle)
{
    int count = 0;
    size_t nlen = strlen(needle);
    const char* p = haystack;
    while ((p = strstr(p, needle)) != NULL)
    {
        ++count;
        p += nlen;
    }
    return count;
}

static void make_temp_log_path(char* out, size_t out_sz, const char* filename)
{
#if defined(_WIN32)
    const char* tmp = getenv("TEMP");
    if (tmp == NULL || tmp[0] == '\0') { tmp = getenv("TMP"); }
    if (tmp == NULL || tmp[0] == '\0') { tmp = "."; }
    snprintf(out, out_sz, "%s/%s", tmp, filename);
    for (char* p = out; *p != '\0'; ++p)
    {
        if (*p == '\\') { *p = '/'; }
    }
#else
    snprintf(out, out_sz, "/tmp/%s", filename);
#endif
}

static void make_yaml_for_path(char* out, size_t out_sz, const char* log_path, const char* level)
{
    snprintf(
        out,
        out_sz,
        "appenders:\n"
        "  f:\n"
        "    kind: file\n"
        "    path: \"%s\"\n"
        "    append: true\n"
        "    encoder:\n"
        "      pattern: \"{l}|{t}|{f}:{L}|{m}{n}\"\n"
        "root:\n"
        "  level: %s\n"
        "  appenders:\n"
        "    - f\n",
        log_path,
        level);
}

int main(void)
{
    char log_path[512];
    char yaml_info[1024];
    char yaml_error[1024];
    char yaml_trace[1024];
    make_temp_log_path(log_path, sizeof(log_path), "xlog_c_api_test.log");
    remove(log_path);

    /* Version & pre-init error reporting */
    assert(strlen(xlog_version()) > 0);
    assert(!xlog_is_initialized());
    assert(!xlog_init(NULL));
    assert(strlen(xlog_last_error()) > 0);
    assert(!xlog_init_str(":::invalid_yaml:::\n\t["));
    assert(strlen(xlog_last_error()) > 0);

    /* Init from YAML string */
    make_yaml_for_path(yaml_info, sizeof(yaml_info), log_path, "info");
    assert(xlog_init_str(yaml_info));
    assert(xlog_is_initialized());
    assert(strlen(xlog_last_error()) == 0);

    /* Duplicate init must fail without corrupting active max_level (Info) */
    make_yaml_for_path(yaml_error, sizeof(yaml_error), log_path, "error");
    assert(!xlog_init_str(yaml_error));
    assert(xlog_is_enabled(XLOG_LEVEL_INFO, NULL));
    assert(!xlog_is_enabled(XLOG_LEVEL_DEBUG, NULL));

    /* Basic functions + short macros + prefixed macros + long message (>1024 heap fallback) */
    xlog_info("fn_info=%d", 42);
    INFO("short_info_no_args");
    WARN("short_warn=%s", "ok");
    DEBUG("debug_should_be_dropped=%d", 99);
    XLOG_ERROR_TARGET("c.net", "target_err=%d", 500);

    char big[1500];
    memset(big, 'A', sizeof(big) - 1);
    big[sizeof(big) - 1] = '\0';
    INFO("big_payload=%s", big);

    /* ROS2 frequency-controlled macros + lazy evaluation verification */
    int once_eval = 0;
    int sf_eval = 0;
    int thr_eval = 0;
    int sfthr_eval = 0;
    int target_once_eval = 0;
    int target_thr_eval = 0;
    int target_sfthr_eval = 0;

    for (int i = 0; i < 6; ++i)
    {
        INFO_ONCE("c_once_hit=%d", (++once_eval, i));
        WARN_SKIPFIRST("c_skipfirst_hit=%d", (++sf_eval, i));
        ERROR_THROTTLE(60, "c_throttle_hit=%d", (++thr_eval, i));
        INFO_SKIPFIRST_THROTTLE(60, "c_sfthr_hit=%d", (++sfthr_eval, i));
        XLOG_INFO_ONCE_TARGET((++target_once_eval, "c.t.once"), "to=%d", i);
        XLOG_ERROR_THROTTLE_TARGET((++target_thr_eval, "c.t.thr"), 60000, "tt=%d", i);
        XLOG_WARN_SKIPFIRST_THROTTLE_TARGET((++target_sfthr_eval, "c.t.sfthr"), 60000, "ts=%d", i);
    }
    assert(once_eval == 1);
    assert(sf_eval == 5);
    assert(thr_eval == 1);
    assert(sfthr_eval == 1);
    assert(target_once_eval == 1);
    assert(target_thr_eval == 1);
    /* SKIPFIRST_THROTTLE evaluates target on hit 0 (skip) and hit 1 (log), then 0 times on hits 2..5 */
    assert(target_sfthr_eval == 2);

    sleep_ms(75);
    /* Wait expired: next hit on THROTTLE & SKIPFIRST_THROTTLE emits once more */
    for (int i = 0; i < 3; ++i)
    {
        ERROR_THROTTLE(60, "c_throttle_wave2=%d", i);
    }

    /* Runtime reload to trace */
    make_yaml_for_path(yaml_trace, sizeof(yaml_trace), log_path, "trace");
    assert(xlog_reload_str(yaml_trace));
    TRACE("trace_after_reload=%d", 7);

    xlog_flush();

    char* content = read_entire_file(log_path);
    assert(count_substr(content, "INFO|Xlog|") >= 4);
    assert(count_substr(content, "fn_info=42") == 1);
    assert(count_substr(content, "short_info_no_args") == 1);
    assert(count_substr(content, "debug_should_be_dropped") == 0);
    assert(count_substr(content, "ERROR|c.net|") == 1);
    assert(count_substr(content, "c_once_hit=0") == 1);
    assert(count_substr(content, "c_once_hit=1") == 0);
    assert(count_substr(content, "c_skipfirst_hit=0") == 0);
    assert(count_substr(content, "c_skipfirst_hit=1") == 1);
    assert(count_substr(content, "c_skipfirst_hit=5") == 1);
    assert(count_substr(content, "c_throttle_hit=0") == 1);
    assert(count_substr(content, "c_throttle_hit=1") == 0);
    assert(count_substr(content, "c_sfthr_hit=0") == 0);
    assert(count_substr(content, "c_sfthr_hit=1") == 1);
    assert(count_substr(content, "c_sfthr_hit=2") == 0);
    assert(count_substr(content, "c_throttle_wave2=0") == 1);
    assert(count_substr(content, "c_throttle_wave2=1") == 0);
    assert(count_substr(content, "TRACE|Xlog|") == 1);
    assert(strstr(content, "test_c_api.c:") != NULL);
    assert(strstr(content, "big_payload=AAAA") != NULL);

    free(content);
    remove(log_path);
    printf("C API test PASSED (version=%s)\n", xlog_version());
    return 0;
}
