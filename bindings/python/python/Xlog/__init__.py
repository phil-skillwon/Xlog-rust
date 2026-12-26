"""Xlog — ROS2-style frequency-controlled logging library powered by Rust log4rs."""

from __future__ import annotations

import logging
import os
import sys
from collections.abc import Mapping
from typing import Any, Callable, Optional, Union

from . import _native
from ._native import (
    LEVEL_DEBUG,
    LEVEL_ERROR,
    LEVEL_INFO,
    LEVEL_OFF,
    LEVEL_TRACE,
    LEVEL_WARN,
    Once,
    SkipFirst,
    SkipFirstThrottle,
    Throttle,
    flush,
    is_enabled,
    is_initialized,
    reset_callsites,
    version,
)

__version__: str = version()

_KIND_ONCE: int = _native.KIND_ONCE
_KIND_SKIPFIRST: int = _native.KIND_SKIPFIRST
_KIND_THROTTLE: int = _native.KIND_THROTTLE
_KIND_SKIPFIRST_THROTTLE: int = _native.KIND_SKIPFIRST_THROTTLE

_getframe: Any = getattr(sys, "_getframe", None)
_max_level_allows = _native.max_level_allows
_is_enabled = _native.is_enabled
_log_raw = _native.log_raw
_should_log_frame = _native.should_log_frame
_should_log_key = _native.should_log_key

MessageLike = Union[str, Callable[[], Any], Any]
PathLike = Union[str, os.PathLike[str]]


def init_file(path: PathLike) -> None:
    """Initialize global Xlog logger from a log4rs configuration file."""
    _native.init_file(os.fspath(path))


def init_from_yaml_str(yaml_str: str) -> None:
    """Initialize global Xlog logger from a YAML configuration string."""
    _native.init_from_yaml_str(yaml_str)


def reload_file(path: PathLike) -> None:
    """Atomically reload global Xlog configuration from a file at runtime."""
    _native.reload_file(os.fspath(path))


def reload_from_yaml_str(yaml_str: str) -> None:
    """Atomically reload global Xlog configuration from a YAML string at runtime."""
    _native.reload_from_yaml_str(yaml_str)


def _format_message(msg: MessageLike, args: tuple[Any, ...]) -> str:
    if callable(msg):
        msg = msg()
    if args:
        fmt_args: Any = args[0] if len(args) == 1 and isinstance(args[0], Mapping) and args[0] else args
        try:
            return str(msg) % fmt_args
        except (TypeError, ValueError, KeyError):
            return " ".join((str(msg), *(str(a) for a in args)))
    return msg if isinstance(msg, str) else str(msg)


def _safe_lineno(lineno: Any) -> Optional[int]:
    if isinstance(lineno, int) and 0 < lineno <= 0xFFFF_FFFF:
        return lineno
    return None


def _emit_basic(
    level: int,
    msg: MessageLike,
    args: tuple[Any, ...],
    *,
    target: Optional[str] = None,
    stacklevel: int = 1,
) -> None:
    if not _max_level_allows(level):
        return
    depth = 2 if stacklevel <= 1 else 1 + stacklevel
    if target is not None:
        if not _is_enabled(level, target):
            return
        if _getframe is not None:
            try:
                frame = _getframe(depth)
                filename = frame.f_code.co_filename
                lineno = _safe_lineno(frame.f_lineno)
            except ValueError:
                filename = "<unknown>"
                lineno = None
        else:
            filename = "<unknown>"
            lineno = None
        _log_raw(level, _format_message(msg, args), target, filename, lineno)
        return

    frame = None
    if _getframe is not None:
        try:
            frame = _getframe(depth)
        except ValueError:
            frame = None

    if frame is not None:
        module_name = frame.f_globals.get("__name__")
        mod = module_name if isinstance(module_name, str) and module_name else "Xlog"
        if not _is_enabled(level, mod):
            return
        # 仅在确认输出时读取 co_filename / f_lineno（避免 CPython 3.11+ co_linetable 解码开销）
        _log_raw(
            level,
            _format_message(msg, args),
            mod,
            frame.f_code.co_filename,
            _safe_lineno(frame.f_lineno),
        )
        return

    if not _is_enabled(level, "Xlog"):
        return
    _log_raw(level, _format_message(msg, args), "Xlog", "<unknown>", None)


