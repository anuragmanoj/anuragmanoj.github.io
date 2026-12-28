#![forbid(unsafe_code)]

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use portfolio_ssg::model::{Asset, Measurement, NavItem, Project, Site, SiteMeta, Visibility};
use portfolio_ssg::parse::{load_site, parse_tsv, ParseError};
use portfolio_ssg::routes::{
    benchmark_speedup_series, study_chart_series, RouteError, RouteIndex, BENCHMARKS_CHART_ROUTE,
};

fn repo_content_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("content")
}

#[test]
fn tsv_decoder_handles_valid_escapes_and_rejects_malformed_inputs() {
    let valid = "a\tb\nc\\\\d\te\\tf\\ng\n";
    let rows = parse_tsv("test.tsv", valid, &["a", "b"]).expect("valid tsv");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].line, 2);
    assert_eq!(rows[0].fields[0], "c\\d");
    assert_eq!(rows[0].fields[1], "e\tf\ng");

    // UTF-8 BOM rejected
    let bom = "\u{FEFF}a\tb\n1\t2\n";
    assert!(matches!(
        parse_tsv("bom.tsv", bom, &["a", "b"]),
        Err(ParseError::BomNotAllowed { .. })
    ));

    // Unknown escape rejected
    let bad_esc = "a\tb\n1\t\\x\n";
    assert!(matches!(
        parse_tsv("esc.tsv", bad_esc, &["a", "b"]),
        Err(ParseError::InvalidEscape {
            line: 2,
            ch: 'x',
            ..
        })
    ));

    // Trailing backslash rejected
    let eof_esc = "a\tb\n1\t2\\";
    assert!(matches!(
        parse_tsv("eof.tsv", eof_esc, &["a", "b"]),
        Err(ParseError::UnterminatedEscape { line: 2, .. })
    ));

    // CRLF rejected as control char
    let crlf = "a\tb\r\n1\t2\r\n";
    assert!(matches!(
        parse_tsv("crlf.tsv", crlf, &["a", "b"]),
        Err(ParseError::ControlChar { line: 1, .. })
    ));

    // Wrong header rejected
    let bad_hdr = "a\tc\n1\t2\n";
    assert!(matches!(
        parse_tsv("hdr.tsv", bad_hdr, &["a", "b"]),
        Err(ParseError::HeaderMismatch { .. })
    ));

    // Wrong column count rejected immediately on excess tabs
    let bad_cols = "a\tb\n1\t2\t3\n";
    assert!(matches!(
        parse_tsv("cols.tsv", bad_cols, &["a", "b"]),
        Err(ParseError::ColumnCount {
            line: 2,
            expected: 2,
            found: 3,
            ..
        })
    ));

    // Delimiter-heavy adversarial input fails immediately at line 1 header check
    let newlines = "\n".repeat(100_000);
    assert!(matches!(
        parse_tsv("nl.tsv", &newlines, &["a", "b"]),
        Err(ParseError::HeaderMismatch { .. })
    ));
}

