#!/usr/bin/env python3
"""Independent pure-Python standard-library static site generator matching portfolio-ssg."""
from __future__ import annotations

import argparse
import math
import os
import shutil
from collections import deque
from dataclasses import dataclass
from pathlib import Path

STRICT_META_CSP = (
    "default-src 'none'; style-src 'self'; img-src 'self'; "
    "base-uri 'none'; form-action 'none'; object-src 'none'"
)
MAX_SLUG_BYTES = 64
MAX_CHART_BARS = 32
SVG_WIDTH = 720
BAR_MAX_WIDTH = 340.0
TOP_PAD = 56
ROW_HEIGHT = 34
BOTTOM_PAD = 24
MAX_TITLE_CHARS = 60
MAX_LABEL_CHARS = 24
MAX_VALUE_CHARS = 14
BENCHMARKS_CHART_ROUTE = "/assets/charts/benchmarks-speedup.svg"
BENCHMARKS_CHART_REL = "assets/charts/benchmarks-speedup.svg"

SITE_HEADERS = ["title", "tagline", "author", "description", "base_url", "github_url"]
NAV_HEADERS = ["order", "label", "href", "external"]
PROJECT_HEADERS = [
    "order",
    "slug",
    "title",
    "category",
    "visibility",
    "repo_name",
    "summary",
    "description",
    "repo_url",
]
STUDY_HEADERS = [
    "order",
    "project_slug",
    "title",
    "methodology",
    "limitations",
    "figure_title",
    "figure_caption",
]
MEASUREMENT_HEADERS = [
    "order",
    "id",
    "project_slug",
    "metric",
    "value",
    "unit",
    "workload",
    "environment",
    "command",
    "evidence",
]
ASSET_HEADERS = ["path", "media_type", "alt_text"]


@dataclass(frozen=True)
class SiteMeta:
    title: str
    tagline: str
    author: str
    description: str
    base_url: str
    github_url: str


@dataclass(frozen=True)
class NavItem:
    order: int
    label: str
    href: str
    external: bool


@dataclass(frozen=True)
class Project:
    order: int
    slug: str
    title: str
    category: str
    visibility: str
    repo_name: str
    summary: str
    description: str
    repo_url: str | None


@dataclass(frozen=True)
class Study:
    order: int
    project_slug: str
    title: str
    methodology: str
    limitations: str
    figure_title: str | None
    figure_caption: str | None


@dataclass(frozen=True)
class Measurement:
    order: int
    id: str
    project_slug: str
    metric: str
    value: float
    unit: str
    workload: str
    environment: str
    command: str
    evidence: str


@dataclass(frozen=True)
class Asset:
    path: str
    media_type: str
    alt_text: str


@dataclass(frozen=True)
class ChartPlacement:
    src: str
    alt: str
    caption: str
    width: int
    height: int


def escape_html(text: str) -> str:
    return (
        text.replace("&", "&amp;")
        .replace("<", "&lt;")
        .replace(">", "&gt;")
        .replace('"', "&quot;")
        .replace("'", "&#39;")
    )


def format_metric_value(value: float) -> str:
    if not math.isfinite(value) or value <= 0.0:
        return "0"
    raw = f"{value:.4f}"
    trimmed = raw.rstrip("0").rstrip(".")
    if not trimmed or trimmed in ("0", "-0"):
        sci = f"{value:.2e}"
        mant, exp = sci.split("e")
        sign = exp[0]
        digits = exp[1:].lstrip("0") or "0"
        return f"{mant}e{sign if sign == '-' else ''}{digits}"
    return trimmed


def truncate_text(text: str, max_chars: int) -> str:
    if len(text) <= max_chars:
        return text
    if max_chars <= 3:
        return text[:max_chars]
    return text[: max_chars - 3] + "..."


def compute_bar_width(value: float, max_value: float) -> float:
    if not math.isfinite(value) or not math.isfinite(max_value) or value <= 0.0 or max_value <= 0.0:
        return 0.0
    scaled = BAR_MAX_WIDTH * (value / max_value)
    if not math.isfinite(scaled):
        return 0.0
    return max(0.0, min(BAR_MAX_WIDTH, scaled))


