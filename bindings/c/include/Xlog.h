#pragma once
#ifndef XLOG_H
#define XLOG_H

#include <stdarg.h>
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>

/* ============================================================================
 * Platform Visibility, Alignment & Format-Check Attributes
 * ========================================================================== */

#if defined(_WIN32) || defined(__CYGWIN__)
#  if defined(XLOG_STATIC)
#    define XLOG_API
#  elif defined(XLOG_BUILDING_DLL)
#    define XLOG_API __declspec(dllexport)
#  else
#    define XLOG_API __declspec(dllimport)
#  endif
#else
#  if defined(__GNUC__) || defined(__clang__)
#    define XLOG_API __attribute__((visibility("default")))
#  else
#    define XLOG_API
#  endif
#endif

#if (defined(__cplusplus) && __cplusplus >= 201103L) \
    || (defined(_MSVC_LANG) && _MSVC_LANG >= 201103L) \
    || (defined(__STDC_VERSION__) && __STDC_VERSION__ >= 202311L)
#  define XLOG_ALIGN8 alignas(8)
#elif defined(__STDC_VERSION__) && __STDC_VERSION__ >= 201112L
#  define XLOG_ALIGN8 _Alignas(8)
#elif defined(__GNUC__) || defined(__clang__)
#  define XLOG_ALIGN8 __attribute__((aligned(8)))
#elif defined(_MSC_VER)
#  define XLOG_ALIGN8 __declspec(align(8))
#else
#  define XLOG_ALIGN8
#endif

#if defined(_MSC_VER) && !defined(__cplusplus) && (!defined(__STDC_VERSION__) || __STDC_VERSION__ < 199901L)
#  define XLOG_INLINE static __inline
#else
#  define XLOG_INLINE static inline
#endif

#ifndef va_copy
#  if defined(__va_copy)
#    define va_copy(dst, src) __va_copy((dst), (src))
#  else
#    define va_copy(dst, src) ((dst) = (src))
#  endif
#endif

#ifdef __cplusplus
#  define XLOG_CAST(type, expr) static_cast<type>(expr)
#else
#  define XLOG_CAST(type, expr) ((type)(expr))
#endif

/* Portable sentinels without relying on <stdint.h> __STDC_LIMIT_MACROS on older embedded sysroots. */
#define XLOG_PRECHECK_SUPPRESSED XLOG_CAST(uint64_t, ~XLOG_CAST(uint64_t, 0))
#define XLOG_MSG_CSTR            XLOG_CAST(size_t, ~XLOG_CAST(size_t, 0))

#if (defined(__GNUC__) || defined(__clang__)) && !defined(_MSC_VER)
#  if (defined(__MINGW32__) || defined(__MINGW64__)) && defined(__MINGW_PRINTF_FORMAT)
#    define XLOG_PRINTF_FMT(fmt_idx, arg_idx) __attribute__((format(__MINGW_PRINTF_FORMAT, fmt_idx, arg_idx)))
#  else
#    define XLOG_PRINTF_FMT(fmt_idx, arg_idx) __attribute__((format(printf, fmt_idx, arg_idx)))
#  endif
#else
#  define XLOG_PRINTF_FMT(fmt_idx, arg_idx)
#endif

