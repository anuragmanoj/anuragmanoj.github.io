#![forbid(unsafe_code)]

//! O(H) HTML escaping and semantic page templates with strict meta CSP and zero JS.

use std::collections::{BTreeMap, BTreeSet};

use crate::model::{Measurement, Project, Site, Study, Visibility};
use crate::routes::{project_route, study_route, RouteEntry, RouteIndex, RouteKind};
use crate::STRICT_META_CSP;

/// Rendered HTML page with extracted internal links and fragment IDs for graph verification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenderedPage {
    pub route: String,
    pub output_rel: String,
    pub html: String,
    pub links: Vec<String>,
    pub ids: BTreeSet<String>,
}

/// Optional chart figure descriptors passed into page rendering.
#[derive(Debug, Clone, Default)]
pub struct ChartPlacement {
    pub src: String,
    pub alt: String,
    pub caption: String,
    pub width: u32,
    pub height: u32,
}

/// Appends HTML-escaped text (`&`, `<`, `>`, `"`, `'`) into `out` in O(len).
pub fn push_escaped(out: &mut String, text: &str) {
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            other => out.push(other),
        }
    }
}

/// Returns an HTML-escaped string copy.
pub fn escape_html(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    push_escaped(&mut out, text);
    out
}

/// Canonical deterministic formatter for finite nonnegative measurement values.
pub fn format_metric_value(value: f64) -> String {
    if !value.is_finite() || value <= 0.0 {
        return "0".to_string();
    }
    let raw = format!("{value:.4}");
    let trimmed = raw.trim_end_matches('0').trim_end_matches('.');
    if trimmed.is_empty() || trimmed == "0" || trimmed == "-0" {
        return format!("{value:.2e}");
    }
    trimmed.to_string()
}

struct PageBuilder<'a> {
    out: String,
    links: Vec<String>,
    ids: BTreeSet<String>,
    site: &'a Site,
    route: &'a str,
}

impl<'a> PageBuilder<'a> {
    fn new(site: &'a Site, route: &'a str, page_title: &str, description: &str) -> Self {
        let mut out = String::with_capacity(4096);
        out.push_str("<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n");
        out.push_str("<meta charset=\"utf-8\">\n");
        out.push_str("<meta http-equiv=\"Content-Security-Policy\" content=\"");
        out.push_str(STRICT_META_CSP);
        out.push_str("\">\n");
        out.push_str("<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n");
        out.push_str("<meta name=\"description\" content=\"");
        push_escaped(&mut out, description);
        out.push_str("\">\n<title>");
        push_escaped(&mut out, page_title);
        out.push_str("</title>\n");
        out.push_str("<link rel=\"stylesheet\" href=\"/assets/site.css\">\n");
        out.push_str("</head>\n<body>\n");

        let mut builder = Self {
            out,
            links: Vec::new(),
            ids: BTreeSet::new(),
            site,
            route,
        };
        builder.push_link("/assets/site.css");
        builder.write_header();
        builder
    }

    fn register_id(&mut self, id: &str) {
        self.ids.insert(id.to_string());
    }

    fn push_link(&mut self, href: &str) {
        self.links.push(href.to_string());
    }

    fn write_header(&mut self) {
        self.push_link("#main-content");
        self.out
            .push_str("<a class=\"skip-link\" href=\"#main-content\">Skip to main content</a>\n");
        self.out
            .push_str("<header class=\"site-header\">\n<div class=\"container header-inner\">\n");
        self.push_link("/");
        self.out.push_str("<a class=\"brand\" href=\"/\">");
        push_escaped(&mut self.out, self.site.meta().author());
        self.out.push_str("</a>\n");
        self.out
            .push_str("<nav aria-label=\"Primary\">\n<ul class=\"nav-list\">\n");
        for item in self.site.nav() {
            if !item.is_external() {
                self.push_link(item.href());
            }
            self.out.push_str("<li><a href=\"");
            push_escaped(&mut self.out, item.href());
            self.out.push('"');
            if !item.is_external() && item.href() == self.route {
                self.out.push_str(" aria-current=\"page\"");
            }
            if item.is_external() {
                self.out.push_str(" rel=\"noopener noreferrer\"");
            }
            self.out.push('>');
            push_escaped(&mut self.out, item.label());
            self.out.push_str("</a></li>\n");
        }
        self.out.push_str("</ul>\n</nav>\n</div>\n</header>\n");
        self.register_id("main-content");
        self.out
            .push_str("<main id=\"main-content\" class=\"container\" tabindex=\"-1\">\n");
    }