def parse_tsv(filename: str, text: str, expected_headers: list[str]) -> list[list[str]]:
    if text.startswith("\ufeff"):
        raise ValueError(f"{filename}: UTF-8 BOM not allowed")
    if not text:
        raise ValueError(f"{filename}: empty file")
    rows: list[list[str]] = []
    cur_row: list[str] = []
    cur_field: list[str] = []
    in_escape = False
    header_seen = False
    line = 1
    row_has_data = False
    expected_len = len(expected_headers)

    def commit_row(fields: list[str]) -> None:
        nonlocal header_seen
        if not header_seen:
            if fields != expected_headers:
                raise ValueError(f"{filename}: header mismatch")
            header_seen = True
            return
        if len(fields) != expected_len:
            raise ValueError(f"{filename}:{line}: expected {expected_len} columns, got {len(fields)}")
        rows.append(fields)

    for ch in text:
        if in_escape:
            if ch == "\\":
                cur_field.append("\\")
            elif ch == "t":
                cur_field.append("\t")
            elif ch == "n":
                cur_field.append("\n")
            else:
                raise ValueError(f"{filename}:{line}: invalid escape \\{ch}")
            in_escape = False
            continue
        if ch == "\\":
            in_escape = True
            row_has_data = True
        elif ch == "\t":
            cur_row.append("".join(cur_field))
            cur_field = []
            if header_seen and len(cur_row) >= expected_len:
                raise ValueError(f"{filename}:{line}: excess columns")
            row_has_data = True
        elif ch == "\n":
            cur_row.append("".join(cur_field))
            cur_field = []
            commit_row(cur_row)
            cur_row = []
            line += 1
            row_has_data = False
        elif ord(ch) < 0x20 or ord(ch) == 0x7F or (0x80 <= ord(ch) <= 0x9F):
            raise ValueError(f"{filename}:{line}: control character disallowed")
        else:
            cur_field.append(ch)
            row_has_data = True

    if in_escape:
        raise ValueError(f"{filename}:{line}: unterminated escape")
    if row_has_data:
        cur_row.append("".join(cur_field))
        commit_row(cur_row)
    if not header_seen:
        raise ValueError(f"{filename}: missing header")
    return rows


def _read_regular_utf8(path: Path) -> str:
    if path.is_symlink() or not path.is_file():
        raise ValueError(f"invalid content file: {path}")
    return path.read_bytes().decode("utf-8")


def _parse_u32(raw: str, name: str) -> int:
    if not raw or not raw.isascii() or not raw.isdigit():
        raise ValueError(f"invalid {name}: {raw!r}")
    val = int(raw)
    if val <= 0 or val > 0xFFFFFFFF:
        raise ValueError(f"out of range {name}: {val}")
    return val


def _parse_f64(raw: str) -> float:
    if not raw or raw != raw.strip() or raw.startswith(("+", "-")) or "_" in raw or not raw.isascii():
        raise ValueError(f"invalid float value: {raw!r}")
    val = float(raw)
    if not math.isfinite(val) or val < 0.0:
        raise ValueError(f"non-finite or negative value: {raw!r}")
    return 0.0 if val == 0.0 else val


def _parse_bool(raw: str) -> bool:
    if raw == "true":
        return True
    if raw == "false":
        return False
    raise ValueError(f"invalid bool value: {raw!r}")


def _validate_slug(slug: str) -> str:
    b = slug.encode("utf-8")
    if not b or len(b) > MAX_SLUG_BYTES or not slug.isascii():
        raise ValueError(f"invalid slug: {slug!r}")
    prev_hyphen = True
    for ch in slug:
        if ("a" <= ch <= "z") or ("0" <= ch <= "9"):
            prev_hyphen = False
        elif ch == "-" and not prev_hyphen:
            prev_hyphen = True
        else:
            raise ValueError(f"invalid slug: {slug!r}")
    if prev_hyphen:
        raise ValueError(f"invalid slug: {slug!r}")
    return slug