#ifdef __cplusplus
extern "C" {
#endif

/* ============================================================================
 * Log Levels (aligned with Rust log::LevelFilter discriminants)
 * ========================================================================== */

typedef enum XlogLevel
{
    XLOG_LEVEL_OFF   = 0,
    XLOG_LEVEL_ERROR = 1,
    XLOG_LEVEL_WARN  = 2,
    XLOG_LEVEL_INFO  = 3,
    XLOG_LEVEL_DEBUG = 4,
    XLOG_LEVEL_TRACE = 5
} XlogLevel;

/* ============================================================================
 * Core C-ABI Exports (implemented in libXlog.so / libXlog.a / Xlog.dll)
 * ========================================================================== */

/** Return semantic version string of libXlog (static lifetime, never NULL). */
XLOG_API const char* xlog_version(void);

/**
 * Return thread-local last error message (empty string "" if no error, never NULL).
 * The returned pointer remains valid until the next xlog_init* / xlog_reload* call on the same thread.
 */
XLOG_API const char* xlog_last_error(void);

/** Initialize global logger from a config file path (alias for xlog_init_file). */
XLOG_API bool xlog_init(const char* conf_file);

/** Initialize global logger from a config file path (first-time init only). */
XLOG_API bool xlog_init_file(const char* conf_file);

/** Initialize global logger from a YAML configuration string (first-time init only). */
XLOG_API bool xlog_init_str(const char* conf_str);

/** Atomically reload global logger configuration from a config file at runtime. */
XLOG_API bool xlog_reload_file(const char* conf_file);

/** Atomically reload global logger configuration from a YAML string at runtime. */
XLOG_API bool xlog_reload_str(const char* conf_str);

/** Flush all buffered appenders. */
XLOG_API void xlog_flush(void);

/** Return true if Xlog has been initialized in this process. */
XLOG_API bool xlog_is_initialized(void);

/** Fast global max-level check (single atomic load, zero target lookup). */
XLOG_API bool xlog_max_level_allows(int32_t level);

/** Return true if logging is enabled for (level, target). NULL target defaults to "Xlog". */
XLOG_API bool xlog_is_enabled(int32_t level, const char* target);

/** Read-only ONCE precheck (allows target macros to skip evaluating target once fired). */
XLOG_API bool xlog_once_precheck(uint64_t* state, int32_t level);

/** Lock-free ONCE predicate operating on a callsite-static 8-byte aligned uint64_t. */
XLOG_API bool xlog_once_should_log(uint64_t* state, int32_t level, const char* target);

/** Lock-free SKIPFIRST predicate operating on a callsite-static 8-byte aligned uint64_t. */
XLOG_API bool xlog_skipfirst_should_log(uint64_t* state, int32_t level, const char* target);

/** Read-only THROTTLE precheck (returns XLOG_PRECHECK_SUPPRESSED if suppressed, else hint for commit). */
XLOG_API uint64_t xlog_throttle_precheck(uint64_t* state, int32_t level, uint64_t period_ms);

/** Phase-2 THROTTLE commit paired with xlog_throttle_precheck. */
XLOG_API bool xlog_throttle_commit(uint64_t* state, int32_t level, const char* target, uint64_t hint, uint64_t period_ms);

/** Lock-free monotonic-clock THROTTLE predicate (period_ms in milliseconds). */
XLOG_API bool xlog_throttle_should_log(uint64_t* state, int32_t level, const char* target, uint64_t period_ms);

/** Read-only SKIPFIRST_THROTTLE precheck (returns XLOG_PRECHECK_SUPPRESSED if suppressed, else hint for commit). */
XLOG_API uint64_t xlog_skipfirst_throttle_precheck(uint64_t* state, int32_t level, uint64_t period_ms);

/** Phase-2 SKIPFIRST_THROTTLE commit paired with xlog_skipfirst_throttle_precheck. */
XLOG_API bool xlog_skipfirst_throttle_commit(uint64_t* state, int32_t level, const char* target, uint64_t hint, uint64_t period_ms);

/** Lock-free single-atomic SKIPFIRST_THROTTLE predicate (period_ms in milliseconds). */
XLOG_API bool xlog_skipfirst_throttle_should_log(uint64_t* state, int32_t level, const char* target, uint64_t period_ms);

/**
 * Emit a pre-formatted UTF-8 message directly into log4rs.
 * Pass XLOG_MSG_CSTR (or SIZE_MAX) for msg_len to treat msg as NUL-terminated.
 */
XLOG_API void xlog_log_raw(
    int32_t level,
    const char* target,
    const char* file,
    uint32_t line,
    const char* msg,
    size_t msg_len);

/* ============================================================================
 * Inline Printf Formatting Helpers (stack-buffered fast path, heap fallback)
 * ========================================================================== */

#if defined(_MSC_VER)
#  pragma warning(push)
#  pragma warning(disable: 4996)
#endif

XLOG_INLINE void XLOG_PRINTF_FMT(5, 0) xlog_vprintf_log(
    int32_t level,
    const char* target,
    const char* file,
    uint32_t line,
    const char* fmt,
    va_list ap)
{
    char stack_buf[1024];
    va_list ap_copy;
    int written;

    if (fmt == NULL)
    {
        xlog_log_raw(level, target, file, line, "", 0);
        return;
    }

    va_copy(ap_copy, ap);
    written = vsnprintf(stack_buf, sizeof(stack_buf), fmt, ap_copy);
    va_end(ap_copy);

    if (written < 0)
    {
        return;
    }
    if (XLOG_CAST(size_t, written) < sizeof(stack_buf))
    {
        xlog_log_raw(level, target, file, line, stack_buf, XLOG_CAST(size_t, written));
        return;
    }

    {
        size_t needed = XLOG_CAST(size_t, written);
        char* heap_buf = XLOG_CAST(char*, malloc(needed + 1));
        if (heap_buf != NULL)
        {
            int actual = vsnprintf(heap_buf, needed + 1, fmt, ap);
            if (actual >= 0)
            {
                size_t len = XLOG_CAST(size_t, actual) < needed ? XLOG_CAST(size_t, actual) : needed;
                xlog_log_raw(level, target, file, line, heap_buf, len);
            }
            free(heap_buf);
        }
        else
        {
            xlog_log_raw(level, target, file, line, stack_buf, sizeof(stack_buf) - 1);
        }
    }
}

#if defined(_MSC_VER)
#  pragma warning(pop)
#endif

XLOG_INLINE void XLOG_PRINTF_FMT(5, 6) xlog_printf_log(
    int32_t level,
    const char* target,
    const char* file,
    uint32_t line,
    const char* fmt,
    ...)
{
    va_list ap;
    va_start(ap, fmt);
    xlog_vprintf_log(level, target, file, line, fmt, ap);
    va_end(ap);
}

XLOG_INLINE void XLOG_PRINTF_FMT(1, 2) xlog_error(const char* fmt, ...)
{
    if (xlog_is_enabled(XLOG_LEVEL_ERROR, NULL))
    {
        va_list ap;
        va_start(ap, fmt);
        xlog_vprintf_log(XLOG_LEVEL_ERROR, NULL, NULL, 0, fmt, ap);
        va_end(ap);
    }
}

XLOG_INLINE void XLOG_PRINTF_FMT(1, 2) xlog_warn(const char* fmt, ...)
{
    if (xlog_is_enabled(XLOG_LEVEL_WARN, NULL))
    {
        va_list ap;
        va_start(ap, fmt);
        xlog_vprintf_log(XLOG_LEVEL_WARN, NULL, NULL, 0, fmt, ap);
        va_end(ap);
    }
}

XLOG_INLINE void XLOG_PRINTF_FMT(1, 2) xlog_info(const char* fmt, ...)
{
    if (xlog_is_enabled(XLOG_LEVEL_INFO, NULL))
    {
        va_list ap;
        va_start(ap, fmt);
        xlog_vprintf_log(XLOG_LEVEL_INFO, NULL, NULL, 0, fmt, ap);
        va_end(ap);
    }
}

XLOG_INLINE void XLOG_PRINTF_FMT(1, 2) xlog_debug(const char* fmt, ...)
{
    if (xlog_is_enabled(XLOG_LEVEL_DEBUG, NULL))
    {
        va_list ap;
        va_start(ap, fmt);
        xlog_vprintf_log(XLOG_LEVEL_DEBUG, NULL, NULL, 0, fmt, ap);
        va_end(ap);
    }
}

XLOG_INLINE void XLOG_PRINTF_FMT(1, 2) xlog_trace(const char* fmt, ...)
{
    if (xlog_is_enabled(XLOG_LEVEL_TRACE, NULL))
    {
        va_list ap;
        va_start(ap, fmt);
        xlog_vprintf_log(XLOG_LEVEL_TRACE, NULL, NULL, 0, fmt, ap);
        va_end(ap);
    }
}

#ifdef __cplusplus
} /* extern "C" */
#endif

