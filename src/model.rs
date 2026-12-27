#![forbid(unsafe_code)]

//! Typed domain records and validation invariants for the portfolio site.

use std::collections::BTreeSet;
use std::error::Error;
use std::fmt;

/// Maximum ASCII byte length of a slug identifier.
pub const MAX_SLUG_BYTES: usize = 64;

/// Validation error produced when constructing domain records.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DomainError {
    EmptyField {
        field: &'static str,
    },
    ControlCharacter {
        field: &'static str,
    },
    InvalidSlug {
        value: String,
    },
    InvalidOrder {
        field: &'static str,
        value: u32,
    },
    InvalidVisibility {
        value: String,
    },
    InvalidMetricValue {
        field: &'static str,
        reason: &'static str,
    },
    InvalidUrl {
        field: &'static str,
        reason: &'static str,
    },
    InvalidPath {
        reason: &'static str,
    },
    UnsupportedMediaType {
        media_type: String,
    },
    PrivateRepoUrlNotAllowed {
        slug: String,
    },
    IncompleteFigureMetadata {
        slug: String,
    },
    DuplicateId {
        kind: &'static str,
        id: String,
    },
    MissingReference {
        kind: &'static str,
        slug: String,
    },
}

impl fmt::Display for DomainError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyField { field } => write!(f, "field `{field}` must not be empty"),
            Self::ControlCharacter { field } => {
                write!(f, "field `{field}` contains disallowed control characters")
            }
            Self::InvalidSlug { value } => write!(f, "invalid slug: {value:?}"),
            Self::InvalidOrder { field, value } => {
                write!(f, "field `{field}` must be positive, got {value}")
            }
            Self::InvalidVisibility { value } => write!(f, "invalid visibility: {value:?}"),
            Self::InvalidMetricValue { field, reason } => {
                write!(f, "invalid value for `{field}`: {reason}")
            }
            Self::InvalidUrl { field, reason } => write!(f, "invalid URL for `{field}`: {reason}"),
            Self::InvalidPath { reason } => write!(f, "invalid relative asset path: {reason}"),
            Self::UnsupportedMediaType { media_type } => {
                write!(f, "unsupported asset media type: {media_type:?}")
            }
            Self::PrivateRepoUrlNotAllowed { slug } => {
                write!(
                    f,
                    "private project `{slug}` must not publish a public repo URL"
                )
            }
            Self::IncompleteFigureMetadata { slug } => {
                write!(
                    f,
                    "study `{slug}` must provide both figure_title and figure_caption or neither"
                )
            }
            Self::DuplicateId { kind, id } => write!(f, "duplicate {kind} identifier: `{id}`"),
            Self::MissingReference { kind, slug } => {
                write!(f, "{kind} references unknown project slug: `{slug}`")
            }
        }
    }
}

impl Error for DomainError {}

/// Validates a non-empty single-line UTF-8 string free of control and line-separator characters.
pub fn validate_single_line(field: &'static str, value: &str) -> Result<String, DomainError> {
    if value.trim().is_empty() {
        return Err(DomainError::EmptyField { field });
    }
    if value
        .chars()
        .any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'))
    {
        return Err(DomainError::ControlCharacter { field });
    }
    Ok(value.to_string())
}

/// Validates a non-empty UTF-8 string allowing LF line breaks (`\n`) but no other control chars.
pub fn validate_multiline(field: &'static str, value: &str) -> Result<String, DomainError> {
    if value.trim().is_empty() {
        return Err(DomainError::EmptyField { field });
    }
    if value.chars().any(|c| c.is_control() && c != '\n') {
        return Err(DomainError::ControlCharacter { field });
    }
    Ok(value.to_string())
}