def load_site(content_dir: Path) -> tuple[
    SiteMeta, list[NavItem], list[Project], list[Study], list[Measurement], list[Asset]
]:
    if content_dir.is_symlink() or not content_dir.is_dir():
        raise ValueError(f"invalid content dir: {content_dir}")

    s_rows = parse_tsv("site.tsv", _read_regular_utf8(content_dir / "site.tsv"), SITE_HEADERS)
    if len(s_rows) != 1:
        raise ValueError("site.tsv must have exactly 1 row")
    meta = SiteMeta(*s_rows[0])

    n_rows = parse_tsv("nav.tsv", _read_regular_utf8(content_dir / "nav.tsv"), NAV_HEADERS)
    if not n_rows:
        raise ValueError("nav.tsv must have at least 1 row")
    nav = [
        NavItem(_parse_u32(r[0], "order"), r[1], r[2], _parse_bool(r[3]))
        for r in n_rows
    ]
    nav.sort(key=lambda x: (x.order, x.href, x.label))

    p_rows = parse_tsv("projects.tsv", _read_regular_utf8(content_dir / "projects.tsv"), PROJECT_HEADERS)
    projects: list[Project] = []
    seen_p: set[str] = set()
    for r in p_rows:
        slug = _validate_slug(r[1])
        if slug in seen_p:
            raise ValueError(f"duplicate project slug: {slug}")
        seen_p.add(slug)
        vis = r[4]
        if vis not in ("private", "public"):
            raise ValueError(f"invalid visibility: {vis}")
        repo_url = r[8].strip() or None
        if vis == "private" and repo_url is not None:
            raise ValueError(f"private project cannot publish URL: {slug}")
        projects.append(
            Project(_parse_u32(r[0], "order"), slug, r[2], _validate_slug(r[3]), vis, r[5], r[6], r[7], repo_url)
        )
    projects.sort(key=lambda x: (x.order, x.slug))

    st_rows = parse_tsv("studies.tsv", _read_regular_utf8(content_dir / "studies.tsv"), STUDY_HEADERS)
    studies: list[Study] = []
    seen_st: set[str] = set()
    for r in st_rows:
        slug = _validate_slug(r[1])
        if slug not in seen_p:
            raise ValueError(f"study references missing project: {slug}")
        if slug in seen_st:
            raise ValueError(f"duplicate study: {slug}")
        seen_st.add(slug)
        ft = r[5].strip() or None
        fc = r[6].strip() or None
        if (ft is None) != (fc is None):
            raise ValueError(f"incomplete figure metadata for study {slug}")
        studies.append(Study(_parse_u32(r[0], "order"), slug, r[2], r[3], r[4], ft, fc))
    studies.sort(key=lambda x: (x.order, x.project_slug))

    m_rows = parse_tsv(
        "measurements.tsv", _read_regular_utf8(content_dir / "measurements.tsv"), MEASUREMENT_HEADERS
    )
    measurements: list[Measurement] = []
    seen_m: set[str] = set()
    for r in m_rows:
        mid = _validate_slug(r[1])
        pslug = _validate_slug(r[2])
        if pslug not in seen_p:
            raise ValueError(f"measurement references missing project: {pslug}")
        if mid in seen_m:
            raise ValueError(f"duplicate measurement id: {mid}")
        seen_m.add(mid)
        if not r[9].strip():
            raise ValueError(f"measurement {mid} missing evidence")
        measurements.append(
            Measurement(_parse_u32(r[0], "order"), mid, pslug, r[3], _parse_f64(r[4]), r[5], r[6], r[7], r[8], r[9])
        )
    measurements.sort(key=lambda x: (x.order, x.id))

    a_rows = parse_tsv("assets.tsv", _read_regular_utf8(content_dir / "assets.tsv"), ASSET_HEADERS)
    assets: list[Asset] = []
    seen_a: set[str] = set()
    for r in a_rows:
        if r[0] in seen_a:
            raise ValueError(f"duplicate asset: {r[0]}")
        seen_a.add(r[0])
        assets.append(Asset(r[0], r[1], r[2]))
    assets.sort(key=lambda x: x.path)

    return meta, nav, projects, studies, measurements, assets


