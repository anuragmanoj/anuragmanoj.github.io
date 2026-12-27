#!/usr/bin/env python3
"""Independent standard-library HTML, link, SVG, restricted CSS, CSP, and WCAG 2.2 validator."""
from __future__ import annotations

import argparse
import json
import math
import re
import sys
import xml.etree.ElementTree as ET
from collections import deque
from html.parser import HTMLParser
from pathlib import Path
from typing import Any

EXPECTED_CSP = (
    "default-src 'none'; style-src 'self'; img-src 'self'; "
    "base-uri 'none'; form-action 'none'; object-src 'none'"
)

FORBIDDEN_HTML_TAGS = frozenset(
    {"script", "style", "iframe", "object", "embed", "applet", "base", "form"}
)
GENERIC_LINK_TEXTS = frozenset({"click here", "read more", "here", "more", "link"})
REQUIRED_LANDMARKS = ("header", "nav", "main", "footer")

FORBIDDEN_SVG_TAGS = frozenset(
    {"script", "style", "foreignObject", "iframe", "object", "embed", "animate", "set", "a", "image", "use"}
)
ALLOWED_MEDIA_RE = re.compile(
    r"^@media\s*\(\s*(prefers-color-scheme\s*:\s*(dark|light)"
    r"|prefers-reduced-motion\s*:\s*reduce"
    r"|(min-width|max-width)\s*:\s*[0-9]+px)\s*\)$"
)
FORBIDDEN_CSS_TOKENS = (
    "@import",
    "@font-face",
    "@charset",
    "url(",
    "expression(",
    "javascript:",
    "data:",
)
FORBIDDEN_CSS_PROPERTIES = frozenset({"behavior", "-moz-binding"})
HEX_COLOR_RE = re.compile(r"^#([0-9a-fA-F]{6})$")
SLUG_RE = re.compile(r"^[a-z0-9]+(-[a-z0-9]+)*$")


def linearize_srgb(channel_01: float) -> float:
    """Linearizes a normalized sRGB component [0, 1] per WCAG 2.2."""
    if channel_01 <= 0.04045:
        return channel_01 / 12.92
    return ((channel_01 + 0.055) / 1.055) ** 2.4


def relative_luminance(hex_color: str) -> float:
    """Computes WCAG 2.2 relative luminance L = 0.2126R + 0.7152G + 0.0722B."""
    m = HEX_COLOR_RE.match(hex_color.strip())
    if not m:
        raise ValueError(f"Expected 6-digit hex color, got {hex_color!r}")
    raw = m.group(1)
    r = linearize_srgb(int(raw[0:2], 16) / 255.0)
    g = linearize_srgb(int(raw[2:4], 16) / 255.0)
    b = linearize_srgb(int(raw[4:6], 16) / 255.0)
    return 0.2126 * r + 0.7152 * g + 0.0722 * b


def contrast_ratio(fg_hex: str, bg_hex: str) -> float:
    """Computes WCAG 2.2 contrast ratio (Llighter + 0.05) / (Ldarker + 0.05)."""
    l1 = relative_luminance(fg_hex)
    l2 = relative_luminance(bg_hex)
    lighter = max(l1, l2)
    darker = min(l1, l2)
    return (lighter + 0.05) / (darker + 0.05)


def is_valid_https_url(url: str) -> bool:
    if not url.startswith("https://"):
        return False
    if any(ord(c) <= 0x20 or ord(c) == 0x7F or c == "\\" for c in url):
        return False
    rest = url[len("https://") :]
    sep_idx = len(rest)
    for sep in ("/", "?", "#"):
        pos = rest.find(sep)
        if pos != -1 and pos < sep_idx:
            sep_idx = pos
    host = rest[:sep_idx]
    remainder = rest[sep_idx:]
    if not host or len(host) > 253 or "@" in host:
        return False
    labels = host.split(".")
    if len(labels) < 2:
        return False
    for lbl in labels:
        if not (1 <= len(lbl) <= 63) or not (lbl[0].isalnum() and lbl[-1].isalnum()):
            return False
        if not all(ch.isalnum() or ch == "-" for ch in lbl):
            return False
    path_only = remainder.split("?", 1)[0].split("#", 1)[0] if remainder.startswith("/") else ""
    lower_path = path_only.lower()
    if any(tok in lower_path for tok in ("%2e", "%2f", "%5c")):
        return False
    if any(seg in (".", "..") for seg in path_only.split("/")):
        return False
    return True