/// Validates `[a-z0-9]+(-[a-z0-9]+)*` up to 64 ASCII bytes without regex.
pub fn validate_slug(value: &str) -> Result<String, DomainError> {
    let bytes = value.as_bytes();
    if bytes.is_empty() || bytes.len() > MAX_SLUG_BYTES {
        return Err(DomainError::InvalidSlug {
            value: value.to_string(),
        });
    }
    let mut prev_hyphen = true;
    for &b in bytes {
        match b {
            b'a'..=b'z' | b'0'..=b'9' => prev_hyphen = false,
            b'-' if !prev_hyphen => prev_hyphen = true,
            _ => {
                return Err(DomainError::InvalidSlug {
                    value: value.to_string(),
                });
            }
        }
    }
    if prev_hyphen {
        return Err(DomainError::InvalidSlug {
            value: value.to_string(),
        });
    }
    Ok(value.to_string())
}

fn contains_encoded_traversal(s: &str) -> bool {
    let lower = s.to_ascii_lowercase();
    lower.contains("%2e") || lower.contains("%2f") || lower.contains("%5c")
}

fn is_valid_dns_host(authority: &str) -> bool {
    if authority.is_empty() || authority.len() > 253 || authority.contains('@') {
        return false;
    }
    let labels: Vec<&str> = authority.split('.').collect();
    if labels.len() < 2 {
        return false;
    }
    labels.into_iter().all(|label| {
        let bytes = label.as_bytes();
        !bytes.is_empty()
            && bytes.len() <= 63
            && bytes[0].is_ascii_alphanumeric()
            && bytes[bytes.len() - 1].is_ascii_alphanumeric()
            && bytes
                .iter()
                .all(|b| b.is_ascii_alphanumeric() || *b == b'-')
    })
}

/// Validates an external HTTPS destination URL offline.
pub fn validate_https_url(field: &'static str, value: &str) -> Result<String, DomainError> {
    if value.is_empty() {
        return Err(DomainError::EmptyField { field });
    }
    if value
        .chars()
        .any(|c| c.is_control() || c.is_whitespace() || c == '\\')
    {
        return Err(DomainError::InvalidUrl {
            field,
            reason: "contains whitespace, control character, or backslash",
        });
    }
    let Some(rest) = value.strip_prefix("https://") else {
        return Err(DomainError::InvalidUrl {
            field,
            reason: "must use https:// scheme",
        });
    };
    let (authority, remainder) = match rest.find(['/', '?', '#']) {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, ""),
    };
    if !is_valid_dns_host(authority) {
        return Err(DomainError::InvalidUrl {
            field,
            reason: "invalid HTTPS host authority",
        });
    }
    let path_only = if remainder.starts_with('/') {
        remainder.split(['?', '#']).next().unwrap_or("")
    } else {
        ""
    };
    if contains_encoded_traversal(path_only) {
        return Err(DomainError::InvalidUrl {
            field,
            reason: "contains encoded path traversal",
        });
    }
    if path_only.split('/').any(|seg| seg == "." || seg == "..") {
        return Err(DomainError::InvalidUrl {
            field,
            reason: "path contains dot-segment traversal",
        });
    }
    Ok(value.to_string())
}

/// Validates a root-relative internal route (optional `#fragment`).
pub fn validate_internal_route(field: &'static str, value: &str) -> Result<String, DomainError> {
    if !value.starts_with('/') || value.starts_with("//") {
        return Err(DomainError::InvalidUrl {
            field,
            reason: "internal route must start with a single `/`",
        });
    }
    if value
        .bytes()
        .any(|b| b <= 0x20 || b == 0x7F || b == b'\\' || b == b'?')
    {
        return Err(DomainError::InvalidUrl {
            field,
            reason: "contains disallowed character",
        });
    }
    if contains_encoded_traversal(value) {
        return Err(DomainError::InvalidUrl {
            field,
            reason: "contains encoded traversal",
        });
    }
    let (path, frag) = match value.split_once('#') {
        Some((p, f)) => (p, Some(f)),
        None => (value, None),
    };
    if let Some(fragment) = frag {
        validate_slug(fragment).map_err(|_| DomainError::InvalidUrl {
            field,
            reason: "fragment must be a valid slug identifier",
        })?;
    }
    if path != "/" {
        let trimmed = path.strip_prefix('/').unwrap_or(path);
        let trimmed = trimmed.strip_suffix('/').unwrap_or(trimmed);
        for seg in trimmed.split('/') {
            if seg.is_empty() || seg == "." || seg == ".." {
                return Err(DomainError::InvalidUrl {
                    field,
                    reason: "contains empty or traversal path segment",
                });
            }
            if !seg
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'.')
            {
                return Err(DomainError::InvalidUrl {
                    field,
                    reason: "path segment contains unsupported character",
                });
            }
        }
    }
    Ok(value.to_string())
}