    fn write_paragraphs(&mut self, text: &str) {
        for para in text.split('\n') {
            let trimmed = para.trim();
            if trimmed.is_empty() {
                continue;
            }
            self.out.push_str("<p>");
            push_escaped(&mut self.out, trimmed);
            self.out.push_str("</p>\n");
        }
    }

    fn write_figure(&mut self, chart: &ChartPlacement) {
        self.push_link(&chart.src);
        self.out
            .push_str("<figure class=\"chart-figure\">\n<img src=\"");
        push_escaped(&mut self.out, &chart.src);
        self.out.push_str("\" alt=\"");
        push_escaped(&mut self.out, &chart.alt);
        self.out.push_str("\" width=\"");
        self.out.push_str(&chart.width.to_string());
        self.out.push_str("\" height=\"");
        self.out.push_str(&chart.height.to_string());
        self.out.push_str("\">\n<figcaption>");
        push_escaped(&mut self.out, &chart.caption);
        self.out.push_str("</figcaption>\n</figure>\n");
    }

    fn write_measurements_table(&mut self, caption: &str, rows: &[&Measurement]) {
        self.out
            .push_str("<div class=\"table-wrap\">\n<table>\n<caption>");
        push_escaped(&mut self.out, caption);
        self.out.push_str("</caption>\n<thead>\n<tr>");
        for col in [
            "Metric",
            "Value",
            "Unit",
            "Workload",
            "Environment",
            "Evidence",
        ] {
            self.out.push_str("<th scope=\"col\">");
            self.out.push_str(col);
            self.out.push_str("</th>");
        }
        self.out.push_str("</tr>\n</thead>\n<tbody>\n");
        for m in rows {
            self.out.push_str("<tr><td>");
            push_escaped(&mut self.out, m.metric());
            self.out.push_str("</td><td class=\"num\">");
            let val = format_metric_value(m.value());
            push_escaped(&mut self.out, &val);
            self.out.push_str("</td><td>");
            push_escaped(&mut self.out, m.unit());
            self.out.push_str("</td><td>");
            push_escaped(&mut self.out, m.workload());
            self.out.push_str("</td><td>");
            push_escaped(&mut self.out, m.environment());
            self.out.push_str("</td><td><code>");
            push_escaped(&mut self.out, m.evidence());
            self.out.push_str("</code></td></tr>\n");
        }
        self.out.push_str("</tbody>\n</table>\n</div>\n");
    }

    fn finish(mut self, output_rel: String) -> RenderedPage {
        self.out
            .push_str("</main>\n<footer class=\"site-footer\">\n<div class=\"container\">\n<p>");
        push_escaped(&mut self.out, self.site.meta().author());
        self.out.push_str(
            " &#8212; Static engineering portfolio built with zero external crates and zero JavaScript.</p>\n",
        );
        self.out.push_str(
            "<p class=\"footer-note\">Security notice: meta Content-Security-Policy restricts scripts, inline styles, and remote assets; HTTP headers are required for frame-ancestors protection.</p>\n",
        );
        self.out.push_str("</div>\n</footer>\n</body>\n</html>\n");
        RenderedPage {
            route: self.route.to_string(),
            output_rel,
            html: self.out,
            links: self.links,
            ids: self.ids,
        }
    }
}

fn visibility_label(vis: Visibility) -> &'static str {
    match vis {
        Visibility::Private => "Private (staging)",
        Visibility::Public => "Public",
    }
}

