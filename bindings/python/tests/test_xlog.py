"""End-to-end tests for Xlog Python wheel (PyO3 abi3-py39)."""

from __future__ import annotations

import logging
import os
import tempfile
import threading
import time
import unittest

import Xlog


def make_yaml(log_path: str, level: str = "info") -> str:
    escaped = log_path.replace("\\", "\\\\")
    return f"""
appenders:
  file_out:
    kind: file
    path: "{escaped}"
    append: true
    encoder:
      pattern: "{{l}}|{{t}}|{{f}}:{{L}}|{{m}}{{n}}"
root:
  level: {level}
  appenders:
    - file_out
"""


class TestXlogPython(unittest.TestCase):
    @classmethod
    def setUpClass(cls) -> None:
        cls._tmpdir = tempfile.TemporaryDirectory(prefix="xlog_py_test_")
        cls.log_path = os.path.join(cls._tmpdir.name, "xlog_py.log")
        assert not Xlog.is_initialized()
        Xlog.init_from_yaml_str(make_yaml(cls.log_path, "trace"))
        assert Xlog.is_initialized()

    @classmethod
    def tearDownClass(cls) -> None:
        Xlog.flush()
        cls._tmpdir.cleanup()

    def setUp(self) -> None:
        Xlog.reset_callsites()
        Xlog.reload_from_yaml_str(make_yaml(self.log_path, "trace"))
        with open(self.log_path, "w", encoding="utf-8"):
            pass

    def _read_log(self) -> str:
        Xlog.flush()
        with open(self.log_path, "r", encoding="utf-8") as fh:
            return fh.read()

    def test_01_duplicate_init_fails_without_corrupting_level(self) -> None:
        Xlog.reload_from_yaml_str(make_yaml(self.log_path, "info"))
        self.assertTrue(Xlog.is_enabled(Xlog.LEVEL_INFO))
        self.assertFalse(Xlog.is_enabled(Xlog.LEVEL_DEBUG))
        with self.assertRaises(RuntimeError):
            Xlog.init_from_yaml_str(make_yaml(self.log_path, "error"))
        # Must remain Info!
        self.assertTrue(Xlog.is_enabled(Xlog.LEVEL_INFO))
        self.assertFalse(Xlog.is_enabled(Xlog.LEVEL_DEBUG))

    def test_02_basic_levels_and_uppercase_aliases(self) -> None:
        Xlog.trace("t=%d", 1)
        Xlog.debug("d=%d", 2)
        Xlog.info("i=%d", 3)
        Xlog.warn("w=%d", 4)
        Xlog.warning("w2=%d", 5)
        Xlog.error("e=%d", 6, target="py.net")
        Xlog.INFO("upper_info=%s", "ok")

        content = self._read_log()
        self.assertIn("TRACE|", content)
        self.assertIn("t=1", content)
        self.assertIn("DEBUG|", content)
        self.assertIn("INFO|", content)
        self.assertIn("WARN|", content)
        self.assertIn("w2=5", content)
        self.assertIn("ERROR|py.net|", content)
        self.assertIn("upper_info=ok", content)
        self.assertIn("test_xlog.py:", content)

    def test_03_ros2_frequency_controls_same_line_and_lazy_eval(self) -> None:
        lazy_once_calls = 0
        lazy_thr_calls = 0

        def make_once_msg() -> str:
            nonlocal lazy_once_calls
            lazy_once_calls += 1
            return f"lazy_once_{lazy_once_calls}"

        def make_thr_msg() -> str:
            nonlocal lazy_thr_calls
            lazy_thr_calls += 1
            return f"lazy_thr_{lazy_thr_calls}"

        for i in range(6):
            Xlog.info_once(make_once_msg)
            Xlog.warn_skipfirst("py_sf=%d", i)
            Xlog.error_throttle(60, make_thr_msg)
            Xlog.debug_skipfirst_throttle(60, "py_sfthr=%d", i)
            # Two calls on the SAME line must remain independent via f_lasti!
            Xlog.INFO_ONCE("same_left=%d", i); Xlog.INFO_ONCE("same_right=%d", i)

        self.assertEqual(lazy_once_calls, 1)
        self.assertEqual(lazy_thr_calls, 1)

        time.sleep(0.075)
        Xlog.error_throttle(60, "wave2_separate_site")

        content = self._read_log()
        self.assertEqual(content.count("lazy_once_"), 1)
        self.assertEqual(content.count("py_sf="), 5)
        self.assertNotIn("py_sf=0", content)
        self.assertIn("py_sf=1", content)
        self.assertEqual(content.count("lazy_thr_"), 1)
        self.assertEqual(content.count("py_sfthr="), 1)
        self.assertIn("py_sfthr=1", content)
        self.assertIn("same_left=0", content)
        self.assertIn("same_right=0", content)
        self.assertNotIn("same_left=1", content)
        self.assertNotIn("same_right=1", content)

    def test_04_explicit_key_and_reusable_native_gates(self) -> None:
        for i in range(5):
            Xlog.info_throttle(5000, "keyed=%d", i, key="sensor.loop", target="py.sensor")

        once_gate = Xlog.Once()
        sf_gate = Xlog.SkipFirst()
        thr_gate = Xlog.Throttle(50)
        sfthr_gate = Xlog.SkipFirstThrottle(50)

        self.assertTrue(once_gate.should_log(Xlog.LEVEL_INFO))
        self.assertFalse(once_gate.should_log(Xlog.LEVEL_INFO))
        once_gate.reset()
        self.assertTrue(once_gate.should_log(Xlog.LEVEL_INFO))

        self.assertFalse(sf_gate.should_log(Xlog.LEVEL_INFO))
        self.assertTrue(sf_gate.should_log(Xlog.LEVEL_INFO))

        self.assertEqual(thr_gate.period_ms, 50)
        self.assertTrue(thr_gate.should_log(Xlog.LEVEL_INFO))
        self.assertFalse(thr_gate.should_log(Xlog.LEVEL_INFO))
        time.sleep(0.065)
        self.assertTrue(thr_gate.should_log(Xlog.LEVEL_INFO))

        self.assertFalse(sfthr_gate.should_log(Xlog.LEVEL_INFO))
        self.assertTrue(sfthr_gate.should_log(Xlog.LEVEL_INFO))
        self.assertFalse(sfthr_gate.should_log(Xlog.LEVEL_INFO))

        content = self._read_log()
        self.assertEqual(content.count("INFO|py.sensor|"), 1)
        self.assertIn("keyed=0", content)

    def test_05_multithreaded_strict_counts(self) -> None:
        threads_n = 8
        barrier = threading.Barrier(threads_n)

        def worker(tid: int) -> None:
            barrier.wait()
            Xlog.info_once("mt_once=%d", tid, target="py.mt.once")
            Xlog.warn_skipfirst("mt_sf=%d", tid, target="py.mt.sf")
            Xlog.error_throttle(5000, "mt_thr=%d", tid, target="py.mt.thr")
            Xlog.debug_skipfirst_throttle(5000, "mt_sfthr=%d", tid, target="py.mt.sfthr")

        threads = [threading.Thread(target=worker, args=(t,)) for t in range(threads_n)]
        for th in threads:
            th.start()
        for th in threads:
            th.join()

        content = self._read_log()
        self.assertEqual(content.count("INFO|py.mt.once|"), 1)
        self.assertEqual(content.count("WARN|py.mt.sf|"), threads_n - 1)
        self.assertEqual(content.count("ERROR|py.mt.thr|"), 1)
        self.assertEqual(content.count("DEBUG|py.mt.sfthr|"), 1)

    def test_06_stdlib_logging_bridge_and_reload_file(self) -> None:
        py_logger = logging.getLogger("thirdparty.demo")
        py_logger.propagate = False
        handler = Xlog.install_stdlib_bridge(level=logging.INFO, logger=py_logger, replace_handlers=True)
        try:
            py_logger.debug("stdlib_debug_dropped")
            py_logger.info("stdlib_info_routed %s", "yes")
            py_logger.error("stdlib_error_routed")
        finally:
            py_logger.removeHandler(handler)

        yaml_path = os.path.join(self._tmpdir.name, "reload_err.yaml")
        with open(yaml_path, "w", encoding="utf-8") as fh:
            fh.write(make_yaml(self.log_path, "error"))
        Xlog.reload_file(yaml_path)
        self.assertFalse(Xlog.is_enabled(Xlog.LEVEL_WARN))
        self.assertTrue(Xlog.is_enabled(Xlog.LEVEL_ERROR))

        content = self._read_log()
        self.assertNotIn("stdlib_debug_dropped", content)
        self.assertIn("INFO|thirdparty.demo|", content)
        self.assertIn("stdlib_info_routed yes", content)
        self.assertIn("ERROR|thirdparty.demo|", content)

    def test_07_dict_formatting_invalid_fmt_fallback_negative_period_and_stacklevel(self) -> None:
        # 1) Single-dict % formatting (matching Python stdlib logging)
        Xlog.info("user=%(name)s id=%(id)d", {"name": "alice", "id": 7})
        # 2) Malformed % format string or missing dict key must fall back gracefully
        Xlog.info("100% done: %s", "ok")
        Xlog.info("missing=%(absent)s", {"present": 1})

        # 3) Negative period_ms must raise ValueError even when level is disabled
        Xlog.reload_from_yaml_str(make_yaml(self.log_path, "error"))
        with self.assertRaises(ValueError):
            Xlog.debug_throttle(-10, "invalid negative period")
        Xlog.reload_from_yaml_str(make_yaml(self.log_path, "trace"))

        # 4) stacklevel=2 distinguishes two separate caller lines through the same wrapper helper
        def log_helper(msg: str) -> None:
            Xlog.info_once(msg, stacklevel=2)

        for _ in range(3):
            log_helper("helper_site_a")
            log_helper("helper_site_b")

        # 5) Two distinct lambdas on the SAME line must remain independent (via id(code))
        fn_a = lambda: Xlog.info_once("same_line_lambda_a"); fn_b = lambda: Xlog.info_once("same_line_lambda_b")
        for _ in range(3):
            fn_a()
            fn_b()

        # 6) XlogHandler must handle synthetic LogRecord with negative/None lineno cleanly
        handler = Xlog.XlogHandler()
        rec = logging.LogRecord("synthetic.mod", logging.INFO, "synth.py", -1, "neg_lineno_ok", (), None)
        handler.emit(rec)

        content = self._read_log()
        self.assertIn("user=alice id=7", content)
        self.assertIn("100% done: %s ok", content)
        self.assertEqual(content.count("helper_site_a"), 1)
        self.assertEqual(content.count("helper_site_b"), 1)
        self.assertEqual(content.count("same_line_lambda_a"), 1)
        self.assertEqual(content.count("same_line_lambda_b"), 1)
        self.assertIn("neg_lineno_ok", content)


if __name__ == "__main__":
    unittest.main(verbosity=2)
