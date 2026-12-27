"""Deterministic synthetic portfolio workload generator for 10, 100, and 1,000 projects."""
from __future__ import annotations

import hashlib
from pathlib import Path


def _esc(s: str) -> str:
    return s.replace("\\", "\\\\").replace("\t", "\\t").replace("\n", "\\n")


def _write_tsv(path: Path, headers: list[str], rows: list[list[str]]) -> None:
    lines = ["\t".join(headers)]
    for row in rows:
        lines.append("\t".join(_esc(v) for v in row))
    path.write_text("\n".join(lines) + "\n", encoding="utf-8")


def generate_synthetic_workload(num_projects: int, target_dir: Path, css_source: Path) -> str:
    """Creates a deterministic synthetic site workload and returns its SHA-256 input digest."""
    content_dir = target_dir / "content"
    assets_dir = target_dir / "assets"
    content_dir.mkdir(parents=True, exist_ok=True)
    assets_dir.mkdir(parents=True, exist_ok=True)

    _write_tsv(
        content_dir / "site.tsv",
        ["title", "tagline", "author", "description", "base_url", "github_url"],
        [[
            f"Synthetic Portfolio ({num_projects} projects)",
            "Deterministic benchmark fixture for static site generation.",
            "Benchmark Harness",
            f"Synthetic clean-room portfolio workload containing {num_projects} projects, studies, and measurements.",
            "https://anuragmanoj.github.io",
            "https://github.com/anuragmanoj",
        ]],
    )
    _write_tsv(
        content_dir / "nav.tsv",
        ["order", "label", "href", "external"],
        [
            ["1", "Home", "/", "false"],
            ["2", "Projects", "/projects/", "false"],
            ["3", "Benchmarks", "/benchmarks/", "false"],
            ["4", "GitHub", "https://github.com/anuragmanoj", "true"],
        ],
    )

    categories = ("systems", "distributed-systems", "computer-vision", "simulation", "forecasting")
    proj_rows: list[list[str]] = []
    study_rows: list[list[str]] = []
    meas_rows: list[list[str]] = []

    m_order = 1
    for i in range(1, num_projects + 1):
        slug = f"engine-{i:04d}"
        cat = categories[(i - 1) % len(categories)]
        proj_rows.append([
            str(i),
            slug,
            f"Engine {i:04d} & Verifier",
            cat,
            "private",
            f"anuragmanoj/{slug}",
            f"Deterministic clean-room engine #{i} in category {cat}.",
            f"First paragraph describing architecture of engine {i:04d} with <escaped> tokens.\nSecond paragraph summarizing deterministic verification for {slug}.",
            "",
        ])
        study_rows.append([
            str(i),
            slug,
            f"Verification Study {i:04d}",
            f"Executed seeded workload {i} across 21 alternating runs comparing Rust and Python.\nChecked canonical output hash parity.",
            f"Synthetic benchmark scope for {slug}; repository remains private.",
            f"Runtime Summary for Engine {i:04d}",
            f"Measured latency (ms) on deterministic fixture {i:04d}.",
        ])
        rust_ms = 1.25 + ((i * 37) % 190) / 10.0
        py_ms = rust_ms * (5.0 + ((i * 13) % 45) / 10.0)
        speedup = py_ms / rust_ms
        meas_rows.append([
            str(m_order),
            f"m-{i:04d}-rust",
            slug,
            "Rust median latency",
            f"{rust_ms:.3f}",
            "ms",
            f"Synthetic batch {i} (1000 items)",
            "Synthetic reference environment",
            "portfolio-ssg build",
            f"anuragmanoj/{slug}@fixture-{i:04d}",
        ])
        m_order += 1
        meas_rows.append([
            str(m_order),
            f"m-{i:04d}-py",
            slug,
            "Python baseline latency",
            f"{py_ms:.3f}",
            "ms",
            f"Synthetic batch {i} (1000 items)",
            "Synthetic reference environment",
            "python3 benchmarks/pygen.py build",
            f"anuragmanoj/{slug}@fixture-{i:04d}",
        ])
        m_order += 1
        meas_rows.append([
            str(m_order),
            f"m-{i:04d}-x",
            slug,
            f"Engine {i:04d} speedup",
            f"{speedup:.3f}",
            "x",
            f"Synthetic batch {i} (1000 items)",
            "Synthetic reference environment",
            "python3 benchmarks/bench.py",
            f"anuragmanoj/{slug}@fixture-{i:04d}",
        ])
        m_order += 1

    _write_tsv(
        content_dir / "projects.tsv",
        ["order", "slug", "title", "category", "visibility", "repo_name", "summary", "description", "repo_url"],
        proj_rows,
    )
    _write_tsv(
        content_dir / "studies.tsv",
        ["order", "project_slug", "title", "methodology", "limitations", "figure_title", "figure_caption"],
        study_rows,
    )
    _write_tsv(
        content_dir / "measurements.tsv",
        ["order", "id", "project_slug", "metric", "value", "unit", "workload", "environment", "command", "evidence"],
        meas_rows,
    )
    _write_tsv(
        content_dir / "assets.tsv",
        ["path", "media_type", "alt_text"],
        [["assets/site.css", "text/css", "Primary stylesheet"]],
    )

    css_bytes = css_source.read_bytes()
    (assets_dir / "site.css").write_bytes(css_bytes)

    digest = hashlib.sha256()
    for p in sorted(target_dir.rglob("*")):
        if p.is_file():
            rel = p.relative_to(target_dir).as_posix().encode("utf-8")
            digest.update(rel + b"\0")
            digest.update(p.read_bytes() + b"\0")
    return digest.hexdigest()