fn render_home(site: &Site, study_map: &BTreeMap<&str, &Study>) -> RenderedPage {
    let mut b = PageBuilder::new(site, "/", site.meta().title(), site.meta().description());
    b.out.push_str("<section class=\"hero\" id=\"hero\">\n<h1>");
    b.register_id("hero");
    push_escaped(&mut b.out, site.meta().title());
    b.out.push_str("</h1>\n<p class=\"lead\">");
    push_escaped(&mut b.out, site.meta().tagline());
    b.out.push_str("</p>\n<p>");
    push_escaped(&mut b.out, site.meta().description());
    b.out.push_str("</p>\n<dl class=\"stats-grid\">\n");
    for (label, count) in [
        ("Verified Projects", site.projects().len()),
        ("Engineering Studies", site.studies().len()),
        ("Traceable Measurements", site.measurements().len()),
        ("External Runtime Crates", 0usize),
    ] {
        b.out.push_str("<div class=\"stat-card\"><dt>");
        b.out.push_str(label);
        b.out.push_str("</dt><dd>");
        b.out.push_str(&count.to_string());
        b.out.push_str("</dd></div>\n");
    }
    b.out.push_str("</dl>\n</section>\n");

    b.register_id("projects-overview");
    b.out
        .push_str("<section id=\"projects-overview\">\n<h2>Verified Engineering Projects</h2>\n");
    if site.projects().is_empty() {
        b.out
            .push_str("<p>No projects are published in this build.</p>\n");
    } else {
        b.out.push_str("<div class=\"card-grid\">\n");
        for project in site.projects() {
            let p_href = project_route(project.slug());
            b.push_link(&p_href);
            b.out.push_str("<article class=\"card\">\n<h3><a href=\"");
            push_escaped(&mut b.out, &p_href);
            b.out.push_str("\">");
            push_escaped(&mut b.out, project.title());
            b.out
                .push_str("</a></h3>\n<p class=\"meta-row\"><span class=\"badge\">");
            b.out.push_str(visibility_label(project.visibility()));
            b.out.push_str("</span> <code>");
            push_escaped(&mut b.out, project.repo_name());
            b.out.push_str("</code></p>\n<p>");
            push_escaped(&mut b.out, project.summary());
            b.out.push_str("</p>\n");
            if study_map.contains_key(project.slug()) {
                let s_href = study_route(project.slug());
                b.push_link(&s_href);
                b.out.push_str("<p class=\"card-actions\"><a href=\"");
                push_escaped(&mut b.out, &s_href);
                b.out.push_str("\">Case study: ");
                push_escaped(&mut b.out, project.title());
                b.out.push_str("</a></p>\n");
            }
            b.out.push_str("</article>\n");
        }
        b.out.push_str("</div>\n");
    }
    b.out.push_str("</section>\n");

    b.register_id("evidence-hub");
    b.out
        .push_str("<section id=\"evidence-hub\">\n<h2>Evidence &amp; Benchmarks</h2>\n<p>Every published performance number links to an exact commit, workload, and test suite count.</p>\n<p class=\"action-row\">");
    b.push_link("/projects/");
    b.out
        .push_str("<a class=\"button\" href=\"/projects/\">Browse all project details</a> ");
    b.push_link("/benchmarks/");
    b.out.push_str(
        "<a class=\"button\" href=\"/benchmarks/\">Inspect verified benchmark tables</a></p>\n</section>\n",
    );

    b.finish("index.html".to_string())
}

