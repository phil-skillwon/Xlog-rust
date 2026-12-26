cmake_minimum_required(VERSION 3.16)
project(XlogCExamples LANGUAGES C CXX)

set(CMAKE_C_STANDARD 11)
set(CMAKE_C_STANDARD_REQUIRED ON)
set(CMAKE_CXX_STANDARD 17)
set(CMAKE_CXX_STANDARD_REQUIRED ON)

# Point XLOG_LIB_DIR to target/release (or dist/c/lib) when configuring directly.
set(XLOG_LIB_DIR "${CMAKE_CURRENT_SOURCE_DIR}/../../target/release" CACHE PATH "Directory containing libXlog.so / libXlog.a")
set(XLOG_INCLUDE_DIR "${CMAKE_CURRENT_SOURCE_DIR}/include")

if(MSVC)
    set(XLOG_SHARED_LINK_TARGET "${XLOG_LIB_DIR}/Xlog.dll.lib")
else()
    set(XLOG_SHARED_LINK_TARGET Xlog)
endif()

add_executable(test_c_shared tests/test_c_api.c)
target_include_directories(test_c_shared PRIVATE "${XLOG_INCLUDE_DIR}")
target_link_directories(test_c_shared PRIVATE "${XLOG_LIB_DIR}")
target_link_libraries(test_c_shared PRIVATE "${XLOG_SHARED_LINK_TARGET}")
set_target_properties(test_c_shared PROPERTIES BUILD_RPATH "${XLOG_LIB_DIR}")

add_executable(test_cpp_shared tests/test_cpp_api.cpp)
target_include_directories(test_cpp_shared PRIVATE "${XLOG_INCLUDE_DIR}")
target_link_directories(test_cpp_shared PRIVATE "${XLOG_LIB_DIR}")
target_link_libraries(test_cpp_shared PRIVATE "${XLOG_SHARED_LINK_TARGET}")
set_target_properties(test_cpp_shared PROPERTIES BUILD_RPATH "${XLOG_LIB_DIR}")