def render_bar_chart(title: str, desc: str, rows: list[Measurement]) -> tuple[int, int, str] | None:
    if not rows:
        return None
    sl = rows[:MAX_CHART_BARS]
    max_val = 0.0
    for m in sl:
        if not math.isfinite(m.value) or m.value < 0.0:
            return None
        if m.value > max_val:
            max_val = m.value
    if max_val <= 0.0:
        return None

    height = TOP_PAD + len(sl) * ROW_HEIGHT + BOTTOM_PAD
    parts: list[str] = [
        f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {SVG_WIDTH} {height}" '
        f'width="{SVG_WIDTH}" height="{height}" role="img" aria-labelledby="chart-title chart-desc">\n',
        f'<title id="chart-title">{escape_html(title)}</title>\n',
        f'<desc id="chart-desc">{escape_html(desc)}</desc>\n',
        f'<rect x="0" y="0" width="{SVG_WIDTH}" height="{height}" rx="8" fill="#ffffff" stroke="#64748b" stroke-width="1"/>\n',
        f'<text x="16" y="34" fill="#0f172a" font-family="system-ui, sans-serif" font-size="16" font-weight="700">'
        f"{escape_html(truncate_text(title, MAX_TITLE_CHARS))}</text>\n",
    ]
    for idx, m in enumerate(sl):
        y = TOP_PAD + idx * ROW_HEIGHT
        text_y = y + 16
        rect_y = y + 2
        label = truncate_text(m.metric, MAX_LABEL_CHARS)
        bar_w = compute_bar_width(m.value, max_val)
        val_label = truncate_text(f"{format_metric_value(m.value)} {m.unit}", MAX_VALUE_CHARS)
        parts.append(
            f'<text x="16" y="{text_y}" fill="#0f172a" font-family="system-ui, sans-serif" font-size="12">'
            f"{escape_html(label)}</text>\n"
        )
        parts.append(f'<rect x="248" y="{rect_y}" width="340" height="18" rx="3" fill="#e2e8f0"/>\n')
        parts.append(f'<rect x="248" y="{rect_y}" width="{bar_w:.2f}" height="18" rx="3" fill="#1d4ed8"/>\n')
        parts.append(
            f'<text x="598" y="{text_y}" fill="#0f172a" font-family="ui-monospace, monospace" font-size="12">'
            f"{escape_html(val_label)}</text>\n"
        )
    parts.append("</svg>\n")
    return SVG_WIDTH, height, "".join(parts)


def visibility_label(vis: str) -> str:
    return "Private (staging)" if vis == "private" else "Public"


class _PageBuilder:
    def __init__(self, meta: SiteMeta, nav: list[NavItem], route: str, title: str, desc: str) -> None:
        self.meta = meta
        self.nav = nav
        self.route = route
        self.links: list[str] = []
        self.ids: set[str] = set()
        self.parts: list[str] = [
            '<!DOCTYPE html>\n<html lang="en">\n<head>\n',
            '<meta charset="utf-8">\n',
            f'<meta http-equiv="Content-Security-Policy" content="{STRICT_META_CSP}">\n',
            '<meta name="viewport" content="width=device-width, initial-scale=1">\n',
            f'<meta name="description" content="{escape_html(desc)}">\n',
            f"<title>{escape_html(title)}</title>\n",
            '<link rel="stylesheet" href="/assets/site.css">\n',
            "</head>\n<body>\n",
        ]
        self.links.append("/assets/site.css")
        self._write_header()

    def _write_header(self) -> None:
        self.links.append("#main-content")
        self.parts.append('<a class="skip-link" href="#main-content">Skip to main content</a>\n')
        self.parts.append('<header class="site-header">\n<div class="container header-inner">\n')
        self.links.append("/")
        self.parts.append(f'<a class="brand" href="/">{escape_html(self.meta.author)}</a>\n')
        self.parts.append('<nav aria-label="Primary">\n<ul class="nav-list">\n')
        for item in self.nav:
            if not item.external:
                self.links.append(item.href)
            cur = ' aria-current="page"' if (not item.external and item.href == self.route) else ""
            rel = ' rel="noopener noreferrer"' if item.external else ""
            self.parts.append(
                f'<li><a href="{escape_html(item.href)}"{cur}{rel}>{escape_html(item.label)}</a></li>\n'
            )
        self.parts.append("</ul>\n</nav>\n</div>\n</header>\n")
        self.ids.add("main-content")
        self.parts.append('<main id="main-content" class="container" tabindex="-1">\n')

    def write_paragraphs(self, text: str) -> None:
        for para in text.split("\n"):
            tr = para.strip()
            if tr:
                self.parts.append(f"<p>{escape_html(tr)}</p>\n")

    def write_figure(self, ch: ChartPlacement) -> None:
        self.links.append(ch.src)
        self.parts.append(
            f'<figure class="chart-figure">\n'
            f'<img src="{escape_html(ch.src)}" alt="{escape_html(ch.alt)}" width="{ch.width}" height="{ch.height}">\n'
            f"<figcaption>{escape_html(ch.caption)}</figcaption>\n</figure>\n"
        )

    def write_measurements_table(self, caption: str, rows: list[Measurement]) -> None:
        self.parts.append(f'<div class="table-wrap">\n<table>\n<caption>{escape_html(caption)}</caption>\n<thead>\n<tr>')
        for col in ("Metric", "Value", "Unit", "Workload", "Environment", "Evidence"):
            self.parts.append(f'<th scope="col">{col}</th>')
        self.parts.append("</tr>\n</thead>\n<tbody>\n")
        for m in rows:
            self.parts.append(
                f"<tr><td>{escape_html(m.metric)}</td>"
                f'<td class="num">{escape_html(format_metric_value(m.value))}</td>'
                f"<td>{escape_html(m.unit)}</td>"
                f"<td>{escape_html(m.workload)}</td>"
                f"<td>{escape_html(m.environment)}</td>"
                f"<td><code>{escape_html(m.evidence)}</code></td></tr>\n"
            )
        self.parts.append("</tbody>\n</table>\n</div>\n")

    def finish(self) -> tuple[str, list[str], set[str]]:
        self.parts.append("</main>\n<footer class=\"site-footer\">\n<div class=\"container\">\n<p>")
        self.parts.append(
            f"{escape_html(self.meta.author)} &#8212; Static engineering portfolio built with zero external crates and zero JavaScript.</p>\n"
        )
        self.parts.append(
            '<p class="footer-note">Security notice: meta Content-Security-Policy restricts scripts, inline styles, and remote assets; HTTP headers are required for frame-ancestors protection.</p>\n'
        )
        self.parts.append("</div>\n</footer>\n</body>\n</html>\n")
        return "".join(self.parts), self.links, self.ids


