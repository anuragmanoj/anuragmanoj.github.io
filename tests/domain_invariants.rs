#![forbid(unsafe_code)]

use std::path::PathBuf;
use std::process::Command;

use portfolio_ssg::model::{
    validate_https_url, validate_internal_route, validate_relative_asset_path, validate_slug,
    Asset, DomainError, Measurement, NavItem, Page, Project, Section, Site, SiteMeta, Study,
    Visibility, MAX_SLUG_BYTES,
};

fn fixture_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join("invalid")
        .join(name)
}

fn sample_meta() -> SiteMeta {
    SiteMeta::new(
        "Portfolio",
        "Verified systems engineering",
        "Anurag Manoj Pandey",
        "Clean-room implementations and verified benchmark records.",
        "https://anuragmanoj.github.io",
        "https://github.com/anuragmanoj",
    )
    .expect("valid sample meta")
}

#[test]
fn slug_validation_enforces_ascii_grammar_and_length() {
    assert!(validate_slug("a").is_ok());
    assert!(validate_slug("bittorrent-sim-2026").is_ok());
    let max_valid = "a".repeat(MAX_SLUG_BYTES);
    assert!(validate_slug(&max_valid).is_ok());
    let too_long = "a".repeat(MAX_SLUG_BYTES + 1);
    assert!(matches!(
        validate_slug(&too_long),
        Err(DomainError::InvalidSlug { .. })
    ));

    let fixture = std::fs::read_to_string(fixture_path("bad_slugs.txt")).expect("read fixture");
    for line in fixture.lines() {
        assert!(
            matches!(validate_slug(line), Err(DomainError::InvalidSlug { .. })),
            "expected slug {line:?} to fail"
        );
    }
}

#[test]
fn url_and_path_validators_reject_traversal_and_unsafe_schemes() {
    assert!(validate_https_url("u", "https://github.com/anuragmanoj").is_ok());
    assert!(validate_internal_route("r", "/").is_ok());
    assert!(validate_internal_route("r", "/projects/bittorrent-sim/").is_ok());
    assert!(validate_internal_route("r", "/benchmarks/#project-dart").is_ok());
    assert!(validate_relative_asset_path("assets/site.css").is_ok());

    let fixture = std::fs::read_to_string(fixture_path("bad_urls.txt")).expect("read fixture");
    for line in fixture.lines() {
        assert!(
            validate_https_url("u", line).is_err(),
            "expected https url {line:?} to fail"
        );
        assert!(
            validate_internal_route("r", line).is_err(),
            "expected internal route {line:?} to fail"
        );
    }

    for bad_path in [
        "",
        "/etc/passwd",
        "../secret.css",
        "assets/../site.css",
        "assets\\site.css",
        "assets/%2e%2e/site.css",
        "assets/site.css/",
    ] {
        assert!(
            validate_relative_asset_path(bad_path).is_err(),
            "expected asset path {bad_path:?} to fail"
        );
    }
}

#[test]
fn private_project_rejects_public_url_and_measurement_enforces_finite_evidence() {
    let err = Project::new(
        1,
        "bittorrent-sim",
        "BitTorrent Sim",
        "distributed-systems",
        Visibility::Private,
        "anuragmanoj/bittorrent-sim",
        "Discrete-event P2P simulator",
        "Clean-room simulator.",
        Some("https://github.com/anuragmanoj/bittorrent-sim"),
    )
    .expect_err("private repo must reject public link");
    assert_eq!(
        err,
        DomainError::PrivateRepoUrlNotAllowed {
            slug: "bittorrent-sim".to_string()
        }
    );

    for bad_val in [-0.01, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert!(matches!(
            Measurement::new(
                1,
                "m1",
                "bittorrent-sim",
                "Speedup",
                bad_val,
                "x",
                "20 peers",
                "macOS arm64",
                "cargo test",
                "anuragmanoj/bittorrent-sim@491c60d"
            ),
            Err(DomainError::InvalidMetricValue { .. })
        ));
    }

    let missing_ev = Measurement::new(
        1,
        "m1",
        "bittorrent-sim",
        "Speedup",
        8.27,
        "x",
        "20 peers",
        "macOS arm64",
        "cargo test",
        "   ",
    );
    assert_eq!(
        missing_ev,
        Err(DomainError::EmptyField { field: "evidence" })
    );

    let zero_norm = Measurement::new(
        1,
        "m-zero",
        "bittorrent-sim",
        "Max error",
        -0.0,
        "abs",
        "20 peers",
        "macOS arm64",
        "cargo test",
        "anuragmanoj/bittorrent-sim@491c60d",
    )
    .expect("zero value allowed");
    assert_eq!(zero_norm.value().to_bits(), 0.0_f64.to_bits());
}

