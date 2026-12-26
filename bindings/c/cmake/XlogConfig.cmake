# XlogConfig.cmake — Imported CMake targets for prebuilt Xlog C/C++ distribution
#
# Expected directory layout when distributed (e.g., dist/c/):
#   <prefix>/
#     include/Xlog.h
#     include/Xlog.hpp
#     lib/libXlog.so     (or Xlog.dll / libXlog.dylib)
#     lib/libXlog.a      (or Xlog.lib)
#     cmake/XlogConfig.cmake
#
# Usage in downstream CMakeLists.txt:
#   list(APPEND CMAKE_PREFIX_PATH "/path/to/dist/c/cmake")
#   find_package(Xlog REQUIRED)
#   target_link_libraries(my_app PRIVATE Xlog::shared)   # or Xlog::static

get_filename_component(_XLOG_PREFIX "${CMAKE_CURRENT_LIST_DIR}/.." ABSOLUTE)
set(_XLOG_INCLUDE_DIR "${_XLOG_PREFIX}/include")
set(_XLOG_LIB_DIR "${_XLOG_PREFIX}/lib")

if(WIN32)
    set(_XLOG_SHARED_LIB "${_XLOG_LIB_DIR}/Xlog.dll")
    if(MINGW)
        set(_XLOG_SHARED_IMPLIB "${_XLOG_LIB_DIR}/libXlog.dll.a")
        set(_XLOG_STATIC_LIB "${_XLOG_LIB_DIR}/libXlog.a")
    else()
        set(_XLOG_SHARED_IMPLIB "${_XLOG_LIB_DIR}/Xlog.dll.lib")
        set(_XLOG_STATIC_LIB "${_XLOG_LIB_DIR}/Xlog.lib")
    endif()
elseif(APPLE)
    set(_XLOG_SHARED_LIB "${_XLOG_LIB_DIR}/libXlog.dylib")
    set(_XLOG_STATIC_LIB "${_XLOG_LIB_DIR}/libXlog.a")
else()
    set(_XLOG_SHARED_LIB "${_XLOG_LIB_DIR}/libXlog.so")
    set(_XLOG_STATIC_LIB "${_XLOG_LIB_DIR}/libXlog.a")
endif()

if(EXISTS "${_XLOG_SHARED_LIB}" AND NOT TARGET Xlog::shared)
    add_library(Xlog::shared SHARED IMPORTED)
    set_target_properties(Xlog::shared PROPERTIES
        IMPORTED_LOCATION "${_XLOG_SHARED_LIB}"
        INTERFACE_INCLUDE_DIRECTORIES "${_XLOG_INCLUDE_DIR}"
    )
    if(WIN32 AND EXISTS "${_XLOG_SHARED_IMPLIB}")
        set_target_properties(Xlog::shared PROPERTIES
            IMPORTED_IMPLIB "${_XLOG_SHARED_IMPLIB}"
        )
    endif()
endif()

if(EXISTS "${_XLOG_STATIC_LIB}" AND NOT TARGET Xlog::static)
    add_library(Xlog::static STATIC IMPORTED)
    set_target_properties(Xlog::static PROPERTIES
        IMPORTED_LOCATION "${_XLOG_STATIC_LIB}"
        INTERFACE_INCLUDE_DIRECTORIES "${_XLOG_INCLUDE_DIR}"
        INTERFACE_COMPILE_DEFINITIONS "XLOG_STATIC"
    )
    if(UNIX AND NOT APPLE)
        set_target_properties(Xlog::static PROPERTIES
            INTERFACE_LINK_LIBRARIES "pthread;dl;m;rt"
        )
    elseif(WIN32)
        set_target_properties(Xlog::static PROPERTIES
            INTERFACE_LINK_LIBRARIES "advapi32;bcrypt;cfgmgr32;dbghelp;gdi32;kernel32;msimg32;ntdll;opengl32;synchronization;user32;userenv;winspool;ws2_32"
        )
    endif()
endif()

set(Xlog_FOUND TRUE)
