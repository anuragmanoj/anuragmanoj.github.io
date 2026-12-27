"""Tests for independent HTML, link, SVG, CSS, CSP, WCAG contrast, and browser validators."""
from __future__ import annotations

import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(REPO_ROOT / "benchmarks"))

import browser as browser_mod  # noqa: E402
import validate as validate_mod  # noqa: E402


def _build_real_site(out_dir: Path) -> None:
    res = subprocess.run(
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
            str(out_dir),
        ],
        cwd=str(REPO_ROOT),
        capture_output=True,
        text=True,
        check=False,
    )
    if res.returncode != 0:
        raise AssertionError(f"cargo run build failed: {res.stderr}")


class ValidatorSuiteTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls) -> None:
        cls._tmp = tempfile.TemporaryDirectory(prefix="portfolio-ssg-val-")
        cls.base_dist = Path(cls._tmp.name) / "dist"
        _build_real_site(cls.base_dist)

    @classmethod
    def tearDownClass(cls) -> None:
        cls._tmp.cleanup()

    def _clone_dist(self) -> Path:
        copy_dir = Path(tempfile.mkdtemp(dir=self._tmp.name, prefix="mut-"))
        shutil.rmtree(copy_dir)
        shutil.copytree(self.base_dist, copy_dir)
        return copy_dir

    def test_generated_site_passes_all_static_validators(self) -> None:
        report = validate_mod.validate_site(self.base_dist)
        self.assertTrue(report["ok"], f"Unexpected errors: {report['errors']}")
        self.assertEqual(report["html_pages"], 29)
        self.assertEqual(report["css_files"], 1)
        self.assertEqual(report["svg_files"], 14)
        self.assertGreaterEqual(report["contrast"]["light"]["--text/--bg"], 4.5)
        self.assertGreaterEqual(report["contrast"]["dark"]["--text/--bg"], 4.5)

    def test_wcag_luminance_and_contrast_math(self) -> None:
        self.assertAlmostEqual(validate_mod.relative_luminance("#000000"), 0.0, places=6)
        self.assertAlmostEqual(validate_mod.relative_luminance("#ffffff"), 1.0, places=6)
        self.assertAlmostEqual(validate_mod.contrast_ratio("#000000", "#ffffff"), 21.0, places=4)
        self.assertLess(validate_mod.contrast_ratio("#999999", "#ffffff"), 4.5)

    def test_rejects_inline_style_script_and_csp_order_violations(self) -> None:
        mut = self._clone_dist()
        idx = mut / "index.html"
        html = idx.read_text(encoding="utf-8")
        idx.write_text(html.replace("<main ", '<main style="color:red" '), encoding="utf-8")
        rep = validate_mod.validate_site(mut)
        self.assertFalse(rep["ok"])
        self.assertTrue(any("inline style" in e for e in rep["errors"]))

        mut2 = self._clone_dist()
        idx2 = mut2 / "index.html"
        idx2.write_text(
            idx2.read_text(encoding="utf-8").replace("</body>", "<script>alert(1)</script></body>"),
            encoding="utf-8",
        )
        rep2 = validate_mod.validate_site(mut2)
        self.assertFalse(rep2["ok"])
        self.assertTrue(any("forbidden element <script>" in e for e in rep2["errors"]))

        mut3 = self._clone_dist()
        idx3 = mut3 / "index.html"
        h3 = idx3.read_text(encoding="utf-8")
        csp_line = f'<meta http-equiv="Content-Security-Policy" content="{validate_mod.EXPECTED_CSP}">\n'
        css_line = '<link rel="stylesheet" href="/assets/site.css">\n'
        h3 = h3.replace(csp_line, "").replace(css_line, css_line + csp_line)
        idx3.write_text(h3, encoding="utf-8")
        rep3 = validate_mod.validate_site(mut3)
        self.assertFalse(rep3["ok"])
        self.assertTrue(any("before CSP" in e for e in rep3["errors"]))

    def test_rejects_broken_link_missing_fragment_duplicate_id_and_orphan_page(self) -> None:
        mut = self._clone_dist()
        p = mut / "projects" / "index.html"
        p.write_text(
            p.read_text(encoding="utf-8").replace(
                "</main>", '<p><a href="/missing-page/">Broken link</a></p></main>'
            ),
            encoding="utf-8",
        )
        rep = validate_mod.validate_site(mut)
        self.assertFalse(rep["ok"])
        self.assertTrue(any("broken internal link" in e for e in rep["errors"]))

        mut2 = self._clone_dist()
        p2 = mut2 / "projects" / "index.html"
        p2.write_text(
            p2.read_text(encoding="utf-8").replace(
                "</main>", '<p><a href="/benchmarks/#no-such-anchor">Bad anchor</a></p></main>'
            ),
            encoding="utf-8",
        )
        rep2 = validate_mod.validate_site(mut2)
        self.assertFalse(rep2["ok"])
        self.assertTrue(any("missing fragment #no-such-anchor" in e for e in rep2["errors"]))

        mut3 = self._clone_dist()
        p3 = mut3 / "index.html"
        p3.write_text(
            p3.read_text(encoding="utf-8").replace("</main>", '<div id="hero">Dup</div></main>'),
            encoding="utf-8",
        )
        rep3 = validate_mod.validate_site(mut3)
        self.assertFalse(rep3["ok"])
        self.assertTrue(any("duplicate id `hero`" in e for e in rep3["errors"]))

        mut4 = self._clone_dist()
        orphan = mut4 / "orphan" / "index.html"
        orphan.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(mut4 / "index.html", orphan)
        rep4 = validate_mod.validate_site(mut4)
        self.assertFalse(rep4["ok"])
        self.assertTrue(any("unreachable orphan page: /orphan/" in e for e in rep4["errors"]))

    def test_rejects_skipped_heading_css_import_low_contrast_and_active_svg(self) -> None:
        mut = self._clone_dist()
        p = mut / "index.html"
        p.write_text(
            p.read_text(encoding="utf-8").replace("<h2>", "<h4>").replace("</h2>", "</h4>"),
            encoding="utf-8",
        )
        rep = validate_mod.validate_site(mut)
        self.assertFalse(rep["ok"])
        self.assertTrue(any("skipped heading level" in e for e in rep["errors"]))

        mut2 = self._clone_dist()
        css = mut2 / "assets" / "site.css"
        css.write_text('@import "https://evil.example/a.css";\n' + css.read_text(encoding="utf-8"), encoding="utf-8")
        rep2 = validate_mod.validate_site(mut2)
        self.assertFalse(rep2["ok"])
        self.assertTrue(any("@import" in e for e in rep2["errors"]))

        mut3 = self._clone_dist()
        css3 = mut3 / "assets" / "site.css"
        css3.write_text(
            css3.read_text(encoding="utf-8").replace("--text: #0f172a;", "--text: #cbd5e1;"),
            encoding="utf-8",
        )
        rep3 = validate_mod.validate_site(mut3)
        self.assertFalse(rep3["ok"])
        self.assertTrue(any("light contrast --text" in e for e in rep3["errors"]))

        mut4 = self._clone_dist()
        svg = mut4 / "assets" / "charts" / "benchmarks-speedup.svg"
        svg.write_text(
            svg.read_text(encoding="utf-8").replace("</svg>", "<script>alert(1)</script></svg>"),
            encoding="utf-8",
        )
        rep4 = validate_mod.validate_site(mut4)
        self.assertFalse(rep4["ok"])
        self.assertTrue(any("forbidden active/external SVG tag <script>" in e for e in rep4["errors"]))

    def test_rejects_omitted_head_close_backslash_url_unicode_digits_and_double_slash(self) -> None:
        self.assertFalse(validate_mod.is_valid_internal_href("/foo//"))
        self.assertFalse(validate_mod.is_valid_internal_href("/\\example.com/x"))

        # CSP placed in <body> when </head> is omitted must fail
        mut = self._clone_dist()
        p = mut / "index.html"
        h = p.read_text(encoding="utf-8")
        csp_line = f'<meta http-equiv="Content-Security-Policy" content="{validate_mod.EXPECTED_CSP}">\n'
        h = h.replace(csp_line, "").replace("</head>\n<body>\n", f"<body>\n{csp_line}")
        p.write_text(h, encoding="utf-8")
        rep = validate_mod.validate_site(mut)
        self.assertFalse(rep["ok"])
        self.assertTrue(any("CSP meta tag must be inside <head>" in e for e in rep["errors"]))

        # Backslash subresource URL and Unicode superscript digit in <img> must fail without crashing
        mut2 = self._clone_dist()
        p2 = mut2 / "index.html"
        p2.write_text(
            p2.read_text(encoding="utf-8").replace(
                "</main>",
                '<img src="/\\example.com/evil.svg" alt="Bad" width="²" height="100"></main>',
            ),
            encoding="utf-8",
        )
        rep2 = validate_mod.validate_site(mut2)
        self.assertFalse(rep2["ok"])
        self.assertTrue(any("non-local or invalid <img" in e for e in rep2["errors"]))
        self.assertTrue(any("positive ASCII numeric width" in e for e in rep2["errors"]))

    def test_missing_browser_infrastructure_fails_browser_gate(self) -> None:
        orig_which = shutil.which
        try:
            shutil.which = lambda _name: None  # type: ignore[assignment]
            rep = browser_mod.verify_in_browser(self.base_dist, allow_playwright=False)
            self.assertFalse(rep["ok"])
            self.assertEqual(rep["engine"], "none")
            self.assertTrue(any("Missing browser/WebDriver" in e for e in rep["errors"]))
        finally:
            shutil.which = orig_which


if __name__ == "__main__":
    unittest.main()