/* ============================================================================
 * Generic Collision-Free Macro Engine (ISO C99+/C++11+, zero GNU extensions)
 * ========================================================================== */

#define XLOG_LOG_IMPL(level, ...) \
    do { \
        if (xlog_is_enabled((level), NULL)) { \
            xlog_printf_log((level), NULL, __FILE__, XLOG_CAST(uint32_t, __LINE__), __VA_ARGS__); \
        } \
    } while (0)

#define XLOG_LOG_TARGET_IMPL(level, target, ...) \
    do { \
        if (xlog_max_level_allows((level))) { \
            const char* xlog_target_ = (target); \
            if (xlog_is_enabled((level), xlog_target_)) { \
                xlog_printf_log((level), xlog_target_, __FILE__, XLOG_CAST(uint32_t, __LINE__), __VA_ARGS__); \
            } \
        } \
    } while (0)

#define XLOG_ONCE_IMPL(level, ...) \
    do { \
        XLOG_ALIGN8 static uint64_t xlog_state_ = 0; \
        if (xlog_once_should_log(&xlog_state_, (level), NULL)) { \
            xlog_printf_log((level), NULL, __FILE__, XLOG_CAST(uint32_t, __LINE__), __VA_ARGS__); \
        } \
    } while (0)

#define XLOG_ONCE_TARGET_IMPL(level, target, ...) \
    do { \
        XLOG_ALIGN8 static uint64_t xlog_state_ = 0; \
        if (xlog_once_precheck(&xlog_state_, (level))) { \
            const char* xlog_target_ = (target); \
            if (xlog_once_should_log(&xlog_state_, (level), xlog_target_)) { \
                xlog_printf_log((level), xlog_target_, __FILE__, XLOG_CAST(uint32_t, __LINE__), __VA_ARGS__); \
            } \
        } \
    } while (0)

