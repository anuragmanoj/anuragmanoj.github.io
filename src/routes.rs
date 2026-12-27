#![forbid(unsafe_code)]

//! Deterministic BTreeMap route index, link resolution, collision detection, and BFS reachability.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::error::Error;
use std::fmt;

use crate::model::{validate_internal_route, Measurement, Site};

/// Route category for generated pages and assets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RouteKind {
    Home,
    ProjectsIndex,
    ProjectDetail(String),
    StudyDetail(String),
    Benchmarks,
    StaticAsset(String),
    GeneratedChart(String),
}

impl RouteKind {
    pub fn is_html_page(&self) -> bool {
        !matches!(self, Self::StaticAsset(_) | Self::GeneratedChart(_))
    }
}

/// Registered route mapped to a unique relative output path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RouteEntry {
    pub route: String,
    pub output_rel: String,
    pub kind: RouteKind,
}

/// Errors produced during route indexing, link resolution, or reachability checking.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RouteError {
    DuplicateRoute {
        route: String,
    },
    OutputCollision {
        output_rel: String,
        first_route: String,
        second_route: String,
    },
    InvalidAssetPrefix {
        path: String,
    },
    UnknownNavRoute {
        href: String,
    },
    InvalidLink {
        source: String,
        href: String,
        reason: String,
    },
    BrokenLink {
        source: String,
        target: String,
    },
    MissingFragment {
        source: String,
        target: String,
        fragment: String,
    },
    OrphanPage {
        route: String,
    },
}

impl fmt::Display for RouteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DuplicateRoute { route } => write!(f, "duplicate route registered: `{route}`"),
            Self::OutputCollision {
                output_rel,
                first_route,
                second_route,
            } => write!(
                f,
                "output path `{output_rel}` collision between `{first_route}` and `{second_route}`"
            ),
            Self::InvalidAssetPrefix { path } => {
                write!(f, "static asset `{path}` must reside under `assets/`")
            }
            Self::UnknownNavRoute { href } => {
                write!(f, "navigation item points to unknown route `{href}`")
            }
            Self::InvalidLink {
                source,
                href,
                reason,
            } => write!(f, "invalid internal link `{href}` on `{source}`: {reason}"),
            Self::BrokenLink { source, target } => {
                write!(f, "broken internal link on `{source}` -> `{target}`")
            }
            Self::MissingFragment {
                source,
                target,
                fragment,
            } => write!(
                f,
                "missing fragment `#{fragment}` on `{target}` referenced from `{source}`"
            ),
            Self::OrphanPage { route } => write!(f, "unreachable orphan HTML page: `{route}`"),
        }
    }
}

impl Error for RouteError {}

/// Canonical route for `/projects/{slug}/`.
pub fn project_route(slug: &str) -> String {
    format!("/projects/{slug}/")
}

/// Canonical route for `/studies/{slug}/`.
pub fn study_route(slug: &str) -> String {
    format!("/studies/{slug}/")
}

/// Canonical route for the benchmarks overview speedup SVG chart.
pub const BENCHMARKS_CHART_ROUTE: &str = "/assets/charts/benchmarks-speedup.svg";
pub const BENCHMARKS_CHART_REL: &str = "assets/charts/benchmarks-speedup.svg";

/// Canonical route for a study chart SVG.
pub fn study_chart_route(slug: &str) -> String {
    format!("/assets/charts/study-{slug}.svg")
}

/// Relative output path for a study chart SVG.
pub fn study_chart_rel(slug: &str) -> String {
    format!("assets/charts/study-{slug}.svg")
}

/// Returns speedup measurements (`unit == "x"`, positive finite value) eligible for the overview chart.
pub fn benchmark_speedup_series(site: &Site) -> Vec<&Measurement> {
    site.measurements()
        .iter()
        .filter(|m| m.unit() == "x" && m.value().is_finite() && m.value() > 0.0)
        .collect()
}