def _emit_gated(
    kind: int,
    level: int,
    period_ms: int,
    msg: MessageLike,
    args: tuple[Any, ...],
    *,
    target: Optional[str] = None,
    key: Optional[str] = None,
    stacklevel: int = 1,
) -> None:
    if period_ms < 0:
        raise ValueError("period_ms must be non-negative")
    if not _max_level_allows(level):
        return

    if key is not None:
        eff_target = "Xlog" if target is None else target
        if _should_log_key(kind, level, key, period_ms, eff_target):
            _log_raw(level, _format_message(msg, args), eff_target, None, None)
        return

    frame = None
    if _getframe is not None:
        try:
            frame = _getframe(2 if stacklevel <= 1 else 1 + stacklevel)
        except ValueError:
            frame = None

    if frame is None:
        eff_target = "Xlog" if target is None else target
        if _should_log_frame(kind, level, 0, 0, 0, period_ms, eff_target):
            _log_raw(level, _format_message(msg, args), eff_target, "<unknown>", None)
        return

    code = frame.f_code
    if target is None:
        module_name = frame.f_globals.get("__name__")
        eff_target = module_name if isinstance(module_name, str) and module_name else "Xlog"
    else:
        eff_target = target

    # 热路径仅传递纯整数 (id(code), co_firstlineno, f_lasti)：零字符串哈希、零 f_lineno 解码、区分同行多 lambda
    if _should_log_frame(
        kind,
        level,
        id(code),
        code.co_firstlineno,
        frame.f_lasti,
        period_ms,
        eff_target,
    ):
        _log_raw(
            level,
            _format_message(msg, args),
            eff_target,
            code.co_filename,
            _safe_lineno(frame.f_lineno),
        )


# =============================================================================
# TRACE
# =============================================================================


def trace(msg: MessageLike, *args: Any, target: Optional[str] = None, stacklevel: int = 1) -> None:
    _emit_basic(LEVEL_TRACE, msg, args, target=target, stacklevel=stacklevel)


def trace_once(
    msg: MessageLike,
    *args: Any,
    target: Optional[str] = None,
    key: Optional[str] = None,
    stacklevel: int = 1,
) -> None:
    _emit_gated(_KIND_ONCE, LEVEL_TRACE, 0, msg, args, target=target, key=key, stacklevel=stacklevel)


def trace_skipfirst(
    msg: MessageLike,
    *args: Any,
    target: Optional[str] = None,
    key: Optional[str] = None,
    stacklevel: int = 1,
) -> None:
    _emit_gated(_KIND_SKIPFIRST, LEVEL_TRACE, 0, msg, args, target=target, key=key, stacklevel=stacklevel)


def trace_throttle(
    period_ms: int,
    msg: MessageLike,
    *args: Any,
    target: Optional[str] = None,
    key: Optional[str] = None,
    stacklevel: int = 1,
) -> None:
    _emit_gated(_KIND_THROTTLE, LEVEL_TRACE, period_ms, msg, args, target=target, key=key, stacklevel=stacklevel)


def trace_skipfirst_throttle(
    period_ms: int,
    msg: MessageLike,
    *args: Any,
    target: Optional[str] = None,
    key: Optional[str] = None,
    stacklevel: int = 1,
) -> None:
    _emit_gated(
        _KIND_SKIPFIRST_THROTTLE,
        LEVEL_TRACE,
        period_ms,
        msg,
        args,
        target=target,
        key=key,
        stacklevel=stacklevel,
    )


# =============================================================================
# DEBUG
# =============================================================================


def debug(msg: MessageLike, *args: Any, target: Optional[str] = None, stacklevel: int = 1) -> None:
    _emit_basic(LEVEL_DEBUG, msg, args, target=target, stacklevel=stacklevel)