/// Validates a relative asset path free of traversal, backslashes, and leading slashes.
pub fn validate_relative_asset_path(value: &str) -> Result<String, DomainError> {
    if value.is_empty() || value.starts_with('/') || value.ends_with('/') {
        return Err(DomainError::InvalidPath {
            reason: "must be a non-empty relative file path",
        });
    }
    if value.bytes().any(|b| b <= 0x20 || b == 0x7F || b == b'\\')
        || contains_encoded_traversal(value)
    {
        return Err(DomainError::InvalidPath {
            reason: "contains disallowed or encoded traversal characters",
        });
    }
    for seg in value.split('/') {
        if seg.is_empty() || seg == "." || seg == ".." {
            return Err(DomainError::InvalidPath {
                reason: "contains empty or dot path segment",
            });
        }
        if !seg
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b'.')
        {
            return Err(DomainError::InvalidPath {
                reason: "segment contains unsupported characters",
            });
        }
    }
    Ok(value.to_string())
}

/// Repository visibility classification.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Visibility {
    Private,
    Public,
}

impl Visibility {
    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        match raw {
            "private" => Ok(Self::Private),
            "public" => Ok(Self::Public),
            _ => Err(DomainError::InvalidVisibility {
                value: raw.to_string(),
            }),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Private => "private",
            Self::Public => "public",
        }
    }
}

/// Site-wide identity and metadata.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SiteMeta {
    title: String,
    tagline: String,
    author: String,
    description: String,
    base_url: String,
    github_url: String,
}

impl SiteMeta {
    pub fn new(
        title: &str,
        tagline: &str,
        author: &str,
        description: &str,
        base_url: &str,
        github_url: &str,
    ) -> Result<Self, DomainError> {
        Ok(Self {
            title: validate_single_line("title", title)?,
            tagline: validate_single_line("tagline", tagline)?,
            author: validate_single_line("author", author)?,
            description: validate_single_line("description", description)?,
            base_url: validate_https_url("base_url", base_url)?,
            github_url: validate_https_url("github_url", github_url)?,
        })
    }

    pub fn title(&self) -> &str {
        &self.title
    }
    pub fn tagline(&self) -> &str {
        &self.tagline
    }
    pub fn author(&self) -> &str {
        &self.author
    }
    pub fn description(&self) -> &str {
        &self.description
    }
    pub fn base_url(&self) -> &str {
        &self.base_url
    }
    pub fn github_url(&self) -> &str {
        &self.github_url
    }
}

/// Primary navigation entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NavItem {
    order: u32,
    label: String,
    href: String,
    external: bool,
}

impl NavItem {
    pub fn new(order: u32, label: &str, href: &str, external: bool) -> Result<Self, DomainError> {
        if order == 0 {
            return Err(DomainError::InvalidOrder {
                field: "order",
                value: order,
            });
        }
        let label = validate_single_line("label", label)?;
        let href = if external {
            validate_https_url("href", href)?
        } else {
            validate_internal_route("href", href)?
        };
        Ok(Self {
            order,
            label,
            href,
            external,
        })
    }

    pub fn order(&self) -> u32 {
        self.order
    }
    pub fn label(&self) -> &str {
        &self.label
    }
    pub fn href(&self) -> &str {
        &self.href
    }
    pub fn is_external(&self) -> bool {
        self.external
    }
}

/// Verified engineering project record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Project {
    order: u32,
    slug: String,
    title: String,
    category: String,
    visibility: Visibility,
    repo_name: String,
    summary: String,
    description: String,
    repo_url: Option<String>,
}

