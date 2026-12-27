#![forbid(unsafe_code)]

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use portfolio_ssg::model::{Asset, NavItem, Project, Site, SiteMeta, Visibility};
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

    // Wrong column count rejected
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
}

#[test]
fn verified_portfolio_content_loads_and_indexes_cleanly() {
    let site = load_site(&repo_content_dir()).expect("load repo content");
    assert_eq!(site.projects().len(), 13);
    assert_eq!(site.studies().len(), 13);
    assert_eq!(site.measurements().len(), 44);
    assert!(site
        .projects()
        .iter()
        .all(|p| p.visibility() == Visibility::Private && p.repo_url().is_none()));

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
