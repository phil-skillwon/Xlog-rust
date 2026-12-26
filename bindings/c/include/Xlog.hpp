#pragma once
#ifndef XLOG_HPP
#define XLOG_HPP

#if !((defined(__cplusplus) && __cplusplus >= 201703L) || (defined(_MSVC_LANG) && _MSVC_LANG >= 201703L))
#  error "Xlog.hpp requires C++17 or later (std::string_view); for C++11/C++14 please include Xlog.h directly."
#endif

#include "Xlog.h"

#include <cstdint>
#include <string>
#include <string_view>
#include <utility>

#if ((defined(__cplusplus) && __cplusplus >= 202002L) || (defined(_MSVC_LANG) && _MSVC_LANG >= 202002L)) \
    && defined(__has_include)
#  if __has_include(<format>)
#    include <format>
     /* Require P2508R1 (__cpp_lib_format >= 202207L) for standardized std::format_string<Args...>. */
#    if defined(__cpp_lib_format) && __cpp_lib_format >= 202207L
#      define XLOG_HAS_STD_FORMAT 1
#    endif
#  endif
#endif

namespace Xlog
{

enum class Level : int32_t
{
    Off   = XLOG_LEVEL_OFF,
    Error = XLOG_LEVEL_ERROR,
    Warn  = XLOG_LEVEL_WARN,
    Info  = XLOG_LEVEL_INFO,
    Debug = XLOG_LEVEL_DEBUG,
    Trace = XLOG_LEVEL_TRACE
};

inline const char* version() noexcept
{
    return ::xlog_version();
}

inline std::string last_error()
{
    return std::string(::xlog_last_error());
}

inline bool init_file(const std::string& path) noexcept
{
    return ::xlog_init_file(path.c_str());
}

inline bool init_file(std::string_view path)
{
    std::string owned(path);
    return ::xlog_init_file(owned.c_str());
}

inline bool init_from_yaml_str(const std::string& yaml) noexcept
{
    return ::xlog_init_str(yaml.c_str());
}

inline bool init_from_yaml_str(std::string_view yaml)
{
    std::string owned(yaml);
    return ::xlog_init_str(owned.c_str());
}

inline bool reload_file(const std::string& path) noexcept
{
    return ::xlog_reload_file(path.c_str());
}

inline bool reload_file(std::string_view path)
{
    std::string owned(path);
    return ::xlog_reload_file(owned.c_str());
}

inline bool reload_from_yaml_str(const std::string& yaml) noexcept
{
    return ::xlog_reload_str(yaml.c_str());
}

inline bool reload_from_yaml_str(std::string_view yaml)
{
    std::string owned(yaml);
    return ::xlog_reload_str(owned.c_str());
}

inline void flush() noexcept
{
    ::xlog_flush();
}

inline bool is_initialized() noexcept
{
    return ::xlog_is_initialized();
}

inline bool is_enabled(Level level, const char* target = nullptr) noexcept
{
    return ::xlog_is_enabled(static_cast<int32_t>(level), target);
}

inline void log_raw(
    Level level,
    std::string_view msg,
    const char* target = nullptr,
    const char* file = nullptr,
    uint32_t line = 0) noexcept
{
    ::xlog_log_raw(static_cast<int32_t>(level), target, file, line, msg.data(), msg.size());
}

/** RAII guard that guarantees xlog_flush() runs on scope exit (e.g. main() return or unwind). */
class FlushGuard
{
public:
    FlushGuard() noexcept = default;
    ~FlushGuard() noexcept { ::xlog_flush(); }

    FlushGuard(const FlushGuard&) = delete;
    FlushGuard& operator=(const FlushGuard&) = delete;
    FlushGuard(FlushGuard&&) = delete;
    FlushGuard& operator=(FlushGuard&&) = delete;
};

#ifdef XLOG_HAS_STD_FORMAT
template <typename... Args>
inline void log_fmt_unchecked(
    Level level,
    const char* target,
    const char* file,
    uint32_t line,
    std::format_string<Args...> fmt,
    Args&&... args)
{
    std::string rendered = std::format(fmt, std::forward<Args>(args)...);
    ::xlog_log_raw(
        static_cast<int32_t>(level),
        target,
        file,
        line,
        rendered.data(),
        rendered.size());
}

template <typename... Args>
inline void log_fmt(
    Level level,
    const char* target,
    const char* file,
    uint32_t line,
    std::format_string<Args...> fmt,
    Args&&... args)
{
    if (::xlog_is_enabled(static_cast<int32_t>(level), target))
    {
        log_fmt_unchecked(level, target, file, line, fmt, std::forward<Args>(args)...);
    }
}
#endif

} // namespace Xlog

#ifdef XLOG_HAS_STD_FORMAT
#  define XLOG_FMT_IMPL(lvl, ...) \
       do { \
           if (::xlog_is_enabled(static_cast<int32_t>(lvl), nullptr)) { \
               ::Xlog::log_fmt_unchecked((lvl), nullptr, __FILE__, static_cast<uint32_t>(__LINE__), __VA_ARGS__); \
           } \
       } while (0)
#  define XLOG_FMT_INFO(...)  XLOG_FMT_IMPL(::Xlog::Level::Info, __VA_ARGS__)
#  define XLOG_FMT_WARN(...)  XLOG_FMT_IMPL(::Xlog::Level::Warn, __VA_ARGS__)
#  define XLOG_FMT_ERROR(...) XLOG_FMT_IMPL(::Xlog::Level::Error, __VA_ARGS__)
#  define XLOG_FMT_DEBUG(...) XLOG_FMT_IMPL(::Xlog::Level::Debug, __VA_ARGS__)
#  define XLOG_FMT_TRACE(...) XLOG_FMT_IMPL(::Xlog::Level::Trace, __VA_ARGS__)
#endif

#endif /* XLOG_HPP */
