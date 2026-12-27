#![forbid(unsafe_code)]

//! Accessible, bounded static SVG horizontal bar chart generator.

use std::collections::BTreeMap;

use crate::model::{Measurement, Site};
use crate::render::{format_metric_value, push_escaped, ChartPlacement};
use crate::routes::{
    benchmark_speedup_series, study_chart_route, study_chart_series, BENCHMARKS_CHART_ROUTE,
};

/// Fixed SVG viewport width in pixels.
pub const SVG_WIDTH: u32 = 720;
/// Maximum horizontal bar width in pixels (`W` in `w = W * value / max`).
pub const BAR_MAX_WIDTH: f64 = 340.0;
/// Maximum bars rendered per static SVG chart to guarantee bounded coordinates.
pub const MAX_CHART_BARS: usize = 32;

const TOP_PAD: u32 = 56;
const ROW_HEIGHT: u32 = 34;
const BOTTOM_PAD: u32 = 24;
const MAX_TITLE_CHARS: usize = 60;
const MAX_LABEL_CHARS: usize = 24;
const MAX_VALUE_CHARS: usize = 14;

/// Computed SVG chart output with exact pixel dimensions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GeneratedSvg {
    pub width: u32,
    pub height: u32,
    pub svg: String,
}

pub const OVERVIEW_CHART_KEY: &str = "overview:benchmarks-speedup";

/// Returns the namespaced chart map key for a project study chart.
pub fn study_chart_key(slug: &str) -> String {
    format!("study:{slug}")
}

fn truncate_text(text: &str, max_chars: usize) -> String {
    let count = text.chars().count();
    if count <= max_chars {
        text.to_string()
    } else if max_chars <= 3 {
        text.chars().take(max_chars).collect()
    } else {
        let mut out: String = text.chars().take(max_chars - 3).collect();
        out.push_str("...");
        out
    }
}

/// Computes bounded bar width `W * value / max_value` when `max_value > 0`, otherwise `0.0`.
pub fn compute_bar_width(value: f64, max_value: f64) -> f64 {
    if !value.is_finite() || !max_value.is_finite() || value <= 0.0 || max_value <= 0.0 {
        return 0.0;
    }
    let scaled = BAR_MAX_WIDTH * (value / max_value);
    if !scaled.is_finite() {
        return 0.0;
    }
    scaled.clamp(0.0, BAR_MAX_WIDTH)
}