fn render_projects_index(
    site: &Site,
    study_map: &BTreeMap<&str, &Study>,
    meas_by_project: &BTreeMap<&str, Vec<&Measurement>>,
) -> RenderedPage {
    let title = format!("Projects — {}", site.meta().author());
    let mut b = PageBuilder::new(
        site,
        "/projects/",
        &title,
        "Index of clean-room systems repositories with visibility labels and evidence links.",
    );
    b.out.push_str("<h1>Engineering Projects</h1>\n");
    b.out.push_str(
        "<p class=\"lead\">All clean-room systems implementations with explicit repository visibility and verification scope.</p>\n",
    );
    b.register_id("project-catalog");
    b.out
        .push_str("<section id=\"project-catalog\">\n<h2>Repository Catalog</h2>\n");
    if site.projects().is_empty() {
        b.out.push_str("<p>No projects are registered.</p>\n");
    } else {
        b.out.push_str("<div class=\"card-grid\">\n");
        for project in site.projects() {
            let p_href = project_route(project.slug());
            b.push_link(&p_href);
            b.out.push_str("<article class=\"card\">\n<h3><a href=\"");
            push_escaped(&mut b.out, &p_href);
            b.out.push_str("\">");
            push_escaped(&mut b.out, project.title());
            b.out
                .push_str("</a></h3>\n<p class=\"meta-row\"><span class=\"badge\">");
            b.out.push_str(visibility_label(project.visibility()));
            b.out.push_str("</span> <span class=\"badge\">");
            push_escaped(&mut b.out, project.category());
            b.out.push_str("</span></p>\n<p><code>");
            push_escaped(&mut b.out, project.repo_name());
            b.out.push_str("</code></p>\n<p>");
            push_escaped(&mut b.out, project.summary());
            b.out.push_str("</p>\n<ul class=\"inline-links\">\n");
            b.out.push_str("<li><a href=\"");
            push_escaped(&mut b.out, &p_href);
            b.out.push_str("\">Overview for ");
            push_escaped(&mut b.out, project.title());
            b.out.push_str("</a></li>\n");
            if study_map.contains_key(project.slug()) {
                let s_href = study_route(project.slug());
                b.push_link(&s_href);
                b.out.push_str("<li><a href=\"");
                push_escaped(&mut b.out, &s_href);
                b.out.push_str("\">Study for ");
                push_escaped(&mut b.out, project.title());
                b.out.push_str("</a></li>\n");
            }
            if meas_by_project.contains_key(project.slug()) {
                let b_href = format!("/benchmarks/#project-{}", project.slug());
                b.push_link(&b_href);
                b.out.push_str("<li><a href=\"");
                push_escaped(&mut b.out, &b_href);
                b.out.push_str("\">Benchmarks for ");
                push_escaped(&mut b.out, project.title());
                b.out.push_str("</a></li>\n");
            }
            b.out.push_str("</ul>\n</article>\n");
        }
        b.out.push_str("</div>\n");
    }
    b.out.push_str("</section>\n");
    b.finish("projects/index.html".to_string())
}

fn render_project_detail(
    site: &Site,
    project: &Project,
    study: Option<&Study>,
    measurements: &[&Measurement],
) -> RenderedPage {
    let route = project_route(project.slug());
    let title = format!("{} — {}", project.title(), site.meta().author());
    let mut b = PageBuilder::new(site, &route, &title, project.summary());

    b.push_link("/projects/");
    b.out.push_str(
        "<p class=\"breadcrumb\"><a href=\"/projects/\">All engineering projects</a></p>\n",
    );
    b.out.push_str("<h1>");
    push_escaped(&mut b.out, project.title());
    b.out.push_str("</h1>\n<p class=\"lead\">");
    push_escaped(&mut b.out, project.summary());
    b.out.push_str("</p>\n");

    b.out
        .push_str("<dl class=\"meta-list\">\n<div><dt>Repository</dt><dd><code>");
    push_escaped(&mut b.out, project.repo_name());
    b.out
        .push_str("</code></dd></div>\n<div><dt>Visibility</dt><dd>");
    b.out.push_str(visibility_label(project.visibility()));
    b.out.push_str("</dd></div>\n<div><dt>Category</dt><dd>");
    push_escaped(&mut b.out, project.category());
    b.out.push_str("</dd></div>\n");
    if let Some(url) = project.repo_url() {
        b.out.push_str("<div><dt>Source</dt><dd><a href=\"");
        push_escaped(&mut b.out, url);
        b.out
            .push_str("\" rel=\"noopener noreferrer\">Public repository for ");
        push_escaped(&mut b.out, project.title());
        b.out.push_str("</a></dd></div>\n");
    }
    b.out.push_str("</dl>\n");

    b.register_id("overview");
    b.out
        .push_str("<section id=\"overview\">\n<h2>Architecture Overview</h2>\n");
    b.write_paragraphs(project.description());
    b.out.push_str("</section>\n");

    if let Some(st) = study {
        let s_href = study_route(project.slug());
        b.register_id("case-study");
        b.push_link(&s_href);
        b.out
            .push_str("<section id=\"case-study\">\n<h2>Case Study</h2>\n<p><a href=\"");
        push_escaped(&mut b.out, &s_href);
        b.out.push_str("\">");
        push_escaped(&mut b.out, st.title());
        b.out.push_str("</a></p>\n</section>\n");
    }

    if !measurements.is_empty() {
        b.register_id("measurements");
        b.out
            .push_str("<section id=\"measurements\">\n<h2>Verified Measurements</h2>\n");
        let caption = format!("Measured results for {}", project.title());
        b.write_measurements_table(&caption, measurements);
        let b_href = format!("/benchmarks/#project-{}", project.slug());
        b.push_link(&b_href);
        b.out.push_str("<p><a href=\"");
        push_escaped(&mut b.out, &b_href);
        b.out.push_str("\">View ");
        push_escaped(&mut b.out, project.title());
        b.out
            .push_str(" on the Benchmarks hub</a></p>\n</section>\n");
    }

    b.finish(format!("projects/{}/index.html", project.slug()))
}

