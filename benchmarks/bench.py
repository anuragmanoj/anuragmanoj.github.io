#!/usr/bin/env python3
"""Reproducible benchmark, parity, compile-time, static-validation, and browser harness."""
from __future__ import annotations

import argparse
import json
import math
import os
import platform
import shutil
import statistics
import subprocess
import sys
import tempfile
import time
from pathlib import Path
from typing import Any

REPO_ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(REPO_ROOT / "benchmarks"))
sys.path.insert(0, str(REPO_ROOT / "benchmarks" / "fixtures"))

import browser as browser_mod  # noqa: E402
import generator as fixture_gen  # noqa: E402
import validate as validate_mod  # noqa: E402

PYGEN_SCRIPT = REPO_ROOT / "benchmarks" / "pygen.py"
WORKLOAD_SIZES = (10, 100, 1000)
COMPILE_TARGET_MS = 3000.0


def _run_checked(
    cmd: list[str], cwd: Path, env: dict[str, str] | None = None, timeout: int = 120
) -> subprocess.CompletedProcess[str]:
    return subprocess.run(
        cmd,
        cwd=str(cwd),
        env=env,
        shell=False,
        capture_output=True,
        text=True,
        timeout=timeout,
        check=True,
    )


def _cpu_description() -> str:
    if sys.platform == "darwin":
        res = subprocess.run(
            ["sysctl", "-n", "machdep.cpu.brand_string"],
            capture_output=True,
            text=True,
            check=False,
        )
        if res.returncode == 0 and res.stdout.strip():
            return res.stdout.strip()
    return platform.processor() or platform.machine()


def _compare_dirs(dir_a: Path, dir_b: Path) -> tuple[bool, str]:
    if not dir_a.is_dir() or not dir_b.is_dir():
        return False, "one or both output directories do not exist"
    files_a = sorted(p.relative_to(dir_a).as_posix() for p in dir_a.rglob("*") if p.is_file())
    files_b = sorted(p.relative_to(dir_b).as_posix() for p in dir_b.rglob("*") if p.is_file())
    if not files_a or "index.html" not in files_a:
        return False, "output directory is empty or missing index.html"
    if files_a != files_b:
        only_a = sorted(set(files_a) - set(files_b))[:5]
        only_b = sorted(set(files_b) - set(files_a))[:5]
        return False, f"file set mismatch: only_a={only_a}, only_b={only_b}"
    for rel in files_a:
        ba = (dir_a / rel).read_bytes()
        bb = (dir_b / rel).read_bytes()
        if ba != bb:
            return False, f"byte content mismatch in {rel} ({len(ba)} vs {len(bb)} bytes)"
    return True, f"{len(files_a)} files byte-identical"


def _nearest_rank_p95(samples_ms: list[float]) -> float:
    ordered = sorted(samples_ms)
    idx = math.ceil(0.95 * len(ordered)) - 1
    return ordered[max(0, min(len(ordered) - 1, idx))]


def measure_clean_compile(samples: int = 3) -> dict[str, Any]:
    """Measures clean `cargo build --locked --offline` across fresh target directories."""
    times_ms: list[float] = []
    for i in range(samples):
        with tempfile.TemporaryDirectory(prefix=f"ssg-compile-{i}-") as td:
            env = dict(os.environ)
            env["CARGO_TARGET_DIR"] = td
            t0 = time.perf_counter_ns()
            _run_checked(["cargo", "build", "--locked", "--offline"], cwd=REPO_ROOT, env=env)
            elapsed_ms = (time.perf_counter_ns() - t0) / 1_000_000.0
            times_ms.append(round(elapsed_ms, 3))
    med = round(statistics.median(times_ms), 3)
    return {
        "samples_ms": times_ms,
        "median_ms": med,
        "target_ms": COMPILE_TARGET_MS,
        "passed": med < COMPILE_TARGET_MS,
    }


def _time_once(cmd: list[str], cwd: Path) -> float:
    t0 = time.perf_counter_ns()
    _run_checked(cmd, cwd=cwd, timeout=120)
    return (time.perf_counter_ns() - t0) / 1_000_000.0