/// Renders a horizontal bar chart from a fixed static SVG template.
/// Returns `None` for empty datasets or when no value is strictly positive.
pub fn render_bar_chart(title: &str, desc: &str, rows: &[&Measurement]) -> Option<GeneratedSvg> {
    if rows.is_empty() {
        return None;
    }
    let slice = &rows[..rows.len().min(MAX_CHART_BARS)];
    let mut max_val = 0.0_f64;
    for m in slice {
        let v = m.value();
        if !v.is_finite() || v < 0.0 {
            return None;
        }
        if v > max_val {
            max_val = v;
        }
    }
    if max_val <= 0.0 {
        return None;
    }

    let height = TOP_PAD + (slice.len() as u32) * ROW_HEIGHT + BOTTOM_PAD;
    let mut out = String::with_capacity(512 + slice.len() * 256);

    out.push_str("<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 ");
    out.push_str(&SVG_WIDTH.to_string());
    out.push(' ');
    out.push_str(&height.to_string());
    out.push_str("\" width=\"");
    out.push_str(&SVG_WIDTH.to_string());
    out.push_str("\" height=\"");
    out.push_str(&height.to_string());
    out.push_str("\" role=\"img\" aria-labelledby=\"chart-title chart-desc\">\n");

    out.push_str("<title id=\"chart-title\">");
    push_escaped(&mut out, title);
    out.push_str("</title>\n<desc id=\"chart-desc\">");
    push_escaped(&mut out, desc);
    out.push_str("</desc>\n");

    out.push_str("<rect x=\"0\" y=\"0\" width=\"");
    out.push_str(&SVG_WIDTH.to_string());
    out.push_str("\" height=\"");
    out.push_str(&height.to_string());
    out.push_str("\" rx=\"8\" fill=\"#ffffff\" stroke=\"#64748b\" stroke-width=\"1\"/>\n");

    out.push_str(
        "<text x=\"16\" y=\"34\" fill=\"#0f172a\" font-family=\"system-ui, sans-serif\" font-size=\"16\" font-weight=\"700\">",
    );
    let visible_title = truncate_text(title, MAX_TITLE_CHARS);
    push_escaped(&mut out, &visible_title);
    out.push_str("</text>\n");

    for (idx, m) in slice.iter().enumerate() {
        let y = TOP_PAD + (idx as u32) * ROW_HEIGHT;
        let text_y = y + 16;
        let rect_y = y + 2;
        let label = truncate_text(m.metric(), MAX_LABEL_CHARS);
        let bar_w = compute_bar_width(m.value(), max_val);
        let raw_val = format!("{} {}", format_metric_value(m.value()), m.unit());
        let val_label = truncate_text(&raw_val, MAX_VALUE_CHARS);

        out.push_str("<text x=\"16\" y=\"");
        out.push_str(&text_y.to_string());
        out.push_str("\" fill=\"#0f172a\" font-family=\"system-ui, sans-serif\" font-size=\"12\">");
        push_escaped(&mut out, &label);
        out.push_str("</text>\n");

        out.push_str("<rect x=\"248\" y=\"");
        out.push_str(&rect_y.to_string());
        out.push_str("\" width=\"340\" height=\"18\" rx=\"3\" fill=\"#e2e8f0\"/>\n");

        out.push_str("<rect x=\"248\" y=\"");
        out.push_str(&rect_y.to_string());
        out.push_str("\" width=\"");
        out.push_str(&format!("{bar_w:.2}"));
        out.push_str("\" height=\"18\" rx=\"3\" fill=\"#1d4ed8\"/>\n");

        out.push_str("<text x=\"598\" y=\"");
        out.push_str(&text_y.to_string());
        out.push_str(
            "\" fill=\"#0f172a\" font-family=\"ui-monospace, monospace\" font-size=\"12\">",
        );
        push_escaped(&mut out, &val_label);
        out.push_str("</text>\n");
    }

    out.push_str("</svg>\n");
    Some(GeneratedSvg {
        width: SVG_WIDTH,
        height,
        svg: out,
    })
}

/// Generates all static SVG charts for a validated `Site`.
pub fn build_site_charts(site: &Site) -> BTreeMap<String, (ChartPlacement, String)> {
    let mut charts = BTreeMap::new();

    let speedups = benchmark_speedup_series(site);
    if !speedups.is_empty() {
        let title = "Verified Rust vs Python Speedups (x)";
        let desc = "Horizontal bar chart of verified Rust speedup ratios relative to pure-Python baselines; full values appear in the accompanying HTML tables.";
        if let Some(gen) = render_bar_chart(title, desc, &speedups) {
            let caption = if speedups.len() > MAX_CHART_BARS {
                format!(
                    "First {MAX_CHART_BARS} of {} verified speedup ratios (x). Complete data appears in the tables below.",
                    speedups.len()
                )
            } else {
                format!(
                    "Verified speedup ratios (x) across {} measured workloads. Complete data appears in the tables below.",
                    speedups.len()
                )
            };
            charts.insert(
                OVERVIEW_CHART_KEY.to_string(),
                (
                    ChartPlacement {
                        src: BENCHMARKS_CHART_ROUTE.to_string(),
                        alt: format!("{title} bar chart"),
                        caption,
                        width: gen.width,
                        height: gen.height,
                    },
                    gen.svg,
                ),
            );
        }
    }

    for study in site.studies() {
        let (Some(fig_title), Some(fig_caption)) = (study.figure_title(), study.figure_caption())
        else {
            continue;
        };
        let series = study_chart_series(site, study.project_slug());
        if series.is_empty() {
            continue;
        }
        if let Some(gen) = render_bar_chart(fig_title, fig_caption, &series) {
            charts.insert(
                study_chart_key(study.project_slug()),
                (
                    ChartPlacement {
                        src: study_chart_route(study.project_slug()),
                        alt: format!("{fig_title} bar chart"),
                        caption: fig_caption.to_string(),
                        width: gen.width,
                        height: gen.height,
                    },
                    gen.svg,
                ),
            );
        }
    }

    charts
}
