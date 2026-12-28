#![forbid(unsafe_code)]

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use portfolio_ssg::model::{
    Asset, Measurement, NavItem, Project, Site, SiteMeta, Study, Visibility,
};
use portfolio_ssg::output::build_site;
use portfolio_ssg::svg::{
    build_site_charts, compute_bar_width, render_bar_chart, study_chart_key, BAR_MAX_WIDTH,
    MAX_CHART_BARS, OVERVIEW_CHART_KEY,
};

static TMP_SEQ: AtomicU64 = AtomicU64::new(1);

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(prefix: &str) -> Self {
        let base = std::env::temp_dir();
        let pid = std::process::id();
        for _ in 0..128 {
            let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
            let candidate = base.join(format!("{prefix}-{pid}-{seq}"));
            if fs::create_dir(&candidate).is_ok() {
                return Self(candidate);
            }
        }
        panic!("failed to allocate unique temp dir");
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

#[test]
fn svg_bar_width_bar_cap_and_injection_escaping_follow_spec() {
    assert_eq!(compute_bar_width(0.0, 10.0), 0.0);
    assert_eq!(compute_bar_width(10.0, 10.0), BAR_MAX_WIDTH);
    assert!((compute_bar_width(5.0, 10.0) - BAR_MAX_WIDTH * 0.5).abs() < 1e-9);
    assert_eq!(compute_bar_width(5.0, 0.0), 0.0);
    assert_eq!(compute_bar_width(f64::NAN, 10.0), 0.0);

    // Empty and all-zero datasets omit chart
    assert!(render_bar_chart("Empty", "Desc", &[]).is_none());
    let zero_m = Measurement::new(1, "z", "alpha", "Zero", 0.0, "ms", "w", "e", "c", "ev")
        .expect("valid zero");
    assert!(render_bar_chart("Zeros", "Desc", &[&zero_m]).is_none());

    // Bounded bar cap verified by counting actual data bars + active payload escaping
    let many: Vec<Measurement> = (1..=(MAX_CHART_BARS + 8))
        .map(|i| {
            Measurement::new(
                i as u32,
                &format!("m-{i}"),
                "alpha",
                &format!("Metric <script>é{i}</script> & \"onload=x\" very long unicode label"),
                (i as f64) * 1_000_000.0,
                "patterns/sec-long",
                "w",
                "e",
                "c",
                "ev",
            )
            .expect("m")
        })
        .collect();
    let refs: Vec<&Measurement> = many.iter().collect();
    let chart = render_bar_chart(
        "Title <script>alert(1)</script> with extra long text beyond sixty characters total",
        "Desc <foreignObject onload=\"alert(1)\">x</foreignObject>",
        &refs,
    )
    .expect("chart");
    assert_eq!(chart.width, 720);
    assert_eq!(chart.height, 56 + (MAX_CHART_BARS as u32) * 34 + 24);
    assert_eq!(
        chart.svg.matches("fill=\"#1d4ed8\"/>").count(),
        MAX_CHART_BARS
    );
    assert!(!chart.svg.contains("<script"));
    assert!(!chart.svg.contains("<foreignObject"));
    assert!(!chart.svg.contains("style="));
    assert!(chart.svg.contains("&lt;script&gt;"));
    assert!(chart.svg.contains("&lt;foreignObject"));
    assert!(chart.svg.contains("..."));
}

#[test]
fn study_slug_matching_overview_name_does_not_overwrite_overview_chart() {
    let meta = SiteMeta::new(
        "Site",
        "Tag",
        "Author",
        "Desc",
        "https://anuragmanoj.github.io",
        "https://github.com/anuragmanoj",
    )
    .expect("meta");
    let proj = Project::new(
        1,
        "benchmarks-speedup",
        "Speedup Study",
        "systems",
        Visibility::Private,
        "anuragmanoj/benchmarks-speedup",
        "Summary",
        "Description",
        None,
    )
    .expect("proj");
    let study = Study::new(
        1,
        "benchmarks-speedup",
        "Speedup Study Title",
        "Method",
        "Limits",
        Some("Study Chart Title"),
        Some("Study Chart Caption"),
    )
    .expect("study");
    let meas = Measurement::new(
        1,
        "m1",
        "benchmarks-speedup",
        "Ratio",
        12.5,
        "x",
        "w",
        "e",
        "c",
        "ev",
    )
    .expect("m");
    let site = Site::new(
        meta,
        vec![NavItem::new(1, "Home", "/", false).expect("nav")],
        vec![proj],
        vec![study],
        vec![meas],
        vec![Asset::new("assets/site.css", "text/css", "CSS").expect("css")],
    )
    .expect("site");

    let charts = build_site_charts(&site);
    assert!(charts.contains_key(OVERVIEW_CHART_KEY));
    assert!(charts.contains_key(&study_chart_key("benchmarks-speedup")));
    assert_eq!(charts.len(), 2);
}

#[test]
fn full_site_build_emits_responsive_css_svg_charts_and_data_tables() {
    let guard = TempDirGuard::new("portfolio-ssg-pres");
    let out = guard.0.join("dist");

    let report = build_site(
        &repo_root().join("content"),
        &repo_root().join("assets"),
        &out,
    )
    .expect("build full site");
    assert_eq!(report.pages_written, 31);
    assert_eq!(report.assets_written, 1);
    assert_eq!(report.charts_written, 15); // 1 overview + 14 study charts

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
}