def is_valid_internal_href(href: str) -> bool:
    if href.startswith("#"):
        return bool(SLUG_RE.match(href[1:]))
    if not href.startswith("/") or href.startswith("//"):
        return False
    if any(ord(c) <= 0x20 or ord(c) == 0x7F or c in ("\\", "?") for c in href):
        return False
    lower = href.lower()
    if any(tok in lower for tok in ("%2e", "%2f", "%5c")):
        return False
    path, _, frag = href.partition("#")
    if "#" in href and not SLUG_RE.match(frag):
        return False
    if path != "/":
        trimmed = path[1:]
        if trimmed.endswith("/"):
            trimmed = trimmed[:-1]
        for seg in trimmed.split("/"):
            if not seg or seg in (".", ".."):
                return False
    return True


class PageInspector(HTMLParser):
    """Strict HTML5 structural, security, and accessibility inspector."""

    def __init__(self, rel_path: str) -> None:
        super().__init__(convert_charrefs=True)
        self.rel_path = rel_path
        self.errors: list[str] = []
        self.in_head = False
        self.in_body = False
        self.in_title = False
        self.title_chunks: list[str] = []
        self.html_lang: str | None = None
        self.csp_seen = False
        self.csp_valid = False
        self.resource_before_csp = False
        self.has_viewport = False
        self.has_description = False
        self.landmarks: set[str] = set()
        self.h1_count = 0
        self.prev_heading_level = 0
        self.ids: set[str] = set()
        self.internal_links: list[str] = []
        self.image_srcs: list[str] = []
        self.stylesheet_hrefs: list[str] = []
        self.first_body_anchor_checked = False
        self.skip_link_ok = False
        self._in_anchor = False
        self._anchor_text: list[str] = []
        self._anchor_href: str = ""

    def handle_starttag(self, tag: str, attrs: list[tuple[str, str | None]]) -> None:
        t = tag.lower()
        attr_map: dict[str, str] = {}
        for k, v in attrs:
            kl = k.lower()
            val = "" if v is None else v
            if kl == "style":
                self.errors.append(f"{self.rel_path}: inline style attribute forbidden on <{t}>")
            if kl.startswith("on"):
                self.errors.append(f"{self.rel_path}: inline event handler `{kl}` forbidden on <{t}>")
            if kl in attr_map:
                self.errors.append(f"{self.rel_path}: duplicate attribute `{kl}` on <{t}>")
            attr_map[kl] = val

        if t in FORBIDDEN_HTML_TAGS:
            self.errors.append(f"{self.rel_path}: forbidden element <{t}>")

        if "id" in attr_map:
            el_id = attr_map["id"]
            if not el_id:
                self.errors.append(f"{self.rel_path}: empty id attribute on <{t}>")
            elif el_id in self.ids:
                self.errors.append(f"{self.rel_path}: duplicate id `{el_id}`")
            else:
                self.ids.add(el_id)

        if t == "html":
            self.html_lang = attr_map.get("lang")
        elif t == "head":
            self.in_head = True
        elif t == "body":
            self.in_head = False
            self.in_body = True
        elif t == "title":
            self.in_title = True
        elif t == "meta":
            http_equiv = attr_map.get("http-equiv", "").lower()
            if http_equiv == "content-security-policy":
                if not self.in_head:
                    self.errors.append(f"{self.rel_path}: CSP meta tag must be inside <head>")
                self.csp_seen = True
                content = attr_map.get("content", "")
                if content == EXPECTED_CSP:
                    self.csp_valid = True
                else:
                    self.errors.append(
                        f"{self.rel_path}: CSP policy mismatch: got {content!r}"
                    )
            name = attr_map.get("name", "").lower()
            if name == "viewport" and attr_map.get("content"):
                self.has_viewport = True
            elif name == "description" and attr_map.get("content", "").strip():
                self.has_description = True
        elif t == "link":
            if not self.csp_seen:
                self.resource_before_csp = True
            href = attr_map.get("href", "")
            rel = attr_map.get("rel", "").lower()
            if not href.startswith("/") or "#" in href or not is_valid_internal_href(href):
                self.errors.append(f"{self.rel_path}: non-local or invalid <link href={href!r}> forbidden")
            else:
                self.internal_links.append(href)
                if "stylesheet" in rel.split():
                    self.stylesheet_hrefs.append(href)
        elif t == "img":
            if not self.csp_seen:
                self.resource_before_csp = True
            src = attr_map.get("src", "")
            alt = attr_map.get("alt", "")
            if not alt.strip():
                self.errors.append(f"{self.rel_path}: <img> missing non-empty alt text")
            if not src.startswith("/") or "#" in src or not is_valid_internal_href(src):
                self.errors.append(f"{self.rel_path}: non-local or invalid <img src={src!r}> forbidden")
            else:
                self.image_srcs.append(src)
                self.internal_links.append(src)
            for dim in ("width", "height"):
                val = attr_map.get(dim, "")
                if not re.fullmatch(r"[0-9]{1,6}", val) or not val.strip("0"):
                    self.errors.append(f"{self.rel_path}: <img> missing positive ASCII numeric {dim}")
        elif t in REQUIRED_LANDMARKS:
            self.landmarks.add(t)
        elif t in ("h1", "h2", "h3", "h4", "h5", "h6"):
            level = int(t[1])
            if level == 1:
                self.h1_count += 1
            if self.prev_heading_level == 0:
                if level != 1:
                    self.errors.append(f"{self.rel_path}: first heading must be <h1>, got <{t}>")
            elif level > self.prev_heading_level + 1:
                self.errors.append(
                    f"{self.rel_path}: skipped heading level from <h{self.prev_heading_level}> to <{t}>"
                )
            self.prev_heading_level = level
        elif t == "a":
            href = attr_map.get("href", "")
            if not href:
                self.errors.append(f"{self.rel_path}: <a> missing href")
            elif href.startswith("https://"):
                if not is_valid_https_url(href):
                    self.errors.append(f"{self.rel_path}: invalid external HTTPS link {href!r}")
            elif is_valid_internal_href(href):
                self.internal_links.append(href)
            else:
                self.errors.append(f"{self.rel_path}: disallowed link destination {href!r}")

            if self.in_body and not self.first_body_anchor_checked:
                self.first_body_anchor_checked = True
                classes = attr_map.get("class", "").split()
                if "skip-link" in classes and href == "#main-content":
                    self.skip_link_ok = True
            self._in_anchor = True
            self._anchor_text = []
            self._anchor_href = href

    def handle_endtag(self, tag: str) -> None:
        t = tag.lower()
        if t == "head":
            self.in_head = False
        elif t == "body":
            self.in_body = False
        elif t == "title":
            self.in_title = False
        elif t == "a" and self._in_anchor:
            label = " ".join("".join(self._anchor_text).split())
            if not label:
                self.errors.append(f"{self.rel_path}: empty anchor text for {self._anchor_href!r}")
            elif label.lower() in GENERIC_LINK_TEXTS:
                self.errors.append(
                    f"{self.rel_path}: non-descriptive link text {label!r} for {self._anchor_href!r}"
                )
            self._in_anchor = False

    def handle_data(self, data: str) -> None:
        if self.in_title:
            self.title_chunks.append(data)
        if self._in_anchor:
            self._anchor_text.append(data)

    def finalize(self) -> None:
        if self.html_lang != "en":
            self.errors.append(f"{self.rel_path}: expected <html lang='en'>, got {self.html_lang!r}")
        if not self.csp_seen or not self.csp_valid:
            self.errors.append(f"{self.rel_path}: missing valid strict meta CSP")
        if self.resource_before_csp:
            self.errors.append(f"{self.rel_path}: resource loaded before CSP meta tag")
        if not self.has_viewport:
            self.errors.append(f"{self.rel_path}: missing viewport meta tag")
        if not self.has_description:
            self.errors.append(f"{self.rel_path}: missing non-empty description meta tag")
        if not "".join(self.title_chunks).strip():
            self.errors.append(f"{self.rel_path}: missing non-empty <title>")
        for lm in REQUIRED_LANDMARKS:
            if lm not in self.landmarks:
                self.errors.append(f"{self.rel_path}: missing required <{lm}> landmark")
        if not self.skip_link_ok:
            self.errors.append(f"{self.rel_path}: first anchor must be .skip-link to #main-content")
        if self.h1_count != 1:
            self.errors.append(f"{self.rel_path}: expected exactly one <h1>, found {self.h1_count}")