#define XLOG_SKIPFIRST_IMPL(level, ...) \
    do { \
        XLOG_ALIGN8 static uint64_t xlog_state_ = 0; \
        if (xlog_skipfirst_should_log(&xlog_state_, (level), NULL)) { \
            xlog_printf_log((level), NULL, __FILE__, XLOG_CAST(uint32_t, __LINE__), __VA_ARGS__); \
        } \
    } while (0)

#define XLOG_SKIPFIRST_TARGET_IMPL(level, target, ...) \
    do { \
        XLOG_ALIGN8 static uint64_t xlog_state_ = 0; \
        if (xlog_max_level_allows((level))) { \
            const char* xlog_target_ = (target); \
            if (xlog_skipfirst_should_log(&xlog_state_, (level), xlog_target_)) { \
                xlog_printf_log((level), xlog_target_, __FILE__, XLOG_CAST(uint32_t, __LINE__), __VA_ARGS__); \
            } \
        } \
    } while (0)

#define XLOG_THROTTLE_IMPL(level, period_ms, ...) \
    do { \
        XLOG_ALIGN8 static uint64_t xlog_state_ = 0; \
        if (xlog_throttle_should_log(&xlog_state_, (level), NULL, XLOG_CAST(uint64_t, period_ms))) { \
            xlog_printf_log((level), NULL, __FILE__, XLOG_CAST(uint32_t, __LINE__), __VA_ARGS__); \
        } \
    } while (0)

#define XLOG_THROTTLE_TARGET_IMPL(level, target, period_ms, ...) \
    do { \
        XLOG_ALIGN8 static uint64_t xlog_state_ = 0; \
        uint64_t xlog_period_ = XLOG_CAST(uint64_t, period_ms); \
        uint64_t xlog_hint_ = xlog_throttle_precheck(&xlog_state_, (level), xlog_period_); \
        if (xlog_hint_ != XLOG_PRECHECK_SUPPRESSED) { \
            const char* xlog_target_ = (target); \
            if (xlog_throttle_commit(&xlog_state_, (level), xlog_target_, xlog_hint_, xlog_period_)) { \
                xlog_printf_log((level), xlog_target_, __FILE__, XLOG_CAST(uint32_t, __LINE__), __VA_ARGS__); \
            } \
        } \
    } while (0)

#define XLOG_SKIPFIRST_THROTTLE_IMPL(level, period_ms, ...) \
    do { \
        XLOG_ALIGN8 static uint64_t xlog_state_ = 0; \
        if (xlog_skipfirst_throttle_should_log(&xlog_state_, (level), NULL, XLOG_CAST(uint64_t, period_ms))) { \
            xlog_printf_log((level), NULL, __FILE__, XLOG_CAST(uint32_t, __LINE__), __VA_ARGS__); \
        } \
    } while (0)

#define XLOG_SKIPFIRST_THROTTLE_TARGET_IMPL(level, target, period_ms, ...) \
    do { \
        XLOG_ALIGN8 static uint64_t xlog_state_ = 0; \
        uint64_t xlog_period_ = XLOG_CAST(uint64_t, period_ms); \
        uint64_t xlog_hint_ = xlog_skipfirst_throttle_precheck(&xlog_state_, (level), xlog_period_); \
        if (xlog_hint_ != XLOG_PRECHECK_SUPPRESSED) { \
            const char* xlog_target_ = (target); \
            if (xlog_skipfirst_throttle_commit(&xlog_state_, (level), xlog_target_, xlog_hint_, xlog_period_)) { \
                xlog_printf_log((level), xlog_target_, __FILE__, XLOG_CAST(uint32_t, __LINE__), __VA_ARGS__); \
            } \
        } \
    } while (0)

/* ============================================================================
 * Always-Available Collision-Free Prefixed Macros (25 ROS2 Forms + Target)
 * ========================================================================== */

