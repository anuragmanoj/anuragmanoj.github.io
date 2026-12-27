"""Cross-implementation parity tests between Rust portfolio-ssg and pure-Python baseline."""
from __future__ import annotations

import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(REPO_ROOT / "benchmarks"))
sys.path.insert(0, str(REPO_ROOT / "benchmarks" / "fixtures"))

import bench as bench_mod  # noqa: E402
import generator as fixture_gen  # noqa: E402
import pygen as pygen_mod  # noqa: E402


class ParityTests(unittest.TestCase):
    def test_rust_and_python_produce_byte_identical_real_site(self) -> None:
        with tempfile.TemporaryDirectory(prefix="ssg-parity-real-") as td:
            root = Path(td).resolve()
            out_rs = root / "rs"
            out_py = root / "py"
            subprocess.run(
                [
                    "cargo",
                    "run",
                    "--quiet",
                    "--",
                    "build",
                    "--input",
                    str(REPO_ROOT / "content"),
                    "--assets",
                    str(REPO_ROOT / "assets"),
                    "--output",
                    str(out_rs),
                ],
                cwd=str(REPO_ROOT),
                check=True,
            )
            pygen_mod.build_site(REPO_ROOT / "content", REPO_ROOT / "assets", out_py)
            ok, msg = bench_mod._compare_dirs(out_rs, out_py)
            self.assertTrue(ok, msg)

    def test_rust_and_python_produce_byte_identical_synthetic_site(self) -> None:
        with tempfile.TemporaryDirectory(prefix="ssg-parity-syn-") as td:
            root = Path(td).resolve()
            fixture_gen.generate_synthetic_workload(10, root, REPO_ROOT / "assets" / "site.css")
            out_rs = root / "rs"
            out_py = root / "py"
            subprocess.run(
                [
                    "cargo",
                    "run",
                    "--quiet",
                    "--",
                    "build",
                    "--input",
                    str(root / "content"),
                    "--assets",
                    str(root / "assets"),
                    "--output",
                    str(out_rs),
                ],
                cwd=str(REPO_ROOT),
                check=True,
            )
            pygen_mod.build_site(root / "content", root / "assets", out_py)
            ok, msg = bench_mod._compare_dirs(out_rs, out_py)
            self.assertTrue(ok, msg)

    def test_compare_dirs_rejects_missing_and_empty_directories(self) -> None:
        with tempfile.TemporaryDirectory(prefix="ssg-empty-") as td:
            root = Path(td)
            empty_a = root / "a"
            empty_b = root / "b"
            empty_a.mkdir()
            empty_b.mkdir()
            ok_empty, _ = bench_mod._compare_dirs(empty_a, empty_b)
            self.assertFalse(ok_empty)
            ok_missing, _ = bench_mod._compare_dirs(root / "missing1", root / "missing2")
            self.assertFalse(ok_missing)

    def test_pygen_rejects_crlf_bare_cr_underscore_float_and_invalid_bool(self) -> None:
        with self.assertRaises(ValueError):
            pygen_mod._parse_f64("1_000")
        with self.assertRaises(ValueError):
            pygen_mod._parse_bool("yes")
        with tempfile.TemporaryDirectory(prefix="ssg-py-crlf-") as td:
            p = Path(td) / "site.tsv"
            p.write_bytes(b"a\tb\r\n1\t2\r\n")
            raw = pygen_mod._read_regular_utf8(p)
            with self.assertRaises(ValueError):
                pygen_mod.parse_tsv("site.tsv", raw, ["a", "b"])
            p.write_bytes(b"a\tb\r1\t2\r")
            raw_cr = pygen_mod._read_regular_utf8(p)
            with self.assertRaises(ValueError):
                pygen_mod.parse_tsv("site.tsv", raw_cr, ["a", "b"])


if __name__ == "__main__":
    unittest.main()