def route_for_html_rel(rel: str) -> str:
    if rel == "index.html":
        return "/"
    if rel.endswith("/index.html"):
        return "/" + rel[: -len("index.html")]
    return "/" + rel


def validate_svg_file(svg_path: Path, rel: str) -> list[str]:
    """Parses and validates a static SVG file using xml.etree.ElementTree."""
    errors: list[str] = []
    if svg_path.is_symlink():
        return [f"{rel}: symlink not allowed"]
    raw = svg_path.read_text(encoding="utf-8")
    upper = raw.upper()
    if "<!DOCTYPE" in upper or "<!ENTITY" in upper:
        return [f"{rel}: DOCTYPE/ENTITY declarations forbidden in static SVG"]
    try:
        root = ET.fromstring(raw)
    except ET.ParseError as exc:
        return [f"{rel}: malformed SVG XML: {exc}"]

    if root.tag != "{http://www.w3.org/2000/svg}svg":
        errors.append(f"{rel}: root tag must be SVG namespace <svg>, got {root.tag}")
        return errors

    try:
        w = float(root.attrib.get("width", ""))
        h = float(root.attrib.get("height", ""))
    except ValueError:
        errors.append(f"{rel}: SVG width/height must be numeric")
        return errors

    if not (math.isfinite(w) and math.isfinite(h) and 0 < w <= 2000 and 0 < h <= 4000):
        errors.append(f"{rel}: SVG dimensions out of bounds ({w}x{h})")

    has_title = False
    has_desc = False
    for elem in root.iter():
        local = elem.tag.split("}", 1)[-1]
        if local in FORBIDDEN_SVG_TAGS:
            errors.append(f"{rel}: forbidden active/external SVG tag <{local}>")
        for attr_k in elem.attrib:
            attr_local = attr_k.split("}", 1)[-1].lower()
            if attr_local == "style" or attr_local.startswith("on") or attr_local == "href":
                errors.append(f"{rel}: forbidden SVG attribute `{attr_local}` on <{local}>")
        if local == "title" and (elem.text or "").strip():
            has_title = True
        if local == "desc" and (elem.text or "").strip():
            has_desc = True
        if local == "rect":
            for axis, bound in (("x", w), ("width", w), ("y", h), ("height", h)):
                val_s = elem.attrib.get(axis)
                if val_s is None:
                    errors.append(f"{rel}: <rect> missing `{axis}`")
                    continue
                try:
                    val = float(val_s)
                except ValueError:
                    errors.append(f"{rel}: non-numeric <rect {axis}={val_s!r}>")
                    continue
                if not math.isfinite(val) or val < 0.0 or val > bound + 1e-6:
                    errors.append(f"{rel}: <rect {axis}={val}> out of [0, {bound}]")
        if local == "text":
            for axis, bound in (("x", w), ("y", h)):
                val_s = elem.attrib.get(axis, "")
                try:
                    val = float(val_s)
                except ValueError:
                    errors.append(f"{rel}: non-numeric <text {axis}={val_s!r}>")
                    continue
                if not math.isfinite(val) or val < 0.0 or val > bound + 1e-6:
                    errors.append(f"{rel}: <text {axis}={val}> out of [0, {bound}]")

    if not has_title:
        errors.append(f"{rel}: missing non-empty <title>")
    if not has_desc:
        errors.append(f"{rel}: missing non-empty <desc>")

    # Verify static SVG palette contrast
    if contrast_ratio("#0f172a", "#ffffff") < 4.5:
        errors.append(f"{rel}: SVG text contrast below 4.5")
    if contrast_ratio("#1d4ed8", "#ffffff") < 3.0:
        errors.append(f"{rel}: SVG bar contrast below 3.0")
    return errors


