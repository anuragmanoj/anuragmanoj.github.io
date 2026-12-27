#!/usr/bin/env python3
"""Real-browser verification across light/dark themes, viewports, keyboard focus, and overflow."""
from __future__ import annotations

import argparse
import functools
import http.server
import json
import shutil
import socketserver
import subprocess
import sys
import threading
import time
import urllib.error
import urllib.request
from pathlib import Path
from typing import Any

DEFAULT_VIEWPORTS = (390, 1280)
DEFAULT_THEMES = ("light", "dark")
DEFAULT_ROUTES = (
    "/",
    "/projects/",
    "/projects/bittorrent-sim/",
    "/studies/bittorrent-sim/",
    "/benchmarks/",
)


class _QuietHandler(http.server.SimpleHTTPRequestHandler):
    def log_message(self, format: str, *args: Any) -> None:  # noqa: A002
        return

    def do_GET(self) -> None:
        if self.path == "/favicon.ico" and not (Path(self.directory) / "favicon.ico").is_file():
            self.send_response(204)
            self.end_headers()
            return
        super().do_GET()

    def list_directory(self, path: str) -> None:
        self.send_error(403, "Directory listing disabled")
        return None


class _ThreadingServer(socketserver.ThreadingMixIn, http.server.HTTPServer):
    daemon_threads = True
    allow_reuse_address = True


def _start_local_server(dist_dir: Path) -> tuple[_ThreadingServer, str]:
    handler = functools.partial(_QuietHandler, directory=str(dist_dir.resolve()))
    server = _ThreadingServer(("127.0.0.1", 0), handler)
    port = server.server_address[1]
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    return server, f"http://127.0.0.1:{port}"


def _webdriver_request(base: str, method: str, path: str, payload: dict[str, Any] | None = None) -> dict[str, Any]:
    data = json.dumps(payload).encode("utf-8") if payload is not None else None
    headers = {"Content-Type": "application/json"} if data is not None else {}
    req = urllib.request.Request(f"{base}{path}", data=data, headers=headers, method=method)
    with urllib.request.urlopen(req, timeout=20) as resp:
        return json.loads(resp.read().decode("utf-8"))


