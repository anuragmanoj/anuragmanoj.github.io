#![forbid(unsafe_code)]

use std::fs;
use std::path::PathBuf;

use portfolio_ssg::model::Measurement;
use portfolio_ssg::output::build_site;
use portfolio_ssg::svg::{compute_bar_width, render_bar_chart, BAR_MAX_WIDTH, MAX_CHART_BARS};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

#[test]
fn svg_bar_width_and_empty_dataset_omission_follow_spec() {
    assert_eq!(compute_bar_width(0.0, 10.0), 0.0);
    assert_eq!(compute_bar_width(10.0, 10.0), BAR_MAX_WIDTH);
    assert!((compute_bar_width(5.0, 10.0) - BAR_MAX_WIDTH * 0.5).abs() < 1e-9);
    assert_eq!(compute_bar_width(5.0, 0.0), 0.0);
    assert_eq!(compute_bar_width(f64::NAN, 10.0), 0.0);

    // Empty dataset omits chart
    assert!(render_bar_chart("Empty", "Desc", &[]).is_none());

    // All-zero dataset omits chart
    let zero_m = Measurement::new(1, "z", "alpha", "Zero", 0.0, "ms", "w", "e", "c", "ev")
        .expect("valid zero");
    assert!(render_bar_chart("Zeros", "Desc", &[&zero_m]).is_none());

    // Bounded bar cap at MAX_CHART_BARS
    let many: Vec<Measurement> = (1..=(MAX_CHART_BARS + 8))
        .map(|i| {
            Measurement::new(
                i as u32,
                &format!("m-{i}"),
                "alpha",
                &format!("Metric <{i}> & \"quoted\" with a very long title"),
                i as f64,
                "x",
                "w",
                "e",
                "c",
                "ev",
            )
            .expect("m")
        })
        .collect();
    let refs: Vec<&Measurement> = many.iter().collect();
    let chart = render_bar_chart("Capped <Chart>", "Desc & details", &refs).expect("chart");
    assert_eq!(chart.width, 720);
    assert_eq!(chart.height, 56 + (MAX_CHART_BARS as u32) * 34 + 24);
    assert!(chart.svg.contains("&lt;Chart&gt;"));
    assert!(!chart.svg.contains("<script"));
    assert!(!chart.svg.contains("style="));
    assert!(!chart.svg.contains("<foreignObject"));
}

#[test]
fn full_site_build_emits_responsive_css_svg_charts_and_data_tables() {
    let out = std::env::temp_dir().join(format!("portfolio-ssg-pres-{}", std::process::id()));
    let _ = fs::remove_dir_all(&out);

    let report = build_site(
        &repo_root().join("content"),
        &repo_root().join("assets"),
        &out,
    )
    .expect("build full site");
    assert_eq!(report.pages_written, 29);
    assert_eq!(report.assets_written, 1);
    assert_eq!(report.charts_written, 14); // 1 overview + 13 study charts

    let css = fs::read_to_string(out.join("assets/site.css")).expect("read css");
    assert!(css.contains("prefers-color-scheme: dark"));
    assert!(css.contains("prefers-reduced-motion: reduce"));
    assert!(css.contains(":focus-visible"));
    assert!(!css.contains("@import"));
    assert!(!css.contains("url("));

    let bench_html = fs::read_to_string(out.join("benchmarks/index.html")).expect("read bench");
    assert!(bench_html.contains("/assets/charts/benchmarks-speedup.svg"));
    assert!(bench_html.contains("<table>"));

    let overview_svg =
        fs::read_to_string(out.join("assets/charts/benchmarks-speedup.svg")).expect("read svg");
    assert!(overview_svg.starts_with("<svg xmlns=\"http://www.w3.org/2000/svg\""));
    assert!(overview_svg.contains("<title id=\"chart-title\">"));
    assert!(overview_svg.contains("<desc id=\"chart-desc\">"));

    let _ = fs::remove_dir_all(&out);
}