/* TRACE */
#define XLOG_TRACE(...)                                     XLOG_LOG_IMPL(XLOG_LEVEL_TRACE, __VA_ARGS__)
#define XLOG_TRACE_ONCE(...)                                XLOG_ONCE_IMPL(XLOG_LEVEL_TRACE, __VA_ARGS__)
#define XLOG_TRACE_SKIPFIRST(...)                           XLOG_SKIPFIRST_IMPL(XLOG_LEVEL_TRACE, __VA_ARGS__)
#define XLOG_TRACE_THROTTLE(period_ms, ...)                 XLOG_THROTTLE_IMPL(XLOG_LEVEL_TRACE, (period_ms), __VA_ARGS__)
#define XLOG_TRACE_SKIPFIRST_THROTTLE(period_ms, ...)       XLOG_SKIPFIRST_THROTTLE_IMPL(XLOG_LEVEL_TRACE, (period_ms), __VA_ARGS__)
#define XLOG_TRACE_TARGET(target, ...)                      XLOG_LOG_TARGET_IMPL(XLOG_LEVEL_TRACE, (target), __VA_ARGS__)
#define XLOG_TRACE_ONCE_TARGET(target, ...)                 XLOG_ONCE_TARGET_IMPL(XLOG_LEVEL_TRACE, (target), __VA_ARGS__)
#define XLOG_TRACE_SKIPFIRST_TARGET(target, ...)            XLOG_SKIPFIRST_TARGET_IMPL(XLOG_LEVEL_TRACE, (target), __VA_ARGS__)
#define XLOG_TRACE_THROTTLE_TARGET(target, period_ms, ...)  XLOG_THROTTLE_TARGET_IMPL(XLOG_LEVEL_TRACE, (target), (period_ms), __VA_ARGS__)
#define XLOG_TRACE_SKIPFIRST_THROTTLE_TARGET(target, period_ms, ...) XLOG_SKIPFIRST_THROTTLE_TARGET_IMPL(XLOG_LEVEL_TRACE, (target), (period_ms), __VA_ARGS__)

/* DEBUG */
#define XLOG_DEBUG(...)                                     XLOG_LOG_IMPL(XLOG_LEVEL_DEBUG, __VA_ARGS__)
#define XLOG_DEBUG_ONCE(...)                                XLOG_ONCE_IMPL(XLOG_LEVEL_DEBUG, __VA_ARGS__)
#define XLOG_DEBUG_SKIPFIRST(...)                           XLOG_SKIPFIRST_IMPL(XLOG_LEVEL_DEBUG, __VA_ARGS__)
#define XLOG_DEBUG_THROTTLE(period_ms, ...)                 XLOG_THROTTLE_IMPL(XLOG_LEVEL_DEBUG, (period_ms), __VA_ARGS__)
#define XLOG_DEBUG_SKIPFIRST_THROTTLE(period_ms, ...)       XLOG_SKIPFIRST_THROTTLE_IMPL(XLOG_LEVEL_DEBUG, (period_ms), __VA_ARGS__)
#define XLOG_DEBUG_TARGET(target, ...)                      XLOG_LOG_TARGET_IMPL(XLOG_LEVEL_DEBUG, (target), __VA_ARGS__)
#define XLOG_DEBUG_ONCE_TARGET(target, ...)                 XLOG_ONCE_TARGET_IMPL(XLOG_LEVEL_DEBUG, (target), __VA_ARGS__)
#define XLOG_DEBUG_SKIPFIRST_TARGET(target, ...)            XLOG_SKIPFIRST_TARGET_IMPL(XLOG_LEVEL_DEBUG, (target), __VA_ARGS__)
#define XLOG_DEBUG_THROTTLE_TARGET(target, period_ms, ...)  XLOG_THROTTLE_TARGET_IMPL(XLOG_LEVEL_DEBUG, (target), (period_ms), __VA_ARGS__)
#define XLOG_DEBUG_SKIPFIRST_THROTTLE_TARGET(target, period_ms, ...) XLOG_SKIPFIRST_THROTTLE_TARGET_IMPL(XLOG_LEVEL_DEBUG, (target), (period_ms), __VA_ARGS__)