def _run_with_chromedriver(
    base_url: str,
    routes: list[str],
    viewports: tuple[int, ...],
    themes: tuple[str, ...],
    driver_bin: str,
) -> dict[str, Any]:
    errors: list[str] = []
    checks: list[dict[str, Any]] = []
    # Pick an ephemeral free port via a temporary socket
    import socket

    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as s:
        s.bind(("127.0.0.1", 0))
        drv_port = s.getsockname()[1]

    proc = subprocess.Popen(
        [driver_bin, f"--port={drv_port}"],
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )
    drv_base = f"http://127.0.0.1:{drv_port}"
    session_id = ""
    try:
        for _ in range(40):
            try:
                _webdriver_request(drv_base, "GET", "/status")
                break
            except Exception:
                time.sleep(0.1)
        else:
            return {"ok": False, "engine": "chromedriver", "errors": ["chromedriver failed to start"]}

        sess = _webdriver_request(
            drv_base,
            "POST",
            "/session",
            {
                "capabilities": {
                    "alwaysMatch": {
                        "browserName": "chrome",
                        "goog:chromeOptions": {"args": ["--headless=new", "--no-sandbox"]},
                    }
                }
            },
        )
        session_id = sess["value"]["sessionId"]
        theme_bg: dict[str, str] = {}

        for theme in themes:
            _webdriver_request(
                drv_base,
                "POST",
                f"/session/{session_id}/goog/cdp/execute",
                {
                    "cmd": "Emulation.setEmulatedMedia",
                    "params": {"features": [{"name": "prefers-color-scheme", "value": theme}]},
                },
            )
            for width in viewports:
                _webdriver_request(
                    drv_base,
                    "POST",
                    f"/session/{session_id}/goog/cdp/execute",
                    {
                        "cmd": "Emulation.setDeviceMetricsOverride",
                        "params": {
                            "width": width,
                            "height": 844,
                            "deviceScaleFactor": 1,
                            "mobile": width <= 480,
                        },
                    },
                )
                for route in routes:
                    _webdriver_request(
                        drv_base, "POST", f"/session/{session_id}/url", {"url": f"{base_url}{route}"}
                    )
                    metrics = _webdriver_request(
                        drv_base,
                        "POST",
                        f"/session/{session_id}/execute/async",
                        {
                            "script": """
                                const done = arguments[arguments.length - 1];
                                const imgs = Array.from(document.querySelectorAll('img'));
                                const waits = imgs.map(img => {
                                    img.loading = 'eager';
                                    if (img.complete) return Promise.resolve();
                                    return new Promise(res => {
                                        img.addEventListener('load', res, { once: true });
                                        img.addEventListener('error', res, { once: true });
                                    });
                                });
                                Promise.all(waits).then(() => {
                                    const root = document.documentElement;
                                    const bodyStyle = getComputedStyle(document.body);
                                    const brokenImgs = imgs.filter(i => !i.complete || i.naturalWidth === 0).length;
                                    done({
                                        scrollWidth: root.scrollWidth,
                                        innerWidth: window.innerWidth,
                                        bg: bodyStyle.backgroundColor,
                                        brokenImgs: brokenImgs
                                    });
                                });
                            """,
                            "args": [],
                        },
                    )["value"]
                    if route == routes[0] and width == viewports[0]:
                        theme_bg[theme] = metrics["bg"]
                    if metrics["innerWidth"] != width:
                        errors.append(
                            f"{theme}@{width}px {route}: viewport innerWidth={metrics['innerWidth']} != {width}"
                        )
                    if metrics["scrollWidth"] > metrics["innerWidth"]:
                        errors.append(
                            f"{theme}@{width}px {route}: horizontal overflow "
                            f"({metrics['scrollWidth']} > {metrics['innerWidth']})"
                        )
                    if metrics["brokenImgs"] > 0:
                        errors.append(f"{theme}@{width}px {route}: {metrics['brokenImgs']} broken images")

                    # Keyboard Tab -> skip-link visible & focus -> Enter -> #main-content
                    _webdriver_request(
                        drv_base,
                        "POST",
                        f"/session/{session_id}/actions",
                        {
                            "actions": [
                                {
                                    "type": "key",
                                    "id": "keyboard",
                                    "actions": [
                                        {"type": "keyDown", "value": "\uE004"},
                                        {"type": "keyUp", "value": "\uE004"},
                                    ],
                                }
                            ]
                        },
                    )
                    skip_state = _webdriver_request(
                        drv_base,
                        "POST",
                        f"/session/{session_id}/execute/sync",
                        {
                            "script": """
                                const el = document.activeElement;
                                const r = el ? el.getBoundingClientRect() : null;
                                const cs = el ? getComputedStyle(el) : null;
                                return {
                                    isSkipLink: Boolean(el && el.classList && el.classList.contains('skip-link')),
                                    visible: Boolean(
                                        r && cs &&
                                        cs.display !== 'none' &&
                                        cs.visibility === 'visible' &&
                                        parseFloat(cs.opacity) > 0 &&
                                        r.width > 0 && r.height > 0 &&
                                        r.left >= 0 && r.top >= 0 &&
                                        r.right <= window.innerWidth &&
                                        r.bottom <= window.innerHeight
                                    ),
                                    outlineStyle: cs ? cs.outlineStyle : 'none',
                                    outlineWidth: cs ? parseFloat(cs.outlineWidth) : 0
                                };
                            """,
                            "args": [],
                        },
                    )["value"]
                    if not skip_state["isSkipLink"] or not skip_state["visible"]:
                        errors.append(f"{theme}@{width}px {route}: first Tab did not reveal visible .skip-link")
                    if skip_state["outlineStyle"] == "none" or skip_state["outlineWidth"] < 2:
                        errors.append(f"{theme}@{width}px {route}: missing visible focus outline on skip-link")

                    _webdriver_request(
                        drv_base,
                        "POST",
                        f"/session/{session_id}/actions",
                        {
                            "actions": [
                                {
                                    "type": "key",
                                    "id": "keyboard",
                                    "actions": [
                                        {"type": "keyDown", "value": "\uE007"},
                                        {"type": "keyUp", "value": "\uE007"},
                                    ],
                                }
                            ]
                        },
                    )
                    after_id = _webdriver_request(
                        drv_base,
                        "POST",
                        f"/session/{session_id}/execute/sync",
                        {"script": "return document.activeElement ? document.activeElement.id : '';", "args": []},
                    )["value"]
                    if after_id != "main-content":
                        errors.append(
                            f"{theme}@{width}px {route}: activating skip-link focused {after_id!r}, expected 'main-content'"
                        )
                    checks.append({"theme": theme, "width": width, "route": route, "ok": True})

        if len(themes) >= 2 and len(set(theme_bg.values())) < 2:
            errors.append(f"light and dark themes rendered identical background: {theme_bg}")

        return {
            "ok": len(errors) == 0,
            "engine": "chromedriver",
            "checks_run": len(checks),
            "theme_backgrounds": theme_bg,
            "errors": errors,
        }
    finally:
        if session_id:
            try:
                _webdriver_request(drv_base, "DELETE", f"/session/{session_id}")
            except Exception:
                pass
        proc.terminate()
        try:
            proc.wait(timeout=5)
        except Exception:
            proc.kill()