impl Project {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        order: u32,
        slug: &str,
        title: &str,
        category: &str,
        visibility: Visibility,
        repo_name: &str,
        summary: &str,
        description: &str,
        repo_url: Option<&str>,
    ) -> Result<Self, DomainError> {
        if order == 0 {
            return Err(DomainError::InvalidOrder {
                field: "order",
                value: order,
            });
        }
        let slug = validate_slug(slug)?;
        let title = validate_single_line("title", title)?;
        let category = validate_slug(category)?;
        let repo_name = validate_single_line("repo_name", repo_name)?;
        let summary = validate_single_line("summary", summary)?;
        let description = validate_multiline("description", description)?;
        let repo_url = match repo_url.map(str::trim).filter(|s| !s.is_empty()) {
            None => None,
            Some(_) if visibility == Visibility::Private => {
                return Err(DomainError::PrivateRepoUrlNotAllowed { slug });
            }
            Some(url) => Some(validate_https_url("repo_url", url)?),
        };
        Ok(Self {
            order,
            slug,
            title,
            category,
            visibility,
            repo_name,
            summary,
            description,
            repo_url,
        })
    }

    pub fn order(&self) -> u32 {
        self.order
    }
    pub fn slug(&self) -> &str {
        &self.slug
    }
    pub fn title(&self) -> &str {
        &self.title
    }
    pub fn category(&self) -> &str {
        &self.category
    }
    pub fn visibility(&self) -> Visibility {
        self.visibility
    }
    pub fn repo_name(&self) -> &str {
        &self.repo_name
    }
    pub fn summary(&self) -> &str {
        &self.summary
    }
    pub fn description(&self) -> &str {
        &self.description
    }
    pub fn repo_url(&self) -> Option<&str> {
        self.repo_url.as_deref()
    }
}

/// Engineering case study attached to a project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Study {
    order: u32,
    project_slug: String,
    title: String,
    methodology: String,
    limitations: String,
    figure_title: Option<String>,
    figure_caption: Option<String>,
}

impl Study {
    pub fn new(
        order: u32,
        project_slug: &str,
        title: &str,
        methodology: &str,
        limitations: &str,
        figure_title: Option<&str>,
        figure_caption: Option<&str>,
    ) -> Result<Self, DomainError> {
        if order == 0 {
            return Err(DomainError::InvalidOrder {
                field: "order",
                value: order,
            });
        }
        let project_slug = validate_slug(project_slug)?;
        let title = validate_single_line("title", title)?;
        let methodology = validate_multiline("methodology", methodology)?;
        let limitations = validate_multiline("limitations", limitations)?;
        let fig_t = figure_title.map(str::trim).filter(|s| !s.is_empty());
        let fig_c = figure_caption.map(str::trim).filter(|s| !s.is_empty());
        let (figure_title, figure_caption) = match (fig_t, fig_c) {
            (None, None) => (None, None),
            (Some(t), Some(c)) => (
                Some(validate_single_line("figure_title", t)?),
                Some(validate_single_line("figure_caption", c)?),
            ),
            _ => {
                return Err(DomainError::IncompleteFigureMetadata { slug: project_slug });
            }
        };
        Ok(Self {
            order,
            project_slug,
            title,
            methodology,
            limitations,
            figure_title,
            figure_caption,
        })
    }

    pub fn order(&self) -> u32 {
        self.order
    }
    pub fn project_slug(&self) -> &str {
        &self.project_slug
    }
    pub fn title(&self) -> &str {
        &self.title
    }
    pub fn methodology(&self) -> &str {
        &self.methodology
    }
    pub fn limitations(&self) -> &str {
        &self.limitations
    }
    pub fn figure_title(&self) -> Option<&str> {
        self.figure_title.as_deref()
    }
    pub fn figure_caption(&self) -> Option<&str> {
        self.figure_caption.as_deref()
    }
}