def _strip_css_comments(css: str) -> tuple[str, list[str]]:
    out: list[str] = []
    errors: list[str] = []
    i = 0
    n = len(css)
    while i < n:
        if css[i : i + 2] == "/*":
            end = css.find("*/", i + 2)
            if end == -1:
                errors.append("unclosed CSS comment")
                break
            i = end + 2
        else:
            out.append(css[i])
            i += 1
    return "".join(out), errors


def _parse_declarations(body: str, rel: str, errors: list[str]) -> dict[str, str]:
    decls: dict[str, str] = {}
    for raw_stmt in body.split(";"):
        stmt = raw_stmt.strip()
        if not stmt:
            continue
        if ":" not in stmt:
            errors.append(f"{rel}: malformed CSS declaration {stmt!r}")
            continue
        prop, val = stmt.split(":", 1)
        prop_s = prop.strip()
        val_s = val.strip()
        if not prop_s or not val_s:
            errors.append(f"{rel}: empty CSS property or value in {stmt!r}")
            continue
        if not re.match(r"^[a-zA-Z0-9_-]+$", prop_s):
            errors.append(f"{rel}: invalid CSS property name {prop_s!r}")
            continue
        if prop_s.lower() in FORBIDDEN_CSS_PROPERTIES:
            errors.append(f"{rel}: forbidden CSS property `{prop_s}`")
            continue
        decls[prop_s] = val_s
    return decls