def debug_once(
    msg: MessageLike,
    *args: Any,
    target: Optional[str] = None,
    key: Optional[str] = None,
    stacklevel: int = 1,
) -> None:
    _emit_gated(_KIND_ONCE, LEVEL_DEBUG, 0, msg, args, target=target, key=key, stacklevel=stacklevel)


def debug_skipfirst(
    msg: MessageLike,
    *args: Any,
    target: Optional[str] = None,
    key: Optional[str] = None,
    stacklevel: int = 1,
) -> None:
    _emit_gated(_KIND_SKIPFIRST, LEVEL_DEBUG, 0, msg, args, target=target, key=key, stacklevel=stacklevel)


def debug_throttle(
    period_ms: int,
    msg: MessageLike,
    *args: Any,
    target: Optional[str] = None,
    key: Optional[str] = None,
    stacklevel: int = 1,
) -> None:
    _emit_gated(_KIND_THROTTLE, LEVEL_DEBUG, period_ms, msg, args, target=target, key=key, stacklevel=stacklevel)


def debug_skipfirst_throttle(
    period_ms: int,
    msg: MessageLike,
    *args: Any,
    target: Optional[str] = None,
    key: Optional[str] = None,
    stacklevel: int = 1,
) -> None:
    _emit_gated(
        _KIND_SKIPFIRST_THROTTLE,
        LEVEL_DEBUG,
        period_ms,
        msg,
        args,
        target=target,
        key=key,
        stacklevel=stacklevel,
    )


# =============================================================================
# INFO
# =============================================================================


def info(msg: MessageLike, *args: Any, target: Optional[str] = None, stacklevel: int = 1) -> None:
    _emit_basic(LEVEL_INFO, msg, args, target=target, stacklevel=stacklevel)


def info_once(
    msg: MessageLike,
    *args: Any,
    target: Optional[str] = None,
    key: Optional[str] = None,
    stacklevel: int = 1,
) -> None:
    _emit_gated(_KIND_ONCE, LEVEL_INFO, 0, msg, args, target=target, key=key, stacklevel=stacklevel)


def info_skipfirst(
    msg: MessageLike,
    *args: Any,
    target: Optional[str] = None,
    key: Optional[str] = None,
    stacklevel: int = 1,
) -> None:
    _emit_gated(_KIND_SKIPFIRST, LEVEL_INFO, 0, msg, args, target=target, key=key, stacklevel=stacklevel)


def info_throttle(
    period_ms: int,
    msg: MessageLike,
    *args: Any,
    target: Optional[str] = None,
    key: Optional[str] = None,
    stacklevel: int = 1,
) -> None:
    _emit_gated(_KIND_THROTTLE, LEVEL_INFO, period_ms, msg, args, target=target, key=key, stacklevel=stacklevel)


def info_skipfirst_throttle(
    period_ms: int,
    msg: MessageLike,
    *args: Any,
    target: Optional[str] = None,
    key: Optional[str] = None,
    stacklevel: int = 1,
) -> None:
    _emit_gated(
        _KIND_SKIPFIRST_THROTTLE,
        LEVEL_INFO,
        period_ms,
        msg,
        args,
        target=target,
        key=key,
        stacklevel=stacklevel,
    )


# =============================================================================
# WARN / WARNING
# =============================================================================


def warn(msg: MessageLike, *args: Any, target: Optional[str] = None, stacklevel: int = 1) -> None:
    _emit_basic(LEVEL_WARN, msg, args, target=target, stacklevel=stacklevel)


def warn_once(
    msg: MessageLike,
    *args: Any,
    target: Optional[str] = None,
    key: Optional[str] = None,
    stacklevel: int = 1,
) -> None:
    _emit_gated(_KIND_ONCE, LEVEL_WARN, 0, msg, args, target=target, key=key, stacklevel=stacklevel)


def warn_skipfirst(
    msg: MessageLike,
    *args: Any,
    target: Optional[str] = None,
    key: Optional[str] = None,
    stacklevel: int = 1,
) -> None:
    _emit_gated(_KIND_SKIPFIRST, LEVEL_WARN, 0, msg, args, target=target, key=key, stacklevel=stacklevel)