/* INFO */
#define XLOG_INFO(...)                                      XLOG_LOG_IMPL(XLOG_LEVEL_INFO, __VA_ARGS__)
#define XLOG_INFO_ONCE(...)                                 XLOG_ONCE_IMPL(XLOG_LEVEL_INFO, __VA_ARGS__)
#define XLOG_INFO_SKIPFIRST(...)                            XLOG_SKIPFIRST_IMPL(XLOG_LEVEL_INFO, __VA_ARGS__)
#define XLOG_INFO_THROTTLE(period_ms, ...)                  XLOG_THROTTLE_IMPL(XLOG_LEVEL_INFO, (period_ms), __VA_ARGS__)
#define XLOG_INFO_SKIPFIRST_THROTTLE(period_ms, ...)        XLOG_SKIPFIRST_THROTTLE_IMPL(XLOG_LEVEL_INFO, (period_ms), __VA_ARGS__)
#define XLOG_INFO_TARGET(target, ...)                       XLOG_LOG_TARGET_IMPL(XLOG_LEVEL_INFO, (target), __VA_ARGS__)
#define XLOG_INFO_ONCE_TARGET(target, ...)                  XLOG_ONCE_TARGET_IMPL(XLOG_LEVEL_INFO, (target), __VA_ARGS__)
#define XLOG_INFO_SKIPFIRST_TARGET(target, ...)             XLOG_SKIPFIRST_TARGET_IMPL(XLOG_LEVEL_INFO, (target), __VA_ARGS__)
#define XLOG_INFO_THROTTLE_TARGET(target, period_ms, ...)   XLOG_THROTTLE_TARGET_IMPL(XLOG_LEVEL_INFO, (target), (period_ms), __VA_ARGS__)
#define XLOG_INFO_SKIPFIRST_THROTTLE_TARGET(target, period_ms, ...) XLOG_SKIPFIRST_THROTTLE_TARGET_IMPL(XLOG_LEVEL_INFO, (target), (period_ms), __VA_ARGS__)

/* WARN */
#define XLOG_WARN(...)                                      XLOG_LOG_IMPL(XLOG_LEVEL_WARN, __VA_ARGS__)
#define XLOG_WARN_ONCE(...)                                 XLOG_ONCE_IMPL(XLOG_LEVEL_WARN, __VA_ARGS__)
#define XLOG_WARN_SKIPFIRST(...)                            XLOG_SKIPFIRST_IMPL(XLOG_LEVEL_WARN, __VA_ARGS__)
#define XLOG_WARN_THROTTLE(period_ms, ...)                  XLOG_THROTTLE_IMPL(XLOG_LEVEL_WARN, (period_ms), __VA_ARGS__)
#define XLOG_WARN_SKIPFIRST_THROTTLE(period_ms, ...)        XLOG_SKIPFIRST_THROTTLE_IMPL(XLOG_LEVEL_WARN, (period_ms), __VA_ARGS__)
#define XLOG_WARN_TARGET(target, ...)                       XLOG_LOG_TARGET_IMPL(XLOG_LEVEL_WARN, (target), __VA_ARGS__)
#define XLOG_WARN_ONCE_TARGET(target, ...)                  XLOG_ONCE_TARGET_IMPL(XLOG_LEVEL_WARN, (target), __VA_ARGS__)
#define XLOG_WARN_SKIPFIRST_TARGET(target, ...)             XLOG_SKIPFIRST_TARGET_IMPL(XLOG_LEVEL_WARN, (target), __VA_ARGS__)
#define XLOG_WARN_THROTTLE_TARGET(target, period_ms, ...)   XLOG_THROTTLE_TARGET_IMPL(XLOG_LEVEL_WARN, (target), (period_ms), __VA_ARGS__)
#define XLOG_WARN_SKIPFIRST_THROTTLE_TARGET(target, period_ms, ...) XLOG_SKIPFIRST_THROTTLE_TARGET_IMPL(XLOG_LEVEL_WARN, (target), (period_ms), __VA_ARGS__)