/// Traceable benchmark measurement record.
#[derive(Debug, Clone, PartialEq)]
pub struct Measurement {
    order: u32,
    id: String,
    project_slug: String,
    metric: String,
    value: f64,
    unit: String,
    workload: String,
    environment: String,
    command: String,
    evidence: String,
}

impl Measurement {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        order: u32,
        id: &str,
        project_slug: &str,
        metric: &str,
        value: f64,
        unit: &str,
        workload: &str,
        environment: &str,
        command: &str,
        evidence: &str,
    ) -> Result<Self, DomainError> {
        if order == 0 {
            return Err(DomainError::InvalidOrder {
                field: "order",
                value: order,
            });
        }
        if !value.is_finite() || value < 0.0 {
            return Err(DomainError::InvalidMetricValue {
                field: "value",
                reason: "must be finite and nonnegative",
            });
        }
        // Normalize -0.0 to 0.0 for deterministic formatting.
        let value = if value == 0.0 { 0.0 } else { value };
        Ok(Self {
            order,
            id: validate_slug(id)?,
            project_slug: validate_slug(project_slug)?,
            metric: validate_single_line("metric", metric)?,
            value,
            unit: validate_single_line("unit", unit)?,
            workload: validate_single_line("workload", workload)?,
            environment: validate_single_line("environment", environment)?,
            command: validate_single_line("command", command)?,
            evidence: validate_single_line("evidence", evidence)?,
        })
    }

    pub fn order(&self) -> u32 {
        self.order
    }
    pub fn id(&self) -> &str {
        &self.id
    }
    pub fn project_slug(&self) -> &str {
        &self.project_slug
    }
    pub fn metric(&self) -> &str {
        &self.metric
    }
    pub fn value(&self) -> f64 {
        self.value
    }
    pub fn unit(&self) -> &str {
        &self.unit
    }
    pub fn workload(&self) -> &str {
        &self.workload
    }
    pub fn environment(&self) -> &str {
        &self.environment
    }
    pub fn command(&self) -> &str {
        &self.command
    }
    pub fn evidence(&self) -> &str {
        &self.evidence
    }
}

/// Validated static asset entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asset {
    path: String,
    media_type: String,
    alt_text: String,
}

impl Asset {
    pub fn new(path: &str, media_type: &str, alt_text: &str) -> Result<Self, DomainError> {
        let path = validate_relative_asset_path(path)?;
        if media_type != "text/css" && media_type != "image/svg+xml" {
            return Err(DomainError::UnsupportedMediaType {
                media_type: media_type.to_string(),
            });
        }
        let alt_text = validate_single_line("alt_text", alt_text)?;
        Ok(Self {
            path,
            media_type: media_type.to_string(),
            alt_text,
        })
    }

    pub fn path(&self) -> &str {
        &self.path
    }
    pub fn media_type(&self) -> &str {
        &self.media_type
    }
    pub fn alt_text(&self) -> &str {
        &self.alt_text
    }
}

/// Semantic section within a rendered page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Section {
    id: String,
    heading: String,
    body: String,
}

impl Section {
    pub fn new(id: &str, heading: &str, body: &str) -> Result<Self, DomainError> {
        Ok(Self {
            id: validate_slug(id)?,
            heading: validate_single_line("heading", heading)?,
            body: validate_multiline("body", body)?,
        })
    }

    pub fn id(&self) -> &str {
        &self.id
    }
    pub fn heading(&self) -> &str {
        &self.heading
    }
    pub fn body(&self) -> &str {
        &self.body
    }
}

/// Canonical page model with ordered semantic sections.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page {
    route: String,
    title: String,
    description: String,
    sections: Vec<Section>,
}