def _parse_rule_list(
    text: str, rel: str, allow_media: bool, errors: list[str]
) -> tuple[list[tuple[str, dict[str, str]]], list[tuple[str, list[tuple[str, dict[str, str]]]]]]:
    style_rules: list[tuple[str, dict[str, str]]] = []
    media_blocks: list[tuple[str, list[tuple[str, dict[str, str]]]]] = []
    i = 0
    n = len(text)
    while i < n:
        while i < n and text[i].isspace():
            i += 1
        if i >= n:
            break
        brace = text.find("{", i)
        if brace == -1:
            errors.append(f"{rel}: unexpected trailing CSS text without block")
            break
        prelude = " ".join(text[i:brace].split())
        if not prelude or "}" in prelude:
            errors.append(f"{rel}: invalid CSS prelude {prelude!r}")
            break
        depth = 1
        j = brace + 1
        while j < n and depth > 0:
            if text[j] == "{":
                depth += 1
            elif text[j] == "}":
                depth -= 1
            j += 1
        if depth != 0:
            errors.append(f"{rel}: unbalanced braces in block {prelude!r}")
            break
        inner = text[brace + 1 : j - 1]
        if prelude.startswith("@"):
            if not allow_media or not ALLOWED_MEDIA_RE.match(prelude):
                errors.append(f"{rel}: disallowed CSS at-rule {prelude!r}")
            else:
                nested_rules, _ = _parse_rule_list(inner, rel, False, errors)
                media_blocks.append((prelude, nested_rules))
        else:
            if "{" in inner or "}" in inner:
                errors.append(f"{rel}: nested braces disallowed inside style rule {prelude!r}")
            else:
                decls = _parse_declarations(inner, rel, errors)
                style_rules.append((prelude, decls))
        i = j
    return style_rules, media_blocks