/// Returns single-unit nonnegative measurements for a project study chart when positive data exists in the chart window.
pub fn study_chart_series<'a>(site: &'a Site, slug: &str) -> Vec<&'a Measurement> {
    let project_rows: Vec<&Measurement> = site
        .measurements()
        .iter()
        .filter(|m| m.project_slug() == slug)
        .collect();
    let Some(first) = project_rows.first() else {
        return Vec::new();
    };
    let primary_unit = first.unit();
    let series: Vec<&Measurement> = project_rows
        .into_iter()
        .filter(|m| m.unit() == primary_unit && m.value().is_finite() && m.value() >= 0.0)
        .collect();
    if series.iter().take(32).any(|m| m.value() > 0.0) {
        series
    } else {
        Vec::new()
    }
}

/// Deterministic indexed table of all routes and output paths.
#[derive(Debug, Clone)]
pub struct RouteIndex {
    routes: BTreeMap<String, RouteEntry>,
    output_map: BTreeMap<String, String>,
    dir_prefixes: BTreeMap<String, String>,
}

impl RouteIndex {
    /// Builds the route index from a validated `Site` and verifies collision-freedom and nav links.
    pub fn build(site: &Site) -> Result<Self, RouteError> {
        let mut index = Self {
            routes: BTreeMap::new(),
            output_map: BTreeMap::new(),
            dir_prefixes: BTreeMap::new(),
        };

        index.insert("/", "index.html", RouteKind::Home)?;
        index.insert(
            "/projects/",
            "projects/index.html",
            RouteKind::ProjectsIndex,
        )?;
        index.insert(
            "/benchmarks/",
            "benchmarks/index.html",
            RouteKind::Benchmarks,
        )?;

        for project in site.projects() {
            let route = project_route(project.slug());
            let rel = format!("projects/{}/index.html", project.slug());
            index.insert(
                &route,
                &rel,
                RouteKind::ProjectDetail(project.slug().to_string()),
            )?;
        }

        for study in site.studies() {
            let route = study_route(study.project_slug());
            let rel = format!("studies/{}/index.html", study.project_slug());
            index.insert(
                &route,
                &rel,
                RouteKind::StudyDetail(study.project_slug().to_string()),
            )?;
            if study.figure_title().is_some()
                && !study_chart_series(site, study.project_slug()).is_empty()
            {
                let chart_route = study_chart_route(study.project_slug());
                let chart_rel = study_chart_rel(study.project_slug());
                index.insert(
                    &chart_route,
                    &chart_rel,
                    RouteKind::GeneratedChart(study.project_slug().to_string()),
                )?;
            }
        }

        if !benchmark_speedup_series(site).is_empty() {
            index.insert(
                BENCHMARKS_CHART_ROUTE,
                BENCHMARKS_CHART_REL,
                RouteKind::GeneratedChart("benchmarks-speedup".to_string()),
            )?;
        }

        for asset in site.assets() {
            let route = format!("/{}", asset.path());
            index.insert(
                &route,
                asset.path(),
                RouteKind::StaticAsset(asset.path().to_string()),
            )?;
            if !asset.path().starts_with("assets/") {
                return Err(RouteError::InvalidAssetPrefix {
                    path: asset.path().to_string(),
                });
            }
        }

        for item in site.nav() {
            if !item.is_external() {
                let target_route = item.href().split('#').next().unwrap_or(item.href());
                match index.routes.get(target_route) {
                    Some(entry) if entry.kind.is_html_page() => {}
                    _ => {
                        return Err(RouteError::UnknownNavRoute {
                            href: item.href().to_string(),
                        });
                    }
                }
            }
        }

        Ok(index)
    }