/* ERROR */
#define XLOG_ERROR(...)                                     XLOG_LOG_IMPL(XLOG_LEVEL_ERROR, __VA_ARGS__)
#define XLOG_ERROR_ONCE(...)                                XLOG_ONCE_IMPL(XLOG_LEVEL_ERROR, __VA_ARGS__)
#define XLOG_ERROR_SKIPFIRST(...)                           XLOG_SKIPFIRST_IMPL(XLOG_LEVEL_ERROR, __VA_ARGS__)
#define XLOG_ERROR_THROTTLE(period_ms, ...)                 XLOG_THROTTLE_IMPL(XLOG_LEVEL_ERROR, (period_ms), __VA_ARGS__)
#define XLOG_ERROR_SKIPFIRST_THROTTLE(period_ms, ...)       XLOG_SKIPFIRST_THROTTLE_IMPL(XLOG_LEVEL_ERROR, (period_ms), __VA_ARGS__)
#define XLOG_ERROR_TARGET(target, ...)                      XLOG_LOG_TARGET_IMPL(XLOG_LEVEL_ERROR, (target), __VA_ARGS__)
#define XLOG_ERROR_ONCE_TARGET(target, ...)                 XLOG_ONCE_TARGET_IMPL(XLOG_LEVEL_ERROR, (target), __VA_ARGS__)
#define XLOG_ERROR_SKIPFIRST_TARGET(target, ...)            XLOG_SKIPFIRST_TARGET_IMPL(XLOG_LEVEL_ERROR, (target), __VA_ARGS__)
#define XLOG_ERROR_THROTTLE_TARGET(target, period_ms, ...)  XLOG_THROTTLE_TARGET_IMPL(XLOG_LEVEL_ERROR, (target), (period_ms), __VA_ARGS__)
#define XLOG_ERROR_SKIPFIRST_THROTTLE_TARGET(target, period_ms, ...) XLOG_SKIPFIRST_THROTTLE_TARGET_IMPL(XLOG_LEVEL_ERROR, (target), (period_ms), __VA_ARGS__)

/* ============================================================================
 * Short Macro Aliases (Enabled by Default; Define XLOG_NO_SHORT_MACROS to Opt Out)
 * ========================================================================== */

#ifndef XLOG_NO_SHORT_MACROS

#define TRACE(...)                                          XLOG_TRACE(__VA_ARGS__)
#define TRACE_ONCE(...)                                     XLOG_TRACE_ONCE(__VA_ARGS__)
#define TRACE_SKIPFIRST(...)                                XLOG_TRACE_SKIPFIRST(__VA_ARGS__)
#define TRACE_THROTTLE(period_ms, ...)                      XLOG_TRACE_THROTTLE((period_ms), __VA_ARGS__)
#define TRACE_SKIPFIRST_THROTTLE(period_ms, ...)            XLOG_TRACE_SKIPFIRST_THROTTLE((period_ms), __VA_ARGS__)
#define TRACE_TARGET(target, ...)                           XLOG_TRACE_TARGET((target), __VA_ARGS__)
#define TRACE_ONCE_TARGET(target, ...)                      XLOG_TRACE_ONCE_TARGET((target), __VA_ARGS__)
#define TRACE_SKIPFIRST_TARGET(target, ...)                 XLOG_TRACE_SKIPFIRST_TARGET((target), __VA_ARGS__)
#define TRACE_THROTTLE_TARGET(target, period_ms, ...)       XLOG_TRACE_THROTTLE_TARGET((target), (period_ms), __VA_ARGS__)
#define TRACE_SKIPFIRST_THROTTLE_TARGET(target, period_ms, ...) XLOG_TRACE_SKIPFIRST_THROTTLE_TARGET((target), (period_ms), __VA_ARGS__)

#define DEBUG(...)                                          XLOG_DEBUG(__VA_ARGS__)
#define DEBUG_ONCE(...)                                     XLOG_DEBUG_ONCE(__VA_ARGS__)
#define DEBUG_SKIPFIRST(...)                                XLOG_DEBUG_SKIPFIRST(__VA_ARGS__)
#define DEBUG_THROTTLE(period_ms, ...)                      XLOG_DEBUG_THROTTLE((period_ms), __VA_ARGS__)
#define DEBUG_SKIPFIRST_THROTTLE(period_ms, ...)            XLOG_DEBUG_SKIPFIRST_THROTTLE((period_ms), __VA_ARGS__)
#define DEBUG_TARGET(target, ...)                           XLOG_DEBUG_TARGET((target), __VA_ARGS__)
#define DEBUG_ONCE_TARGET(target, ...)                      XLOG_DEBUG_ONCE_TARGET((target), __VA_ARGS__)
#define DEBUG_SKIPFIRST_TARGET(target, ...)                 XLOG_DEBUG_SKIPFIRST_TARGET((target), __VA_ARGS__)
#define DEBUG_THROTTLE_TARGET(target, period_ms, ...)       XLOG_DEBUG_THROTTLE_TARGET((target), (period_ms), __VA_ARGS__)
#define DEBUG_SKIPFIRST_THROTTLE_TARGET(target, period_ms, ...) XLOG_DEBUG_SKIPFIRST_THROTTLE_TARGET((target), (period_ms), __VA_ARGS__)

