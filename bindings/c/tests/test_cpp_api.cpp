/* Verify collision avoidance with XLOG_NO_SHORT_MACROS (e.g. Windows ERROR macro). */
#define ERROR 0xDEADBEEF
#define XLOG_NO_SHORT_MACROS
#include "Xlog.hpp"

#include <algorithm>
#include <cassert>
#include <cstdio>
#include <cstdlib>
#include <fstream>
#include <iostream>
#include <sstream>
#include <string>
#include <thread>
#include <vector>

static std::string make_temp_log_path(const std::string& filename)
{
#if defined(_WIN32)
    const char* tmp = std::getenv("TEMP");
    if (!tmp || tmp[0] == '\0') { tmp = std::getenv("TMP"); }
    std::string base = (tmp && tmp[0] != '\0') ? std::string(tmp) : std::string(".");
    std::replace(base.begin(), base.end(), '\\', '/');
    return base + "/" + filename;
#else
    return "/tmp/" + filename;
#endif
}

static std::string read_file(const std::string& path)
{
    std::ifstream ifs(path);
    assert(ifs.is_open());
    std::ostringstream oss;
    oss << ifs.rdbuf();
    return oss.str();
}

static size_t count_occurrences(const std::string& s, const std::string& sub)
{
    size_t count = 0;
    size_t pos = 0;
    while ((pos = s.find(sub, pos)) != std::string::npos)
    {
        ++count;
        pos += sub.size();
    }
    return count;
}

int main()
{
    /* Ensure caller's ERROR macro was NOT clobbered by Xlog.h */
    static_assert(ERROR == 0xDEADBEEF, "XLOG_NO_SHORT_MACROS must preserve caller ERROR macro");

    const std::string log_path = make_temp_log_path("xlog_cpp_api_test.log");
    std::remove(log_path.c_str());

    const std::string yaml =
        "appenders:\n"
        "  f:\n"
        "    kind: file\n"
        "    path: \"" + log_path + "\"\n"
        "    append: true\n"
        "    encoder:\n"
        "      pattern: \"{l}|{t}|{m}{n}\"\n"
        "root:\n"
        "  level: trace\n"
        "  appenders:\n"
        "    - f\n";

    {
        Xlog::FlushGuard guard;
        assert(Xlog::init_from_yaml_str(std::string_view(yaml)));
        assert(Xlog::is_initialized());
        assert(Xlog::last_error().empty());

        XLOG_INFO("cpp_basic=%d", 123);
        XLOG_WARN_TARGET("cpp.radar", "cpp_target_msg=%s", "active");
        Xlog::log_raw(Xlog::Level::Error, "cpp_raw_string_view", "cpp.raw", __FILE__, __LINE__);
#ifdef XLOG_HAS_STD_FORMAT
        XLOG_FMT_INFO("cpp20_fmt={}", 2026);
        /* Verify lazy evaluation when level is disabled via reload */
        const std::string warn_yaml =
            "appenders:\n  f:\n    kind: file\n    path: \"" + log_path + "\"\n    append: true\n"
            "    encoder:\n      pattern: \"{l}|{t}|{m}{n}\"\n"
            "root:\n  level: warn\n  appenders:\n    - f\n";
        assert(Xlog::reload_from_yaml_str(warn_yaml));
        int fmt_eval = 0;
        XLOG_FMT_DEBUG("should_not_eval={}", (++fmt_eval, 1));
        assert(fmt_eval == 0);
        assert(Xlog::reload_from_yaml_str(yaml));
#endif

        /* Multithreaded concurrency test for C++ ONCE / SKIPFIRST / THROTTLE / SKIPFIRST_THROTTLE */
        constexpr int kThreads = 8;
        std::vector<std::thread> threads;
        threads.reserve(kThreads);
        for (int t = 0; t < kThreads; ++t)
        {
            threads.emplace_back([t]() {
                XLOG_INFO_ONCE_TARGET("cpp.conc.once", "tid=%d", t);
                XLOG_WARN_SKIPFIRST_TARGET("cpp.conc.skip", "tid=%d", t);
                XLOG_ERROR_THROTTLE_TARGET("cpp.conc.thr", 5000, "tid=%d", t);
                XLOG_DEBUG_SKIPFIRST_THROTTLE_TARGET("cpp.conc.sfthr", 5000, "tid=%d", t);
            });
        }
        for (auto& th : threads)
        {
            th.join();
        }
    } /* FlushGuard flushes automatically here */

    std::string content = read_file(log_path);
    assert(count_occurrences(content, "INFO|Xlog|cpp_basic=123") == 1);
    assert(count_occurrences(content, "WARN|cpp.radar|cpp_target_msg=active") == 1);
    assert(count_occurrences(content, "ERROR|cpp.raw|cpp_raw_string_view") == 1);
    assert(count_occurrences(content, "INFO|cpp.conc.once|") == 1);
    assert(count_occurrences(content, "WARN|cpp.conc.skip|") == 7);
    assert(count_occurrences(content, "ERROR|cpp.conc.thr|") == 1);
    assert(count_occurrences(content, "DEBUG|cpp.conc.sfthr|") == 1);

    std::remove(log_path.c_str());
    std::cout << "C++ API test PASSED (version=" << Xlog::version() << ")\n";
    return 0;
}