def build_site(content_dir: Path, assets_dir: Path, output_dir: Path) -> dict[str, int]:
    meta, nav, projects, studies, measurements, assets = load_site(content_dir)
    project_map = {p.slug: p for p in projects}
    study_map = {s.project_slug: s for s in studies}
    meas_by_project: dict[str, list[Measurement]] = {}
    for m in measurements:
        meas_by_project.setdefault(m.project_slug, []).append(m)

    # Charts
    charts: dict[str, tuple[ChartPlacement, str]] = {}
    speedups = [m for m in measurements if m.unit == "x" and math.isfinite(m.value) and m.value > 0.0]
    if speedups:
        title = "Verified Rust vs Python Speedups (x)"
        desc = "Horizontal bar chart of verified Rust speedup ratios relative to pure-Python baselines; full values appear in the accompanying HTML tables."
        res = render_bar_chart(title, desc, speedups)
        if res is not None:
            w, h, svg = res
            if len(speedups) > MAX_CHART_BARS:
                cap = f"First {MAX_CHART_BARS} of {len(speedups)} verified speedup ratios (x). Complete data appears in the tables below."
            else:
                cap = f"Verified speedup ratios (x) across {len(speedups)} measured workloads. Complete data appears in the tables below."
            charts["overview:benchmarks-speedup"] = (
                ChartPlacement(BENCHMARKS_CHART_ROUTE, f"{title} bar chart", cap, w, h),
                svg,
            )

    for st in studies:
        if st.figure_title is None or st.figure_caption is None:
            continue
        prows = meas_by_project.get(st.project_slug, [])
        if not prows:
            continue
        punit = prows[0].unit
        series = [m for m in prows if m.unit == punit and math.isfinite(m.value) and m.value >= 0.0]
        if not any(m.value > 0.0 for m in series[:MAX_CHART_BARS]):
            continue
        res = render_bar_chart(st.figure_title, st.figure_caption, series)
        if res is not None:
            w, h, svg = res
            charts[f"study:{st.project_slug}"] = (
                ChartPlacement(
                    f"/assets/charts/study-{st.project_slug}.svg",
                    f"{st.figure_title} bar chart",
                    st.figure_caption,
                    w,
                    h,
                ),
                svg,
            )

    # Pages
    pages: dict[str, tuple[str, str, list[str], set[str]]] = {}

    # Home
    b = _PageBuilder(meta, nav, "/", meta.title, meta.description)
    b.ids.add("hero")
    b.parts.append(
        f'<section class="hero" id="hero">\n<h1>{escape_html(meta.title)}</h1>\n'
        f'<p class="lead">{escape_html(meta.tagline)}</p>\n'
        f"<p>{escape_html(meta.description)}</p>\n<dl class=\"stats-grid\">\n"
    )
    for label, count in (
        ("Verified Projects", len(projects)),
        ("Engineering Studies", len(studies)),
        ("Traceable Measurements", len(measurements)),
        ("External Runtime Crates", 0),
    ):
        b.parts.append(f'<div class="stat-card"><dt>{label}</dt><dd>{count}</dd></div>\n')
    b.parts.append("</dl>\n</section>\n")
    b.ids.add("projects-overview")
    b.parts.append('<section id="projects-overview">\n<h2>Verified Engineering Projects</h2>\n')
    if not projects:
        b.parts.append("<p>No projects are published in this build.</p>\n")
    else:
        b.parts.append('<div class="card-grid">\n')
        for p in projects:
            p_href = f"/projects/{p.slug}/"
            b.links.append(p_href)
            b.parts.append(
                f'<article class="card">\n<h3><a href="{escape_html(p_href)}">{escape_html(p.title)}</a></h3>\n'
                f'<p class="meta-row"><span class="badge">{visibility_label(p.visibility)}</span> '
                f"<code>{escape_html(p.repo_name)}</code></p>\n<p>{escape_html(p.summary)}</p>\n"
            )
            if p.slug in study_map:
                s_href = f"/studies/{p.slug}/"
                b.links.append(s_href)
                b.parts.append(
                    f'<p class="card-actions"><a href="{escape_html(s_href)}">Case study: {escape_html(p.title)}</a></p>\n'
                )
            b.parts.append("</article>\n")
        b.parts.append("</div>\n")
    b.parts.append("</section>\n")
    b.ids.add("evidence-hub")
    b.parts.append(
        '<section id="evidence-hub">\n<h2>Evidence &amp; Benchmarks</h2>\n'
        "<p>Every published performance number links to an exact commit, workload, and test suite count.</p>\n"
        '<p class="action-row">'
    )
    b.links.append("/projects/")
    b.parts.append('<a class="button" href="/projects/">Browse all project details</a> ')
    b.links.append("/benchmarks/")
    b.parts.append('<a class="button" href="/benchmarks/">Inspect verified benchmark tables</a></p>\n</section>\n')
    html, links, ids = b.finish()
    pages["/"] = ("index.html", html, links, ids)

    # Projects index
    b = _PageBuilder(
        meta,
        nav,
        "/projects/",
        f"Projects \u2014 {meta.author}",
        "Index of clean-room systems repositories with visibility labels and evidence links.",
    )
    b.parts.append("<h1>Engineering Projects</h1>\n")
    b.parts.append(
        '<p class="lead">All clean-room systems implementations with explicit repository visibility and verification scope.</p>\n'
    )
    b.ids.add("project-catalog")
    b.parts.append('<section id="project-catalog">\n<h2>Repository Catalog</h2>\n')
    if not projects:
        b.parts.append("<p>No projects are registered.</p>\n")
    else:
        b.parts.append('<div class="card-grid">\n')
        for p in projects:
            p_href = f"/projects/{p.slug}/"
            b.links.append(p_href)
            b.parts.append(
                f'<article class="card">\n<h3><a href="{escape_html(p_href)}">{escape_html(p.title)}</a></h3>\n'
                f'<p class="meta-row"><span class="badge">{visibility_label(p.visibility)}</span> '
                f'<span class="badge">{escape_html(p.category)}</span></p>\n'
                f"<p><code>{escape_html(p.repo_name)}</code></p>\n<p>{escape_html(p.summary)}</p>\n"
                f'<ul class="inline-links">\n<li><a href="{escape_html(p_href)}">Overview for {escape_html(p.title)}</a></li>\n'
            )
            if p.slug in study_map:
                s_href = f"/studies/{p.slug}/"
                b.links.append(s_href)
                b.parts.append(f'<li><a href="{escape_html(s_href)}">Study for {escape_html(p.title)}</a></li>\n')
            if p.slug in meas_by_project:
                b_href = f"/benchmarks/#project-{p.slug}"
                b.links.append(b_href)
                b.parts.append(f'<li><a href="{escape_html(b_href)}">Benchmarks for {escape_html(p.title)}</a></li>\n')
            b.parts.append("</ul>\n</article>\n")
        b.parts.append("</div>\n")
    b.parts.append("</section>\n")
    html, links, ids = b.finish()
    pages["/projects/"] = ("projects/index.html", html, links, ids)

    # Project details
    for p in projects:
        route = f"/projects/{p.slug}/"
        b = _PageBuilder(meta, nav, route, f"{p.title} \u2014 {meta.author}", p.summary)
        b.links.append("/projects/")
        b.parts.append('<p class="breadcrumb"><a href="/projects/">All engineering projects</a></p>\n')
        b.parts.append(f"<h1>{escape_html(p.title)}</h1>\n<p class=\"lead\">{escape_html(p.summary)}</p>\n")
        b.parts.append(
            f'<dl class="meta-list">\n<div><dt>Repository</dt><dd><code>{escape_html(p.repo_name)}</code></dd></div>\n'
            f"<div><dt>Visibility</dt><dd>{visibility_label(p.visibility)}</dd></div>\n"
            f"<div><dt>Category</dt><dd>{escape_html(p.category)}</dd></div>\n"
        )
        if p.repo_url is not None:
            b.parts.append(
                f'<div><dt>Source</dt><dd><a href="{escape_html(p.repo_url)}" rel="noopener noreferrer">'
                f"Public repository for {escape_html(p.title)}</a></dd></div>\n"
            )
        b.parts.append("</dl>\n")
        b.ids.add("overview")
        b.parts.append('<section id="overview">\n<h2>Architecture Overview</h2>\n')
        b.write_paragraphs(p.description)
        b.parts.append("</section>\n")
        if p.slug in study_map:
            st = study_map[p.slug]
            s_href = f"/studies/{p.slug}/"
            b.ids.add("case-study")
            b.links.append(s_href)
            b.parts.append(
                f'<section id="case-study">\n<h2>Case Study</h2>\n'
                f'<p><a href="{escape_html(s_href)}">{escape_html(st.title)}</a></p>\n</section>\n'
            )
        prows = meas_by_project.get(p.slug, [])
        if prows:
            b.ids.add("measurements")
            b.parts.append('<section id="measurements">\n<h2>Verified Measurements</h2>\n')
            b.write_measurements_table(f"Measured results for {p.title}", prows)
            b_href = f"/benchmarks/#project-{p.slug}"
            b.links.append(b_href)
            b.parts.append(
                f'<p><a href="{escape_html(b_href)}">View {escape_html(p.title)} on the Benchmarks hub</a></p>\n</section>\n'
            )
        html, links, ids = b.finish()
        pages[route] = (f"projects/{p.slug}/index.html", html, links, ids)

    # Study details
    for st in studies:
        p = project_map[st.project_slug]
        route = f"/studies/{st.project_slug}/"
        b = _PageBuilder(meta, nav, route, f"{st.title} \u2014 {meta.author}", p.summary)
        p_href = f"/projects/{p.slug}/"
        b.links.append(p_href)
        b.parts.append(f'<p class="breadcrumb"><a href="{escape_html(p_href)}">Back to {escape_html(p.title)}</a></p>\n')
        b.parts.append(
            f"<h1>{escape_html(st.title)}</h1>\n<p class=\"lead\">Project: <code>{escape_html(p.repo_name)}</code> "
            f"({visibility_label(p.visibility)})</p>\n"
        )
        b.ids.add("methodology")
        b.parts.append('<section id="methodology">\n<h2>Methodology</h2>\n')
        b.write_paragraphs(st.methodology)
        b.parts.append("</section>\n")
        b.ids.add("limitations")
        b.parts.append('<section id="limitations">\n<h2>Limitations and Scope</h2>\n')
        b.write_paragraphs(st.limitations)
        b.parts.append("</section>\n")
        prows = meas_by_project.get(p.slug, [])
        if prows:
            b.ids.add("measured-evidence")
            b.parts.append('<section id="measured-evidence">\n<h2>Measured Evidence</h2>\n')
            ch_entry = charts.get(f"study:{p.slug}")
            if ch_entry is not None:
                b.write_figure(ch_entry[0])
            b.write_measurements_table(f"Verified data table for {st.title}", prows)
            b.parts.append("</section>\n")
        html, links, ids = b.finish()
        pages[route] = (f"studies/{st.project_slug}/index.html", html, links, ids)

    # Benchmarks
    b = _PageBuilder(
        meta,
        nav,
        "/benchmarks/",
        f"Verified Benchmarks \u2014 {meta.author}",
        "Traceable benchmark measurements and speedup ratios across all clean-room engines.",
    )
    b.parts.append("<h1>Verified Benchmarks</h1>\n")
    b.parts.append(
        '<p class="lead">Every measurement below is tied to a recorded commit, workload, and test suite run.</p>\n'
    )
    ov = charts.get("overview:benchmarks-speedup")
    if ov is not None:
        b.ids.add("speedup-chart")
        b.parts.append('<section id="speedup-chart">\n<h2>Speedup Summary Chart</h2>\n')
        b.write_figure(ov[0])
        b.parts.append("</section>\n")
    b.ids.add("benchmark-tables")
    b.parts.append('<section id="benchmark-tables">\n<h2>Measurements by Project</h2>\n')
    if not measurements:
        b.parts.append("<p>No benchmark measurements are published in this build.</p>\n")
    else:
        for p in projects:
            prows = meas_by_project.get(p.slug)
            if not prows:
                continue
            sec_id = f"project-{p.slug}"
            b.ids.add(sec_id)
            b.parts.append(
                f'<section class="bench-group" id="{escape_html(sec_id)}">\n<h3>{escape_html(p.title)}</h3>\n'
                f'<p class="meta-row"><code>{escape_html(p.repo_name)}</code> &#8212; '
            )
            p_href = f"/projects/{p.slug}/"
            b.links.append(p_href)
            b.parts.append(f'<a href="{escape_html(p_href)}">Project details for {escape_html(p.title)}</a>')
            if p.slug in study_map:
                s_href = f"/studies/{p.slug}/"
                b.links.append(s_href)
                b.parts.append(f' | <a href="{escape_html(s_href)}">Case study for {escape_html(p.title)}</a>')
            b.parts.append("</p>\n")
            b.write_measurements_table(f"Verified benchmarks for {p.title}", prows)
            b.parts.append("</section>\n")
    b.parts.append("</section>\n")
    html, links, ids = b.finish()
    pages["/benchmarks/"] = ("benchmarks/index.html", html, links, ids)

    # Graph reachability verification
    asset_routes = {"/" + a.path for a in assets} | {ch.src for ch, _ in charts.values()}
    adj: dict[str, list[str]] = {r: [] for r in pages}
    for src_route, (_rel, _html, lnks, _ids) in pages.items():
        for href in lnks:
            if href.startswith("#"):
                if href[1:] not in pages[src_route][3]:
                    raise ValueError(f"missing fragment {href} on {src_route}")
                continue
            target, has_frag, frag = href.partition("#")
            if target in pages:
                if has_frag and frag not in pages[target][3]:
                    raise ValueError(f"missing fragment #{frag} on {target}")
                adj[src_route].append(target)
            elif target not in asset_routes:
                raise ValueError(f"broken internal link {href} on {src_route}")

    visited = {"/"}
    q: deque[str] = deque(["/"])
    while q:
        cur = q.popleft()
        for nxt in adj.get(cur, []):
            if nxt not in visited:
                visited.add(nxt)
                q.append(nxt)
    if len(visited) != len(pages):
        orphans = sorted(set(pages) - visited)
        raise ValueError(f"unreachable pages: {orphans}")

    # Stage & publish
    parent = output_dir.parent
    parent.mkdir(parents=True, exist_ok=True)
    staging = parent / f".{output_dir.name}.py-staging-{os.getpid()}"
    if staging.exists():
        shutil.rmtree(staging)
    staging.mkdir()
    total_bytes = 0
    try:
        for _route, (rel, html, _lnks, _ids) in sorted(pages.items()):
            dest = staging / rel
            dest.parent.mkdir(parents=True, exist_ok=True)
            data = html.encode("utf-8")
            dest.write_bytes(data)
            total_bytes += len(data)
        for a in assets:
            if not a.path.startswith("assets/"):
                raise ValueError(f"asset outside assets/: {a.path}")
            src_file = assets_dir / a.path[len("assets/") :]
            if src_file.is_symlink() or not src_file.is_file():
                raise ValueError(f"invalid asset file: {src_file}")
            data = src_file.read_bytes()
            dest = staging / a.path
            dest.parent.mkdir(parents=True, exist_ok=True)
            dest.write_bytes(data)
            total_bytes += len(data)
        for ch, svg in charts.values():
            dest = staging / ch.src.lstrip("/")
            dest.parent.mkdir(parents=True, exist_ok=True)
            data = svg.encode("utf-8")
            dest.write_bytes(data)
            total_bytes += len(data)

        if output_dir.is_symlink():
            raise ValueError("output_dir must not be a symlink")
        if output_dir.exists():
            shutil.rmtree(output_dir)
        staging.rename(output_dir)
    except Exception:
        shutil.rmtree(staging, ignore_errors=True)
        raise

    return {
        "pages_written": len(pages),
        "assets_written": len(assets),
        "charts_written": len(charts),
        "total_bytes": total_bytes,
    }


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Pure-Python stdlib static site generator baseline.")
    sub = parser.add_subparsers(dest="cmd", required=True)
    b = sub.add_parser("build")
    b.add_argument("--input", type=Path, default=Path("content"))
    b.add_argument("--assets", type=Path, default=Path("assets"))
    b.add_argument("--output", type=Path, default=Path("dist"))
    args = parser.parse_args(argv)
    rep = build_site(args.input, args.assets, args.output)
    print(
        f"built: {rep['pages_written']} pages, {rep['assets_written']} assets, "
        f"{rep['charts_written']} charts ({rep['total_bytes']} bytes)"
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