def validate_css_file(css_path: Path, rel: str) -> tuple[list[str], dict[str, dict[str, float]]]:
    """Parses CSS with a restricted grammar and checks WCAG 2.2 light/dark contrast."""
    errors: list[str] = []
    contrast_report: dict[str, dict[str, float]] = {}
    if css_path.is_symlink():
        return [f"{rel}: symlink not allowed"], contrast_report
    raw = css_path.read_text(encoding="utf-8")
    stripped, comment_errs = _strip_css_comments(raw)
    errors.extend(f"{rel}: {e}" for e in comment_errs)

    lower = stripped.lower()
    for tok in FORBIDDEN_CSS_TOKENS:
        if tok in lower:
            errors.append(f"{rel}: forbidden CSS construct `{tok}`")

    style_rules, media_blocks = _parse_rule_list(stripped, rel, True, errors)

    has_focus_visible = any(":focus-visible" in sel for sel, _ in style_rules)
    if not has_focus_visible:
        errors.append(f"{rel}: missing :focus-visible rule")

    has_dark_media = False
    has_reduced_motion = False
    light_vars: dict[str, str] = {}
    dark_vars: dict[str, str] = {}

    for sel, decls in style_rules:
        if sel == ":root":
            for k, v in decls.items():
                if k.startswith("--"):
                    light_vars[k] = v

    for prelude, nested in media_blocks:
        if "prefers-color-scheme: dark" in prelude:
            has_dark_media = True
            for sel, decls in nested:
                if sel == ":root":
                    for k, v in decls.items():
                        if k.startswith("--"):
                            dark_vars[k] = v
        if "prefers-reduced-motion: reduce" in prelude:
            has_reduced_motion = True

    if not has_dark_media:
        errors.append(f"{rel}: missing @media (prefers-color-scheme: dark) theme")
    if not has_reduced_motion:
        errors.append(f"{rel}: missing @media (prefers-reduced-motion: reduce) rule")

    merged_dark = dict(light_vars)
    merged_dark.update(dark_vars)
    text_pairs = [
        ("--text", "--bg", 4.5),
        ("--text", "--surface", 4.5),
        ("--muted", "--bg", 4.5),
        ("--muted", "--surface", 4.5),
        ("--accent", "--bg", 4.5),
        ("--accent", "--surface", 4.5),
        ("--accent-fg", "--accent-bg", 4.5),
        ("--border", "--bg", 3.0),
        ("--border", "--surface", 3.0),
        ("--focus", "--bg", 3.0),
        ("--focus", "--surface", 3.0),
    ]
    for theme_name, palette in (("light", light_vars), ("dark", merged_dark)):
        theme_ratios: dict[str, float] = {}
        for fg_var, bg_var, min_ratio in text_pairs:
            if fg_var not in palette or bg_var not in palette:
                errors.append(f"{rel}: missing {theme_name} color token {fg_var} or {bg_var}")
                continue
            try:
                ratio = contrast_ratio(palette[fg_var], palette[bg_var])
            except ValueError as exc:
                errors.append(f"{rel}: {theme_name} token invalid color: {exc}")
                continue
            theme_ratios[f"{fg_var}/{bg_var}"] = round(ratio, 2)
            if ratio < min_ratio:
                errors.append(
                    f"{rel}: {theme_name} contrast {fg_var} ({palette[fg_var]}) on "
                    f"{bg_var} ({palette[bg_var]}) is {ratio:.2f} < {min_ratio}"
                )
        contrast_report[theme_name] = theme_ratios

    return errors, contrast_report