fn render_study_detail(
    site: &Site,
    project: &Project,
    study: &Study,
    measurements: &[&Measurement],
    chart: Option<&ChartPlacement>,
) -> RenderedPage {
    let route = study_route(study.project_slug());
    let title = format!("{} — {}", study.title(), site.meta().author());
    let mut b = PageBuilder::new(site, &route, &title, project.summary());

    let p_href = project_route(project.slug());
    b.push_link(&p_href);
    b.out.push_str("<p class=\"breadcrumb\"><a href=\"");
    push_escaped(&mut b.out, &p_href);
    b.out.push_str("\">Back to ");
    push_escaped(&mut b.out, project.title());
    b.out.push_str("</a></p>\n");

    b.out.push_str("<h1>");
    push_escaped(&mut b.out, study.title());
    b.out.push_str("</h1>\n<p class=\"lead\">Project: <code>");
    push_escaped(&mut b.out, project.repo_name());
    b.out.push_str("</code> (");
    b.out.push_str(visibility_label(project.visibility()));
    b.out.push_str(")</p>\n");

    b.register_id("methodology");
    b.out
        .push_str("<section id=\"methodology\">\n<h2>Methodology</h2>\n");
    b.write_paragraphs(study.methodology());
    b.out.push_str("</section>\n");

    b.register_id("limitations");
    b.out
        .push_str("<section id=\"limitations\">\n<h2>Limitations and Scope</h2>\n");
    b.write_paragraphs(study.limitations());
    b.out.push_str("</section>\n");

    if !measurements.is_empty() {
        b.register_id("measured-evidence");
        b.out
            .push_str("<section id=\"measured-evidence\">\n<h2>Measured Evidence</h2>\n");
        if let Some(ch) = chart {
            b.write_figure(ch);
        }
        let caption = format!("Verified data table for {}", study.title());
        b.write_measurements_table(&caption, measurements);
        b.out.push_str("</section>\n");
    }

    b.finish(format!("studies/{}/index.html", study.project_slug()))
}