    fn insert(&mut self, route: &str, output_rel: &str, kind: RouteKind) -> Result<(), RouteError> {
        if self.routes.contains_key(route) {
            return Err(RouteError::DuplicateRoute {
                route: route.to_string(),
            });
        }
        if let Some(existing) = self.output_map.get(output_rel) {
            return Err(RouteError::OutputCollision {
                output_rel: output_rel.to_string(),
                first_route: existing.clone(),
                second_route: route.to_string(),
            });
        }
        // Reject file colliding with an existing ancestor directory prefix (e.g. `assets/charts` after `assets/charts/a.svg`).
        if let Some(existing) = self.dir_prefixes.get(output_rel) {
            return Err(RouteError::OutputCollision {
                output_rel: output_rel.to_string(),
                first_route: existing.clone(),
                second_route: route.to_string(),
            });
        }
        // Reject path whose ancestor directory collides with an existing file (e.g. `assets/charts/a.svg` after `assets/charts`).
        let mut ancestors = Vec::new();
        let mut cur = String::new();
        let parts: Vec<&str> = output_rel.split('/').collect();
        for part in &parts[..parts.len().saturating_sub(1)] {
            if !cur.is_empty() {
                cur.push('/');
            }
            cur.push_str(part);
            if let Some(existing) = self.output_map.get(&cur) {
                return Err(RouteError::OutputCollision {
                    output_rel: output_rel.to_string(),
                    first_route: existing.clone(),
                    second_route: route.to_string(),
                });
            }
            ancestors.push(cur.clone());
        }
        for anc in ancestors {
            self.dir_prefixes
                .entry(anc)
                .or_insert_with(|| route.to_string());
        }
        self.output_map
            .insert(output_rel.to_string(), route.to_string());
        self.routes.insert(
            route.to_string(),
            RouteEntry {
                route: route.to_string(),
                output_rel: output_rel.to_string(),
                kind,
            },
        );
        Ok(())
    }

    pub fn entries(&self) -> impl Iterator<Item = &RouteEntry> {
        self.routes.values()
    }

    pub fn get(&self, route: &str) -> Option<&RouteEntry> {
        self.routes.get(route)
    }

    pub fn html_routes(&self) -> impl Iterator<Item = &str> {
        self.routes
            .values()
            .filter(|e| e.kind.is_html_page())
            .map(|e| e.route.as_str())
    }

    /// Resolves an internal link (`#frag` or `/route/#frag` or `/asset`) against the route index.
    pub fn resolve_link<'a>(
        &self,
        source_route: &'a str,
        href: &'a str,
    ) -> Result<(&'a str, Option<&'a str>), RouteError> {
        if let Some(frag) = href.strip_prefix('#') {
            if frag.is_empty() {
                return Err(RouteError::InvalidLink {
                    source: source_route.to_string(),
                    href: href.to_string(),
                    reason: "empty fragment".to_string(),
                });
            }
            return Ok((source_route, Some(frag)));
        }
        validate_internal_route("href", href).map_err(|e| RouteError::InvalidLink {
            source: source_route.to_string(),
            href: href.to_string(),
            reason: e.to_string(),
        })?;
        let (target, frag) = match href.split_once('#') {
            Some((t, f)) => (t, Some(f)),
            None => (href, None),
        };
        if !self.routes.contains_key(target) {
            return Err(RouteError::BrokenLink {
                source: source_route.to_string(),
                target: target.to_string(),
            });
        }
        Ok((target, frag))
    }

    /// Verifies every internal link and fragment, then checks BFS reachability from `/`.
    pub fn verify_graph(
        &self,
        page_links: &BTreeMap<String, Vec<String>>,
        page_fragments: &BTreeMap<String, BTreeSet<String>>,
    ) -> Result<(), RouteError> {
        let mut adj: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for (source, links) in page_links {
            for href in links {
                if href.starts_with("https://") {
                    continue;
                }
                let (target, frag) = self.resolve_link(source, href)?;
                if let Some(fragment) = frag {
                    let valid = page_fragments
                        .get(target)
                        .map(|ids| ids.contains(fragment))
                        .unwrap_or(false);
                    if !valid {
                        return Err(RouteError::MissingFragment {
                            source: source.clone(),
                            target: target.to_string(),
                            fragment: fragment.to_string(),
                        });
                    }
                }
                if let Some(entry) = self.routes.get(target) {
                    if entry.kind.is_html_page() {
                        adj.entry(source.as_str())
                            .or_default()
                            .push(entry.route.as_str());
                    }
                }
            }
        }

        let mut visited: BTreeSet<&str> = BTreeSet::new();
        let mut queue: VecDeque<&str> = VecDeque::new();
        visited.insert("/");
        queue.push_back("/");

        while let Some(curr) = queue.pop_front() {
            if let Some(neighbors) = adj.get(curr) {
                for &next in neighbors {
                    if visited.insert(next) {
                        queue.push_back(next);
                    }
                }
            }
        }

        for route in self.html_routes() {
            if !visited.contains(route) {
                return Err(RouteError::OrphanPage {
                    route: route.to_string(),
                });
            }
        }
        Ok(())
    }
}