def benchmark_workload(
    rust_bin: Path,
    size: int,
    warmups: int,
    runs: int,
) -> dict[str, Any]:
    """Verifies parity on a deterministic synthetic workload and collects alternating timing samples."""
    with tempfile.TemporaryDirectory(prefix=f"ssg-bench-{size}-") as td:
        root = Path(td).resolve()
        digest = fixture_gen.generate_synthetic_workload(size, root, REPO_ROOT / "assets" / "site.css")
        cdir = root / "content"
        adir = root / "assets"
        out_rs = root / "out-rs"
        out_py = root / "out-py"

        cmd_rs = [str(rust_bin), "build", "--input", str(cdir), "--assets", str(adir), "--output", str(out_rs)]
        cmd_py = [sys.executable, str(PYGEN_SCRIPT), "build", "--input", str(cdir), "--assets", str(adir), "--output", str(out_py)]

        # Parity check before timing
        _run_checked(cmd_rs, cwd=REPO_ROOT)
        _run_checked(cmd_py, cwd=REPO_ROOT)
        parity_ok, parity_msg = _compare_dirs(out_rs, out_py)
        if not parity_ok:
            raise RuntimeError(f"Parity failed on synthetic size={size}: {parity_msg}")

        # Warmups (alternating)
        for w in range(warmups):
            if w % 2 == 0:
                _time_once(cmd_rs, REPO_ROOT)
                _time_once(cmd_py, REPO_ROOT)
            else:
                _time_once(cmd_py, REPO_ROOT)
                _time_once(cmd_rs, REPO_ROOT)

        # Timed samples (alternating order per run)
        rust_samples: list[float] = []
        py_samples: list[float] = []
        for r in range(runs):
            if r % 2 == 0:
                rust_samples.append(round(_time_once(cmd_rs, REPO_ROOT), 3))
                py_samples.append(round(_time_once(cmd_py, REPO_ROOT), 3))
            else:
                py_samples.append(round(_time_once(cmd_py, REPO_ROOT), 3))
                rust_samples.append(round(_time_once(cmd_rs, REPO_ROOT), 3))

        med_rs = round(statistics.median(rust_samples), 3)
        med_py = round(statistics.median(py_samples), 3)
        p95_rs = round(_nearest_rank_p95(rust_samples), 3)
        p95_py = round(_nearest_rank_p95(py_samples), 3)
        speedup = round(med_py / med_rs, 3) if med_rs > 0 else 0.0
        file_count = sum(1 for p in out_rs.rglob("*") if p.is_file())

        return {
            "projects": size,
            "generated_files": file_count,
            "workload_sha256": digest,
            "parity_ok": parity_ok,
            "parity_detail": parity_msg,
            "warmups": warmups,
            "runs": runs,
            "rust_median_ms": med_rs,
            "rust_p95_ms": p95_rs,
            "python_median_ms": med_py,
            "python_p95_ms": p95_py,
            "speedup_x": speedup,
            "rust_samples_ms": rust_samples,
            "python_samples_ms": py_samples,
        }


def run_adversarial_validator_check(base_dist: Path) -> bool:
    """Confirms validate.py rejects an injected <script> element on a corrupted copy."""
    with tempfile.TemporaryDirectory(prefix="ssg-adv-") as td:
        corrupt = Path(td) / "dist"
        shutil.copytree(base_dist, corrupt)
        idx = corrupt / "index.html"
        original = idx.read_text(encoding="utf-8")
        mutated = original.replace("</body>", "<script>alert(1)</script></body>", 1)
        if mutated == original:
            return False
        idx.write_text(mutated, encoding="utf-8")
        rep = validate_mod.validate_site(corrupt)
        return (
            not rep["ok"]
            and any("forbidden element <script>" in err for err in rep["errors"])
        )