#[test]
fn site_aggregate_enforces_uniqueness_references_and_deterministic_order() {
    let p_b = Project::new(
        2,
        "beta-engine",
        "Beta Engine",
        "systems",
        Visibility::Private,
        "anuragmanoj/beta",
        "Summary B",
        "Description B",
        None,
    )
    .expect("valid p_b");
    let p_a = Project::new(
        1,
        "alpha-engine",
        "Alpha Engine",
        "systems",
        Visibility::Private,
        "anuragmanoj/alpha",
        "Summary A",
        "Description A",
        None,
    )
    .expect("valid p_a");
    let study_missing = Study::new(
        1,
        "missing-project",
        "Missing Study",
        "Method",
        "Limits",
        None,
        None,
    )
    .expect("valid study record");

    let err = Site::new(
        sample_meta(),
        vec![NavItem::new(1, "Home", "/", false).expect("nav")],
        vec![p_b.clone(), p_a.clone()],
        vec![study_missing],
        vec![],
        vec![Asset::new("assets/site.css", "text/css", "Stylesheet").expect("asset")],
    )
    .expect_err("dangling study reference must fail");
    assert_eq!(
        err,
        DomainError::MissingReference {
            kind: "study",
            slug: "missing-project".to_string()
        }
    );

    let site = Site::new(
        sample_meta(),
        vec![
            NavItem::new(2, "Projects", "/projects/", false).expect("nav"),
            NavItem::new(1, "Home", "/", false).expect("nav"),
        ],
        vec![p_b, p_a],
        vec![],
        vec![],
        vec![Asset::new("assets/site.css", "text/css", "Stylesheet").expect("asset")],
    )
    .expect("valid site");
    assert_eq!(site.projects()[0].slug(), "alpha-engine");
    assert_eq!(site.projects()[1].slug(), "beta-engine");
    assert_eq!(site.nav()[0].label(), "Home");

    let dup_page = Page::new(
        "/",
        "Home",
        "Landing",
        vec![
            Section::new("overview", "Overview", "First").expect("s1"),
            Section::new("overview", "Duplicate", "Second").expect("s2"),
        ],
    );
    assert_eq!(
        dup_page,
        Err(DomainError::DuplicateId {
            kind: "section",
            id: "overview".to_string()
        })
    );
}

#[test]
fn cli_handles_help_version_and_invalid_flags() {
    let bin = env!("CARGO_BIN_EXE_portfolio-ssg");

    let help = Command::new(bin).arg("--help").output().expect("run help");
    assert!(help.status.success());
    assert!(String::from_utf8_lossy(&help.stdout).contains("portfolio-ssg build"));

    let ver = Command::new(bin)
        .arg("--version")
        .output()
        .expect("run version");
    assert!(ver.status.success());
    assert!(String::from_utf8_lossy(&ver.stdout).contains("0.1.0"));

    let bad = Command::new(bin)
        .args(["build", "--unknown"])
        .output()
        .expect("run unknown");
    assert_eq!(bad.status.code(), Some(2));

    let missing_val = Command::new(bin)
        .args(["build", "--input", "--output", "dist"])
        .output()
        .expect("run missing val");
    assert_eq!(missing_val.status.code(), Some(2));
}