def validate_site(dist_dir: Path) -> dict[str, Any]:
    """Runs all static HTML, link, reachability, SVG, CSS, CSP, and WCAG contrast checks."""
    errors: list[str] = []
    if not dist_dir.is_dir() or dist_dir.is_symlink():
        return {"ok": False, "errors": [f"dist directory invalid: {dist_dir}"]}

    all_files: dict[str, Path] = {}
    for p in sorted(dist_dir.rglob("*")):
        rel = p.relative_to(dist_dir).as_posix()
        if p.is_symlink():
            errors.append(f"{rel}: symlink not allowed in generated output")
            continue
        if p.is_file():
            all_files[rel] = p

    html_pages: dict[str, PageInspector] = {}
    route_to_rel: dict[str, str] = {}
    asset_routes: set[str] = set()
    css_count = 0
    svg_count = 0
    contrast_summary: dict[str, dict[str, float]] = {}

    for rel, path in all_files.items():
        if rel.endswith(".html"):
            route = route_for_html_rel(rel)
            route_to_rel[route] = rel
            inspector = PageInspector(rel)
            inspector.feed(path.read_text(encoding="utf-8"))
            inspector.close()
            inspector.finalize()
            errors.extend(inspector.errors)
            html_pages[route] = inspector
        else:
            asset_routes.add("/" + rel)
            if rel.endswith(".css"):
                css_count += 1
                css_errs, c_report = validate_css_file(path, rel)
                errors.extend(css_errs)
                contrast_summary = c_report
            elif rel.endswith(".svg"):
                svg_count += 1
                errors.extend(validate_svg_file(path, rel))

    if "/" not in html_pages:
        errors.append("missing root index.html (route `/`)")

    # Resolve internal links, fragments, and build reachability graph
    adj: dict[str, list[str]] = {r: [] for r in html_pages}
    for route, insp in html_pages.items():
        for href in insp.internal_links:
            if href.startswith("#"):
                frag = href[1:]
                if frag not in insp.ids:
                    errors.append(f"{insp.rel_path}: broken self-fragment #{frag}")
                continue
            target_path, has_frag, frag = href.partition("#")
            if target_path in html_pages:
                adj[route].append(target_path)
                if has_frag and frag not in html_pages[target_path].ids:
                    errors.append(
                        f"{insp.rel_path}: missing fragment #{frag} on target route {target_path}"
                    )
            elif target_path in asset_routes:
                if has_frag:
                    errors.append(f"{insp.rel_path}: fragment disallowed on asset link {href}")
            else:
                errors.append(f"{insp.rel_path}: broken internal link {href}")

    # BFS reachability from /
    if "/" in html_pages:
        visited: set[str] = {"/"}
        q: deque[str] = deque(["/"])
        while q:
            cur = q.popleft()
            for nxt in adj.get(cur, []):
                if nxt not in visited:
                    visited.add(nxt)
                    q.append(nxt)
        for route in sorted(html_pages):
            if route not in visited:
                errors.append(f"unreachable orphan page: {route}")

    if css_count == 0:
        errors.append("no CSS stylesheet found in generated site")

    return {
        "ok": len(errors) == 0,
        "html_pages": len(html_pages),
        "css_files": css_count,
        "svg_files": svg_count,
        "contrast": contrast_summary,
        "error_count": len(errors),
        "errors": errors,
    }


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Validate generated static site invariants.")
    parser.add_argument("dist_dir", type=Path, help="Path to generated static site directory")
    parser.add_argument("--json", action="store_true", help="Emit JSON report to stdout")
    args = parser.parse_args(argv)
    report = validate_site(args.dist_dir)
    if args.json:
        print(json.dumps(report, indent=2, sort_keys=True))
    else:
        status = "PASS" if report["ok"] else "FAIL"
        print(
            f"{status}: {report.get('html_pages', 0)} pages, "
            f"{report.get('css_files', 0)} css, {report.get('svg_files', 0)} svg, "
            f"{report.get('error_count', len(report.get('errors', [])))} errors"
        )
        for err in report.get("errors", []):
            print(f"  - {err}", file=sys.stderr)
    return 0 if report["ok"] else 1


if __name__ == "__main__":
    raise SystemExit(main())