def warn_throttle(
    period_ms: int,
    msg: MessageLike,
    *args: Any,
    target: Optional[str] = None,
    key: Optional[str] = None,
    stacklevel: int = 1,
) -> None:
    _emit_gated(_KIND_THROTTLE, LEVEL_WARN, period_ms, msg, args, target=target, key=key, stacklevel=stacklevel)


def warn_skipfirst_throttle(
    period_ms: int,
    msg: MessageLike,
    *args: Any,
    target: Optional[str] = None,
    key: Optional[str] = None,
    stacklevel: int = 1,
) -> None:
    _emit_gated(
        _KIND_SKIPFIRST_THROTTLE,
        LEVEL_WARN,
        period_ms,
        msg,
        args,
        target=target,
        key=key,
        stacklevel=stacklevel,
    )


warning = warn
warning_once = warn_once
warning_skipfirst = warn_skipfirst
warning_throttle = warn_throttle
warning_skipfirst_throttle = warn_skipfirst_throttle


# =============================================================================
# ERROR
# =============================================================================


def error(msg: MessageLike, *args: Any, target: Optional[str] = None, stacklevel: int = 1) -> None:
    _emit_basic(LEVEL_ERROR, msg, args, target=target, stacklevel=stacklevel)


def error_once(
    msg: MessageLike,
    *args: Any,
    target: Optional[str] = None,
    key: Optional[str] = None,
    stacklevel: int = 1,
) -> None:
    _emit_gated(_KIND_ONCE, LEVEL_ERROR, 0, msg, args, target=target, key=key, stacklevel=stacklevel)


def error_skipfirst(
    msg: MessageLike,
    *args: Any,
    target: Optional[str] = None,
    key: Optional[str] = None,
    stacklevel: int = 1,
) -> None:
    _emit_gated(_KIND_SKIPFIRST, LEVEL_ERROR, 0, msg, args, target=target, key=key, stacklevel=stacklevel)


def error_throttle(
    period_ms: int,
    msg: MessageLike,
    *args: Any,
    target: Optional[str] = None,
    key: Optional[str] = None,
    stacklevel: int = 1,
) -> None:
    _emit_gated(_KIND_THROTTLE, LEVEL_ERROR, period_ms, msg, args, target=target, key=key, stacklevel=stacklevel)


def error_skipfirst_throttle(
    period_ms: int,
    msg: MessageLike,
    *args: Any,
    target: Optional[str] = None,
    key: Optional[str] = None,
    stacklevel: int = 1,
) -> None:
    _emit_gated(
        _KIND_SKIPFIRST_THROTTLE,
        LEVEL_ERROR,
        period_ms,
        msg,
        args,
        target=target,
        key=key,
        stacklevel=stacklevel,
    )


# =============================================================================
# Uppercase ROS2-Style Aliases (aligned with Rust & C/C++ macros)
# =============================================================================

TRACE = trace
TRACE_ONCE = trace_once
TRACE_SKIPFIRST = trace_skipfirst
TRACE_THROTTLE = trace_throttle
TRACE_SKIPFIRST_THROTTLE = trace_skipfirst_throttle

DEBUG = debug
DEBUG_ONCE = debug_once
DEBUG_SKIPFIRST = debug_skipfirst
DEBUG_THROTTLE = debug_throttle
DEBUG_SKIPFIRST_THROTTLE = debug_skipfirst_throttle

INFO = info
INFO_ONCE = info_once
INFO_SKIPFIRST = info_skipfirst
INFO_THROTTLE = info_throttle
INFO_SKIPFIRST_THROTTLE = info_skipfirst_throttle

WARN = warn
WARN_ONCE = warn_once
WARN_SKIPFIRST = warn_skipfirst
WARN_THROTTLE = warn_throttle
WARN_SKIPFIRST_THROTTLE = warn_skipfirst_throttle

ERROR = error
ERROR_ONCE = error_once
ERROR_SKIPFIRST = error_skipfirst
ERROR_THROTTLE = error_throttle
ERROR_SKIPFIRST_THROTTLE = error_skipfirst_throttle


# =============================================================================
# Standard Library logging.Handler Bridge
# =============================================================================