#define INFO(...)                                           XLOG_INFO(__VA_ARGS__)
#define INFO_ONCE(...)                                      XLOG_INFO_ONCE(__VA_ARGS__)
#define INFO_SKIPFIRST(...)                                 XLOG_INFO_SKIPFIRST(__VA_ARGS__)
#define INFO_THROTTLE(period_ms, ...)                       XLOG_INFO_THROTTLE((period_ms), __VA_ARGS__)
#define INFO_SKIPFIRST_THROTTLE(period_ms, ...)             XLOG_INFO_SKIPFIRST_THROTTLE((period_ms), __VA_ARGS__)
#define INFO_TARGET(target, ...)                            XLOG_INFO_TARGET((target), __VA_ARGS__)
#define INFO_ONCE_TARGET(target, ...)                       XLOG_INFO_ONCE_TARGET((target), __VA_ARGS__)
#define INFO_SKIPFIRST_TARGET(target, ...)                  XLOG_INFO_SKIPFIRST_TARGET((target), __VA_ARGS__)
#define INFO_THROTTLE_TARGET(target, period_ms, ...)        XLOG_INFO_THROTTLE_TARGET((target), (period_ms), __VA_ARGS__)
#define INFO_SKIPFIRST_THROTTLE_TARGET(target, period_ms, ...) XLOG_INFO_SKIPFIRST_THROTTLE_TARGET((target), (period_ms), __VA_ARGS__)

#define WARN(...)                                           XLOG_WARN(__VA_ARGS__)
#define WARN_ONCE(...)                                      XLOG_WARN_ONCE(__VA_ARGS__)
#define WARN_SKIPFIRST(...)                                 XLOG_WARN_SKIPFIRST(__VA_ARGS__)
#define WARN_THROTTLE(period_ms, ...)                       XLOG_WARN_THROTTLE((period_ms), __VA_ARGS__)
#define WARN_SKIPFIRST_THROTTLE(period_ms, ...)             XLOG_WARN_SKIPFIRST_THROTTLE((period_ms), __VA_ARGS__)
#define WARN_TARGET(target, ...)                            XLOG_WARN_TARGET((target), __VA_ARGS__)
#define WARN_ONCE_TARGET(target, ...)                       XLOG_WARN_ONCE_TARGET((target), __VA_ARGS__)
#define WARN_SKIPFIRST_TARGET(target, ...)                  XLOG_WARN_SKIPFIRST_TARGET((target), __VA_ARGS__)
#define WARN_THROTTLE_TARGET(target, period_ms, ...)        XLOG_WARN_THROTTLE_TARGET((target), (period_ms), __VA_ARGS__)
#define WARN_SKIPFIRST_THROTTLE_TARGET(target, period_ms, ...) XLOG_WARN_SKIPFIRST_THROTTLE_TARGET((target), (period_ms), __VA_ARGS__)

#define ERROR(...)                                          XLOG_ERROR(__VA_ARGS__)
#define ERROR_ONCE(...)                                     XLOG_ERROR_ONCE(__VA_ARGS__)
#define ERROR_SKIPFIRST(...)                                XLOG_ERROR_SKIPFIRST(__VA_ARGS__)
#define ERROR_THROTTLE(period_ms, ...)                      XLOG_ERROR_THROTTLE((period_ms), __VA_ARGS__)
#define ERROR_SKIPFIRST_THROTTLE(period_ms, ...)            XLOG_ERROR_SKIPFIRST_THROTTLE((period_ms), __VA_ARGS__)
#define ERROR_TARGET(target, ...)                           XLOG_ERROR_TARGET((target), __VA_ARGS__)
#define ERROR_ONCE_TARGET(target, ...)                      XLOG_ERROR_ONCE_TARGET((target), __VA_ARGS__)
#define ERROR_SKIPFIRST_TARGET(target, ...)                 XLOG_ERROR_SKIPFIRST_TARGET((target), __VA_ARGS__)
#define ERROR_THROTTLE_TARGET(target, period_ms, ...)       XLOG_ERROR_THROTTLE_TARGET((target), (period_ms), __VA_ARGS__)
#define ERROR_SKIPFIRST_THROTTLE_TARGET(target, period_ms, ...) XLOG_ERROR_SKIPFIRST_THROTTLE_TARGET((target), (period_ms), __VA_ARGS__)

#endif /* !XLOG_NO_SHORT_MACROS */

#endif /* XLOG_H */