def _run_with_playwright_chrome(
    base_url: str,
    routes: list[str],
    viewports: tuple[int, ...],
    themes: tuple[str, ...],
) -> dict[str, Any] | None:
    try:
        from playwright.sync_api import sync_playwright
    except ImportError:
        return None

    errors: list[str] = []
    checks = 0
    theme_bg: dict[str, str] = {}

    try:
        with sync_playwright() as pw:
            try:
                browser = pw.chromium.launch(channel="chrome", headless=True)
            except Exception:
                try:
                    browser = pw.chromium.launch(headless=True)
                except Exception:
                    return None
            try:
                for theme in themes:
                    for width in viewports:
                        context = browser.new_context(
                            viewport={"width": width, "height": 844},
                            color_scheme=theme,  # type: ignore[arg-type]
                        )
                        page = context.new_page()
                        console_errors: list[str] = []
                        failed_reqs: list[str] = []
                        page.on(
                            "console",
                            lambda msg: console_errors.append(msg.text)
                            if msg.type == "error"
                            else None,
                        )
                        page.on("pageerror", lambda err: console_errors.append(str(err)))
                        page.on(
                            "response",
                            lambda resp: failed_reqs.append(f"{resp.status} {resp.url}")
                            if resp.status >= 400
                            else None,
                        )
                        for route in routes:
                            console_errors.clear()
                            failed_reqs.clear()
                            resp = page.goto(f"{base_url}{route}", wait_until="networkidle")
                            if resp is None or resp.status != 200:
                                errors.append(f"{theme}@{width}px {route}: HTTP load failed")
                                continue
                            metrics = page.evaluate(
                                """async () => {
                                    const imgs = Array.from(document.querySelectorAll('img'));
                                    await Promise.all(imgs.map(img => {
                                        img.loading = 'eager';
                                        if (img.complete) return Promise.resolve();
                                        return new Promise(res => {
                                            img.addEventListener('load', res, { once: true });
                                            img.addEventListener('error', res, { once: true });
                                        });
                                    }));
                                    const root = document.documentElement;
                                    const bodyStyle = getComputedStyle(document.body);
                                    const brokenImgs = imgs.filter(i => !i.complete || i.naturalWidth === 0).length;
                                    return {
                                        scrollWidth: root.scrollWidth,
                                        innerWidth: window.innerWidth,
                                        bg: bodyStyle.backgroundColor,
                                        brokenImgs
                                    };
                                }"""
                            )
                            if route == routes[0] and width == viewports[0]:
                                theme_bg[theme] = metrics["bg"]
                            if metrics["innerWidth"] != width:
                                errors.append(
                                    f"{theme}@{width}px {route}: viewport innerWidth={metrics['innerWidth']} != {width}"
                                )
                            if metrics["scrollWidth"] > metrics["innerWidth"]:
                                errors.append(
                                    f"{theme}@{width}px {route}: horizontal overflow "
                                    f"({metrics['scrollWidth']} > {metrics['innerWidth']})"
                                )
                            if metrics["brokenImgs"] > 0:
                                errors.append(f"{theme}@{width}px {route}: {metrics['brokenImgs']} broken images")
                            if console_errors:
                                errors.append(f"{theme}@{width}px {route}: console errors: {console_errors}")
                            if failed_reqs:
                                errors.append(f"{theme}@{width}px {route}: failed requests: {failed_reqs}")

                            # Keyboard Tab -> skip-link visible + outline -> Enter -> #main-content -> Tab advances
                            page.keyboard.press("Tab")
                            skip_state = page.evaluate(
                                """() => {
                                    const el = document.activeElement;
                                    const r = el ? el.getBoundingClientRect() : null;
                                    const cs = el ? getComputedStyle(el) : null;
                                    return {
                                        isSkipLink: Boolean(el && el.classList && el.classList.contains('skip-link')),
                                        visible: Boolean(
                                            r && cs &&
                                            cs.display !== 'none' &&
                                            cs.visibility === 'visible' &&
                                            parseFloat(cs.opacity) > 0 &&
                                            r.width > 0 && r.height > 0 &&
                                            r.left >= 0 && r.top >= 0 &&
                                            r.right <= window.innerWidth &&
                                            r.bottom <= window.innerHeight
                                        ),
                                        outlineStyle: cs ? cs.outlineStyle : 'none',
                                        outlineWidth: cs ? parseFloat(cs.outlineWidth) : 0
                                    };
                                }"""
                            )
                            if not skip_state["isSkipLink"] or not skip_state["visible"]:
                                errors.append(
                                    f"{theme}@{width}px {route}: first Tab did not reveal visible .skip-link"
                                )
                            if skip_state["outlineStyle"] == "none" or skip_state["outlineWidth"] < 2:
                                errors.append(
                                    f"{theme}@{width}px {route}: missing visible focus outline on skip-link"
                                )

                            page.keyboard.press("Enter")
                            after_id = page.evaluate(
                                "() => document.activeElement ? document.activeElement.id : ''"
                            )
                            if after_id != "main-content":
                                errors.append(
                                    f"{theme}@{width}px {route}: skip-link activation focused {after_id!r}"
                                )

                            page.keyboard.press("Tab")
                            next_tag = page.evaluate(
                                "() => document.activeElement ? document.activeElement.tagName.toLowerCase() : ''"
                            )
                            if next_tag not in ("a", "button"):
                                errors.append(
                                    f"{theme}@{width}px {route}: Tab after main-content focused unexpected <{next_tag}>"
                                )
                            checks += 1
                        context.close()
            finally:
                browser.close()
    except Exception as exc:
        return {"ok": False, "engine": "playwright-chrome", "errors": [f"browser execution failed: {exc}"]}

    if len(themes) >= 2 and len(set(theme_bg.values())) < 2:
        errors.append(f"light and dark themes rendered identical background: {theme_bg}")

    return {
        "ok": len(errors) == 0,
        "engine": "playwright-chrome",
        "checks_run": checks,
        "theme_backgrounds": theme_bg,
        "errors": errors,
    }