impl Page {
    pub fn new(
        route: &str,
        title: &str,
        description: &str,
        sections: Vec<Section>,
    ) -> Result<Self, DomainError> {
        let route = validate_internal_route("route", route)?;
        if route.contains('#') {
            return Err(DomainError::InvalidUrl {
                field: "route",
                reason: "canonical page route must not contain a fragment",
            });
        }
        let mut seen = BTreeSet::new();
        for section in &sections {
            if !seen.insert(section.id.clone()) {
                return Err(DomainError::DuplicateId {
                    kind: "section",
                    id: section.id.clone(),
                });
            }
        }
        Ok(Self {
            route,
            title: validate_single_line("title", title)?,
            description: validate_single_line("description", description)?,
            sections,
        })
    }

    pub fn route(&self) -> &str {
        &self.route
    }
    pub fn title(&self) -> &str {
        &self.title
    }
    pub fn description(&self) -> &str {
        &self.description
    }
    pub fn sections(&self) -> &[Section] {
        &self.sections
    }
}

/// Validated, deterministically ordered site aggregate.
#[derive(Debug, Clone, PartialEq)]
pub struct Site {
    meta: SiteMeta,
    nav: Vec<NavItem>,
    projects: Vec<Project>,
    studies: Vec<Study>,
    measurements: Vec<Measurement>,
    assets: Vec<Asset>,
}

impl Site {
    pub fn new(
        meta: SiteMeta,
        mut nav: Vec<NavItem>,
        mut projects: Vec<Project>,
        mut studies: Vec<Study>,
        mut measurements: Vec<Measurement>,
        mut assets: Vec<Asset>,
    ) -> Result<Self, DomainError> {
        let mut project_slugs = BTreeSet::new();
        for p in &projects {
            if !project_slugs.insert(p.slug.clone()) {
                return Err(DomainError::DuplicateId {
                    kind: "project",
                    id: p.slug.clone(),
                });
            }
        }

        let mut study_slugs = BTreeSet::new();
        for s in &studies {
            if !project_slugs.contains(&s.project_slug) {
                return Err(DomainError::MissingReference {
                    kind: "study",
                    slug: s.project_slug.clone(),
                });
            }
            if !study_slugs.insert(s.project_slug.clone()) {
                return Err(DomainError::DuplicateId {
                    kind: "study",
                    id: s.project_slug.clone(),
                });
            }
        }

        let mut measurement_ids = BTreeSet::new();
        for m in &measurements {
            if !project_slugs.contains(&m.project_slug) {
                return Err(DomainError::MissingReference {
                    kind: "measurement",
                    slug: m.project_slug.clone(),
                });
            }
            if !measurement_ids.insert(m.id.clone()) {
                return Err(DomainError::DuplicateId {
                    kind: "measurement",
                    id: m.id.clone(),
                });
            }
        }

        let mut asset_paths = BTreeSet::new();
        for a in &assets {
            if !asset_paths.insert(a.path.clone()) {
                return Err(DomainError::DuplicateId {
                    kind: "asset",
                    id: a.path.clone(),
                });
            }
        }

        nav.sort_by(|a, b| {
            a.order
                .cmp(&b.order)
                .then_with(|| a.href.cmp(&b.href))
                .then_with(|| a.label.cmp(&b.label))
        });
        projects.sort_by(|a, b| a.order.cmp(&b.order).then_with(|| a.slug.cmp(&b.slug)));
        studies.sort_by(|a, b| {
            a.order
                .cmp(&b.order)
                .then_with(|| a.project_slug.cmp(&b.project_slug))
        });
        measurements.sort_by(|a, b| a.order.cmp(&b.order).then_with(|| a.id.cmp(&b.id)));
        assets.sort_by(|a, b| a.path.cmp(&b.path));

        Ok(Self {
            meta,
            nav,
            projects,
            studies,
            measurements,
            assets,
        })
    }

    pub fn meta(&self) -> &SiteMeta {
        &self.meta
    }
    pub fn nav(&self) -> &[NavItem] {
        &self.nav
    }
    pub fn projects(&self) -> &[Project] {
        &self.projects
    }
    pub fn studies(&self) -> &[Study] {
        &self.studies
    }
    pub fn measurements(&self) -> &[Measurement] {
        &self.measurements
    }
    pub fn assets(&self) -> &[Asset] {
        &self.assets
    }
}