def _py_level_to_xlog(levelno: int) -> int:
    if levelno >= logging.ERROR:
        return LEVEL_ERROR
    if levelno >= logging.WARNING:
        return LEVEL_WARN
    if levelno >= logging.INFO:
        return LEVEL_INFO
    if levelno >= logging.DEBUG:
        return LEVEL_DEBUG
    return LEVEL_TRACE


class XlogHandler(logging.Handler):
    """Bridge Python standard library `logging` records into Rust `log4rs` via Xlog."""

    def emit(self, record: logging.LogRecord) -> None:
        try:
            xlog_lvl = _py_level_to_xlog(record.levelno)
            if not _max_level_allows(xlog_lvl):
                return
            target = record.name or "Xlog"
            if not _is_enabled(xlog_lvl, target):
                return
            msg = self.format(record)
            _log_raw(xlog_lvl, msg, target, record.pathname, _safe_lineno(record.lineno))
        except Exception:
            self.handleError(record)

    def flush(self) -> None:
        flush()


def install_stdlib_bridge(
    level: int = logging.NOTSET,
    logger: Optional[logging.Logger] = None,
    fmt: Optional[str] = None,
    replace_handlers: bool = False,
) -> XlogHandler:
    """Attach an `XlogHandler` to a Python stdlib logger (defaults to root logger)."""
    target_logger = logging.getLogger() if logger is None else logger
    handler = XlogHandler(level=level)
    if fmt is not None:
        handler.setFormatter(logging.Formatter(fmt))
    if replace_handlers:
        for existing in list(target_logger.handlers):
            target_logger.removeHandler(existing)
    target_logger.addHandler(handler)
    if level != logging.NOTSET and (target_logger.level == logging.NOTSET or target_logger.level > level):
        target_logger.setLevel(level)
    return handler


__all__ = [
    "__version__",
    "LEVEL_OFF",
    "LEVEL_ERROR",
    "LEVEL_WARN",
    "LEVEL_INFO",
    "LEVEL_DEBUG",
    "LEVEL_TRACE",
    "version",
    "init_file",
    "init_from_yaml_str",
    "reload_file",
    "reload_from_yaml_str",
    "flush",
    "is_initialized",
    "is_enabled",
    "reset_callsites",
    "Once",
    "SkipFirst",
    "Throttle",
    "SkipFirstThrottle",
    "XlogHandler",
    "install_stdlib_bridge",
    "trace",
    "trace_once",
    "trace_skipfirst",
    "trace_throttle",
    "trace_skipfirst_throttle",
    "debug",
    "debug_once",
    "debug_skipfirst",
    "debug_throttle",
    "debug_skipfirst_throttle",
    "info",
    "info_once",
    "info_skipfirst",
    "info_throttle",
    "info_skipfirst_throttle",
    "warn",
    "warn_once",
    "warn_skipfirst",
    "warn_throttle",
    "warn_skipfirst_throttle",
    "warning",
    "warning_once",
    "warning_skipfirst",
    "warning_throttle",
    "warning_skipfirst_throttle",
    "error",
    "error_once",
    "error_skipfirst",
    "error_throttle",
    "error_skipfirst_throttle",
    "TRACE",
    "TRACE_ONCE",
    "TRACE_SKIPFIRST",
    "TRACE_THROTTLE",
    "TRACE_SKIPFIRST_THROTTLE",
    "DEBUG",
    "DEBUG_ONCE",
    "DEBUG_SKIPFIRST",
    "DEBUG_THROTTLE",
    "DEBUG_SKIPFIRST_THROTTLE",
    "INFO",
    "INFO_ONCE",
    "INFO_SKIPFIRST",
    "INFO_THROTTLE",
    "INFO_SKIPFIRST_THROTTLE",
    "WARN",
    "WARN_ONCE",
    "WARN_SKIPFIRST",
    "WARN_THROTTLE",
    "WARN_SKIPFIRST_THROTTLE",
    "ERROR",
    "ERROR_ONCE",
    "ERROR_SKIPFIRST",
    "ERROR_THROTTLE",
    "ERROR_SKIPFIRST_THROTTLE",
]