def verify_in_browser(
    dist_dir: Path,
    routes: list[str] | None = None,
    viewports: tuple[int, ...] = DEFAULT_VIEWPORTS,
    themes: tuple[str, ...] = DEFAULT_THEMES,
    allow_playwright: bool = True,
) -> dict[str, Any]:
    """Runs real-browser viewport, theme, focus, skip-link, and overflow verification."""
    if not dist_dir.is_dir():
        return {"ok": False, "engine": "none", "errors": [f"dist directory missing: {dist_dir}"]}

    target_routes = routes if routes is not None else [
        r for r in DEFAULT_ROUTES if (dist_dir / (r.lstrip("/") + "index.html")).is_file()
    ]
    if not target_routes:
        target_routes = ["/"]

    driver_bin = shutil.which("chromedriver")
    server, base_url = _start_local_server(dist_dir)
    try:
        if driver_bin:
            return _run_with_chromedriver(base_url, target_routes, viewports, themes, driver_bin)
        if allow_playwright:
            pw_res = _run_with_playwright_chrome(base_url, target_routes, viewports, themes)
            if pw_res is not None:
                return pw_res
        return {
            "ok": False,
            "engine": "none",
            "checks_run": 0,
            "errors": [
                "Missing browser/WebDriver infrastructure (neither chromedriver nor usable Playwright browser found)"
            ],
        }
    finally:
        server.shutdown()
        server.server_close()


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Verify generated site in a real browser.")
    parser.add_argument("dist_dir", type=Path, help="Path to generated static site directory")
    parser.add_argument("--json", action="store_true", help="Emit JSON report")
    args = parser.parse_args(argv)
    report = verify_in_browser(args.dist_dir)
    if args.json:
        print(json.dumps(report, indent=2, sort_keys=True))
    else:
        status = "PASS" if report["ok"] else "FAIL"
        print(
            f"{status}: engine={report.get('engine')} checks={report.get('checks_run', 0)} "
            f"errors={len(report.get('errors', []))}"
        )
        for err in report.get("errors", []):
            print(f"  - {err}", file=sys.stderr)
    return 0 if report["ok"] else 1


if __name__ == "__main__":
    raise SystemExit(main())