def format_markdown_report(result: dict[str, Any]) -> str:
    env = result["environment"]
    comp = result["compile"]
    val = result["validation"]
    br = result.get("browser")
    lines = [
        "# Verified Benchmark & Acceptance Report",
        "",
        "## Environment",
        "",
        f"- **OS:** `{env['os']}`",
        f"- **CPU:** `{env['cpu']}`",
        f"- **Rust:** `{env['rustc']}`",
        f"- **Python:** `{env['python']}`",
        "",
        "## Acceptance Gates",
        "",
        f"- **Clean debug compile (3 fresh target dirs):** median `{comp['median_ms']} ms` (target `< {comp['target_ms']} ms`, samples `{comp['samples_ms']}`) — `{'PASS' if comp['passed'] else 'FAIL'}`",
        f"- **Repeated build determinism (real portfolio):** `{'PASS' if result['real_site']['identical_builds'] else 'FAIL'}` (`{result['real_site']['identical_detail']}`)",
        f"- **Rust vs Python byte parity (real portfolio):** `{'PASS' if result['real_site']['baseline_parity'] else 'FAIL'}` (`{result['real_site']['parity_detail']}`)",
        f"- **Independent static validation (HTML/links/SVG/CSS/CSP/WCAG):** `{val['html_pages']} pages, {val['css_files']} css, {val['svg_files']} svg, {val['error_count']} errors` — `{'PASS' if val['ok'] else 'FAIL'}`",
        f"- **Adversarial corruption rejection:** `{'PASS' if result['adversarial_rejected'] else 'FAIL'}`",
    ]
    if br is not None:
        lines.append(
            f"- **Real browser verification (light/dark x 390px/1280px):** engine `{br.get('engine')}`, checks `{br.get('checks_run')}`, errors `{len(br.get('errors', []))}` — `{'PASS' if br.get('ok') else 'FAIL'}`"
        )
    else:
        lines.append("- **Real browser verification:** not requested (`--browser` not set)")

    lines.extend([
        "",
        "## Synthetic Workload Benchmarks (Precompiled Subprocess End-to-End)",
        "",
        "| Projects | Files | Parity | Rust Median (ms) | Rust p95 (ms) | Python Median (ms) | Python p95 (ms) | Speedup (x) |",
        "|---:|---:|:---:|---:|---:|---:|---:|---:|",
    ])
    for row in result["workloads"]:
        lines.append(
            f"| {row['projects']} | {row['generated_files']} | {'PASS' if row['parity_ok'] else 'FAIL'} | "
            f"{row['rust_median_ms']:.3f} | {row['rust_p95_ms']:.3f} | "
            f"{row['python_median_ms']:.3f} | {row['python_p95_ms']:.3f} | {row['speedup_x']:.2f}x |"
        )
    lines.append("")
    return "\n".join(lines)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Run portfolio-ssg verification and benchmarks.")
    parser.add_argument("--repro", action="store_true", help="Fast reproducible check (3 runs)")
    parser.add_argument("--verify", action="store_true", help="Run full acceptance verification")
    parser.add_argument("--browser", action="store_true", help="Run real browser verification gate")
    parser.add_argument("--warmups", type=int, default=3, help="Warmup runs per generator")
    parser.add_argument("--runs", type=int, default=21, help="Timed runs per generator")
    parser.add_argument("--write-results", action="store_true", help="Write benchmarks/results/latest.{json,md}")
    args = parser.parse_args(argv)

    if args.warmups < 0 or args.runs < 1:
        parser.error("--warmups must be >= 0 and --runs must be >= 1")
    if args.repro and not args.verify:
        runs = min(args.runs, 3)
        warmups = min(args.warmups, 1)
    else:
        runs = args.runs
        warmups = args.warmups

    rustc_ver = _run_checked(["rustc", "--version"], cwd=REPO_ROOT).stdout.strip()
    env_info = {
        "os": f"{platform.system()}-{platform.release()}-{platform.machine()}",
        "cpu": _cpu_description(),
        "rustc": rustc_ver,
        "python": platform.python_version(),
    }

    # 1. Clean debug compile time across 3 fresh target dirs
    compile_res = measure_clean_compile(samples=3)

    # 2. Precompile release binary into an explicit target directory (immune to stale CARGO_TARGET_DIR)
    env_target = os.environ.get("CARGO_TARGET_DIR")
    target_dir = Path(env_target).resolve() if env_target else (REPO_ROOT / "target")
    _run_checked(
        ["cargo", "build", "--release", "--locked", "--offline", "--target-dir", str(target_dir)],
        cwd=REPO_ROOT,
    )
    rust_bin = target_dir / "release" / "portfolio-ssg"
    if not rust_bin.is_file():
        raise RuntimeError(f"Expected release binary at {rust_bin}")

    # 3. Verify real portfolio site: determinism, Rust-vs-Python parity, static validation, adversarial check, browser check
    with tempfile.TemporaryDirectory(prefix="ssg-real-") as td:
        root = Path(td).resolve()
        out_rs1 = root / "rs1"
        out_rs2 = root / "rs2"
        out_py = root / "py"
        cdir = REPO_ROOT / "content"
        adir = REPO_ROOT / "assets"

        _run_checked([str(rust_bin), "build", "--input", str(cdir), "--assets", str(adir), "--output", str(out_rs1)], REPO_ROOT)
        _run_checked([str(rust_bin), "build", "--input", str(cdir), "--assets", str(adir), "--output", str(out_rs2)], REPO_ROOT)
        _run_checked([sys.executable, str(PYGEN_SCRIPT), "build", "--input", str(cdir), "--assets", str(adir), "--output", str(out_py)], REPO_ROOT)

        ident_ok, ident_msg = _compare_dirs(out_rs1, out_rs2)
        parity_ok, parity_msg = _compare_dirs(out_rs1, out_py)
        val_report = validate_mod.validate_site(out_rs1)
        adv_ok = run_adversarial_validator_check(out_rs1)
        browser_report = browser_mod.verify_in_browser(out_rs1) if args.browser else None

    # 4. Benchmark synthetic workloads (10, 100, 1000 projects)
    workloads = [benchmark_workload(rust_bin, sz, warmups=warmups, runs=runs) for sz in WORKLOAD_SIZES]

    all_passed = (
        compile_res["passed"]
        and ident_ok
        and parity_ok
        and val_report["ok"]
        and adv_ok
        and all(w["parity_ok"] for w in workloads)
        and (browser_report["ok"] if browser_report is not None else True)
    )

    result: dict[str, Any] = {
        "passed": all_passed,
        "environment": env_info,
        "compile": compile_res,
        "real_site": {
            "identical_builds": ident_ok,
            "identical_detail": ident_msg,
            "baseline_parity": parity_ok,
            "parity_detail": parity_msg,
        },
        "validation": val_report,
        "adversarial_rejected": adv_ok,
        "browser": browser_report,
        "workloads": workloads,
    }

    if args.write_results:
        res_dir = REPO_ROOT / "benchmarks" / "results"
        res_dir.mkdir(parents=True, exist_ok=True)
        (res_dir / "latest.json").write_text(json.dumps(result, indent=2, sort_keys=True) + "\n", encoding="utf-8")
        (res_dir / "latest.md").write_text(format_markdown_report(result), encoding="utf-8")

    summary_parts = [
        f"compile={compile_res['median_ms']}ms",
        f"val_errors={val_report['error_count']}",
        f"parity={'ok' if parity_ok else 'FAIL'}",
    ]
    for w in workloads:
        summary_parts.append(
            f"n={w['projects']}:{w['rust_median_ms']}ms/{w['python_median_ms']}ms({w['speedup_x']}x)"
        )
    if browser_report is not None:
        summary_parts.append(
            f"browser={'ok' if browser_report['ok'] else 'FAIL'}({browser_report.get('checks_run', 0)})"
        )
    print(f"{'PASS' if all_passed else 'FAIL'} " + " ".join(summary_parts))
    return 0 if all_passed else 1


if __name__ == "__main__":
    raise SystemExit(main())