fn render_benchmarks(
    site: &Site,
    study_map: &BTreeMap<&str, &Study>,
    meas_by_project: &BTreeMap<&str, Vec<&Measurement>>,
    overview_chart: Option<&ChartPlacement>,
) -> RenderedPage {
    let title = format!("Verified Benchmarks — {}", site.meta().author());
    let mut b = PageBuilder::new(
        site,
        "/benchmarks/",
        &title,
        "Traceable benchmark measurements and speedup ratios across all clean-room engines.",
    );

    b.out.push_str("<h1>Verified Benchmarks</h1>\n");
    b.out.push_str(
        "<p class=\"lead\">Every measurement below is tied to a recorded commit, workload, and test suite run.</p>\n",
    );

    if let Some(ch) = overview_chart {
        b.register_id("speedup-chart");
        b.out
            .push_str("<section id=\"speedup-chart\">\n<h2>Speedup Summary Chart</h2>\n");
        b.write_figure(ch);
        b.out.push_str("</section>\n");
    }

    b.register_id("benchmark-tables");
    b.out
        .push_str("<section id=\"benchmark-tables\">\n<h2>Measurements by Project</h2>\n");
    if site.measurements().is_empty() {
        b.out
            .push_str("<p>No benchmark measurements are published in this build.</p>\n");
    } else {
        for project in site.projects() {
            let Some(rows) = meas_by_project.get(project.slug()) else {
                continue;
            };
            let sec_id = format!("project-{}", project.slug());
            b.register_id(&sec_id);
            b.out.push_str("<section class=\"bench-group\" id=\"");
            push_escaped(&mut b.out, &sec_id);
            b.out.push_str("\">\n<h3>");
            push_escaped(&mut b.out, project.title());
            b.out.push_str("</h3>\n<p class=\"meta-row\"><code>");
            push_escaped(&mut b.out, project.repo_name());
            b.out.push_str("</code> &#8212; ");
            let p_href = project_route(project.slug());
            b.push_link(&p_href);
            b.out.push_str("<a href=\"");
            push_escaped(&mut b.out, &p_href);
            b.out.push_str("\">Project details for ");
            push_escaped(&mut b.out, project.title());
            b.out.push_str("</a>");
            if study_map.contains_key(project.slug()) {
                let s_href = study_route(project.slug());
                b.push_link(&s_href);
                b.out.push_str(" | <a href=\"");
                push_escaped(&mut b.out, &s_href);
                b.out.push_str("\">Case study for ");
                push_escaped(&mut b.out, project.title());
                b.out.push_str("</a>");
            }
            b.out.push_str("</p>\n");
            let caption = format!("Verified benchmarks for {}", project.title());
            b.write_measurements_table(&caption, rows);
            b.out.push_str("</section>\n");
        }
    }
    b.out.push_str("</section>\n");

    b.finish("benchmarks/index.html".to_string())
}

/// Renders all HTML pages registered in `index` in deterministic `BTreeMap` route order.
pub fn render_all_pages(
    site: &Site,
    index: &RouteIndex,
    charts: &BTreeMap<String, ChartPlacement>,
) -> Vec<RenderedPage> {
    let project_map: BTreeMap<&str, &Project> =
        site.projects().iter().map(|p| (p.slug(), p)).collect();
    let study_map: BTreeMap<&str, &Study> = site
        .studies()
        .iter()
        .map(|s| (s.project_slug(), s))
        .collect();
    let mut meas_by_project: BTreeMap<&str, Vec<&Measurement>> = BTreeMap::new();
    for m in site.measurements() {
        meas_by_project.entry(m.project_slug()).or_default().push(m);
    }

    let mut pages = Vec::new();
    for entry in index.entries() {
        if let Some(page) = render_route_entry(
            site,
            entry,
            &project_map,
            &study_map,
            &meas_by_project,
            charts,
        ) {
            pages.push(page);
        }
    }
    pages
}

fn render_route_entry(
    site: &Site,
    entry: &RouteEntry,
    project_map: &BTreeMap<&str, &Project>,
    study_map: &BTreeMap<&str, &Study>,
    meas_by_project: &BTreeMap<&str, Vec<&Measurement>>,
    charts: &BTreeMap<String, ChartPlacement>,
) -> Option<RenderedPage> {
    match &entry.kind {
        RouteKind::Home => Some(render_home(site, study_map)),
        RouteKind::ProjectsIndex => Some(render_projects_index(site, study_map, meas_by_project)),
        RouteKind::ProjectDetail(slug) => {
            let project = project_map.get(slug.as_str())?;
            let study = study_map.get(slug.as_str()).copied();
            let rows = meas_by_project
                .get(slug.as_str())
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            Some(render_project_detail(site, project, study, rows))
        }
        RouteKind::StudyDetail(slug) => {
            let project = project_map.get(slug.as_str())?;
            let study = study_map.get(slug.as_str())?;
            let rows = meas_by_project
                .get(slug.as_str())
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            let key = format!("study:{slug}");
            let chart = charts.get(key.as_str());
            Some(render_study_detail(site, project, study, rows, chart))
        }
        RouteKind::Benchmarks => {
            let overview = charts.get("overview:benchmarks-speedup");
            Some(render_benchmarks(
                site,
                study_map,
                meas_by_project,
                overview,
            ))
        }
        RouteKind::StaticAsset(_) | RouteKind::GeneratedChart(_) => None,
    }
}