#[test]
fn load_site_rejects_underflowing_negative_zero_and_symlinked_tsv() {
    let root = std::env::temp_dir().join(format!("portfolio-ssg-parse-neg-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).expect("mkdir");
    for name in [
        "site.tsv",
        "nav.tsv",
        "projects.tsv",
        "studies.tsv",
        "assets.tsv",
    ] {
        std::fs::copy(repo_content_dir().join(name), root.join(name)).expect("copy tsv");
    }
    std::fs::write(
        root.join("measurements.tsv"),
        "order\tid\tproject_slug\tmetric\tvalue\tunit\tworkload\tenvironment\tcommand\tevidence\n1\tm-neg\tbittorrent-sim\tUnderflow\t-1e-999\tx\tw\te\tc\tev\n",
    )
    .expect("write measurements");
    assert!(matches!(
        load_site(&root),
        Err(ParseError::InvalidField { field: "value", .. })
    ));

    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        std::fs::remove_file(root.join("measurements.tsv")).expect("rm");
        symlink(
            repo_content_dir().join("measurements.tsv"),
            root.join("measurements.tsv"),
        )
        .expect("symlink");
        assert!(matches!(
            load_site(&root),
            Err(ParseError::SymlinkRejected { .. })
        ));
    }
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn route_index_filters_zero_speedups_and_rejects_dir_file_collisions() {
    let meta = SiteMeta::new(
        "Site",
        "Tagline",
        "Author",
        "Description",
        "https://anuragmanoj.github.io",
        "https://github.com/anuragmanoj",
    )
    .expect("meta");
    let proj = Project::new(
        1,
        "alpha",
        "Alpha",
        "systems",
        Visibility::Private,
        "anuragmanoj/alpha",
        "Summary",
        "Desc",
        None,
    )
    .expect("proj");
    let m_pos =
        Measurement::new(1, "m-pos", "alpha", "Fast", 4.0, "x", "w", "e", "c", "ev").expect("pos");
    let m_zero = Measurement::new(2, "m-zero", "alpha", "Zero", 0.0, "x", "w", "e", "c", "ev")
        .expect("zero");
    let site = Site::new(
        meta.clone(),
        vec![NavItem::new(1, "Home", "/", false).expect("nav")],
        vec![proj.clone()],
        vec![],
        vec![m_pos.clone(), m_zero],
        vec![Asset::new("assets/site.css", "text/css", "CSS").expect("css")],
    )
    .expect("site");
    let speedups = benchmark_speedup_series(&site);
    assert_eq!(speedups.len(), 1);
    assert_eq!(speedups[0].id(), "m-pos");

    // File colliding with ancestor directory of generated chart (assets/charts vs assets/charts/benchmarks-speedup.svg)
    let dir_conflict_after = Site::new(
        meta.clone(),
        vec![NavItem::new(1, "Home", "/", false).expect("nav")],
        vec![proj.clone()],
        vec![],
        vec![m_pos],
        vec![Asset::new("assets/charts", "text/css", "Bad dir collision").expect("asset")],
    )
    .expect("site");
    assert!(matches!(
        RouteIndex::build(&dir_conflict_after),
        Err(RouteError::OutputCollision { .. })
    ));

    // File colliding before descendant path (assets/a vs assets/a/b.css)
    let dir_conflict_before = Site::new(
        meta,
        vec![NavItem::new(1, "Home", "/", false).expect("nav")],
        vec![proj],
        vec![],
        vec![],
        vec![
            Asset::new("assets/a", "text/css", "File").expect("a"),
            Asset::new("assets/a/b.css", "text/css", "Child").expect("b"),
        ],
    )
    .expect("site");
    assert!(matches!(
        RouteIndex::build(&dir_conflict_before),
        Err(RouteError::OutputCollision { .. })
    ));
}

#[test]
fn verified_portfolio_content_loads_and_indexes_cleanly() {
    let site = load_site(&repo_content_dir()).expect("load repo content");
    assert_eq!(site.projects().len(), 14);
    assert_eq!(site.studies().len(), 14);
    assert_eq!(site.measurements().len(), 48);
    assert!(site.projects().iter().all(|p| {
        if p.slug() == "kalki-fl" {
            p.visibility() == Visibility::Private && p.repo_url().is_none()
        } else {
            p.visibility() == Visibility::Public
                && p.repo_url()
                    .is_some_and(|u| u.starts_with("https://github.com/anuragmanoj/"))
        }
    }));

    let index = RouteIndex::build(&site).expect("build route index");
    assert!(index.get("/").is_some());
    assert!(index.get("/projects/").is_some());
    assert!(index.get("/benchmarks/").is_some());
    assert!(index.get("/projects/bittorrent-sim/").is_some());
    assert!(index.get("/studies/kalki-fl/").is_some());
    assert!(index.get(BENCHMARKS_CHART_ROUTE).is_some());

    let speedups = benchmark_speedup_series(&site);
    assert!(speedups.len() >= 10);
    assert!(!study_chart_series(&site, "bittorrent-sim").is_empty());
}

#[test]
fn route_index_detects_collisions_broken_links_missing_fragments_and_orphans() {
    let meta = SiteMeta::new(
        "Site",
        "Tagline",
        "Author",
        "Description",
        "https://anuragmanoj.github.io",
        "https://github.com/anuragmanoj",
    )
    .expect("meta");
    let proj = Project::new(
        1,
        "alpha",
        "Alpha",
        "systems",
        Visibility::Private,
        "anuragmanoj/alpha",
        "Summary",
        "Desc",
        None,
    )
    .expect("proj");

    // Static asset colliding with generated page output
    let colliding = Site::new(
        meta.clone(),
        vec![NavItem::new(1, "Home", "/", false).expect("nav")],
        vec![proj.clone()],
        vec![],
        vec![],
        vec![Asset::new("index.html", "text/css", "Bad collision").expect("asset")],
    )
    .expect("site");
    assert!(matches!(
        RouteIndex::build(&colliding),
        Err(RouteError::OutputCollision { .. })
    ));

    // Unknown internal nav route
    let bad_nav = Site::new(
        meta.clone(),
        vec![NavItem::new(1, "Ghost", "/ghost/", false).expect("nav")],
        vec![proj.clone()],
        vec![],
        vec![],
        vec![Asset::new("assets/site.css", "text/css", "Stylesheet").expect("asset")],
    )
    .expect("site");
    assert!(matches!(
        RouteIndex::build(&bad_nav),
        Err(RouteError::UnknownNavRoute { .. })
    ));

    // Valid site graph checks
    let site = Site::new(
        meta,
        vec![NavItem::new(1, "Home", "/", false).expect("nav")],
        vec![proj],
        vec![],
        vec![],
        vec![Asset::new("assets/site.css", "text/css", "Stylesheet").expect("asset")],
    )
    .expect("site");
    let index = RouteIndex::build(&site).expect("index");

    let mut fragments: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for r in ["/", "/projects/", "/projects/alpha/", "/benchmarks/"] {
        let mut ids = BTreeSet::new();
        ids.insert("main-content".to_string());
        fragments.insert(r.to_string(), ids);
    }

    // Orphan page detection (missing link to /projects/alpha/)
    let mut links = BTreeMap::new();
    links.insert(
        "/".to_string(),
        vec!["/projects/".to_string(), "/benchmarks/".to_string()],
    );
    assert_eq!(
        index.verify_graph(&links, &fragments),
        Err(RouteError::OrphanPage {
            route: "/projects/alpha/".to_string()
        })
    );

    // Missing fragment detection
    links.insert(
        "/projects/".to_string(),
        vec!["/projects/alpha/#does-not-exist".to_string()],
    );
    assert!(matches!(
        index.verify_graph(&links, &fragments),
        Err(RouteError::MissingFragment { .. })
    ));

    // Fully connected valid graph succeeds
    links.insert(
        "/projects/".to_string(),
        vec!["/projects/alpha/#main-content".to_string()],
    );
    assert!(index.verify_graph(&links, &fragments).is_ok());
}
