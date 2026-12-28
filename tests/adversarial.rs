#![forbid(unsafe_code)]

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use portfolio_ssg::model::{
    Asset, Measurement, NavItem, Project, Site, SiteMeta, Study, Visibility,
};
use portfolio_ssg::output::{build_site, read_asset_bytes, OutputError, MAX_ASSET_BYTES};
use portfolio_ssg::parse::{load_site, parse_tsv, ParseError, MAX_TSV_BYTES, SITE_HEADERS};
use portfolio_ssg::render::{escape_html, format_metric_value, render_all_pages};
use portfolio_ssg::routes::RouteIndex;
use portfolio_ssg::svg::{build_site_charts, compute_bar_width, BAR_MAX_WIDTH};
use portfolio_ssg::STRICT_META_CSP;

static TMP_SEQ: AtomicU64 = AtomicU64::new(1);

fn temp_dir(tag: &str) -> PathBuf {
    for _ in 0..64 {
        let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "portfolio-ssg-adv-{tag}-{}-{seq}",
            std::process::id()
        ));
        match fs::create_dir(&dir) {
            Ok(()) => return dir,
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(err) => panic!("create temp dir {}: {err}", dir.display()),
        }
    }
    panic!("failed to allocate unique temp dir for tag {tag}");
}

fn write_minimal_content(content_dir: &Path) {
    fs::create_dir_all(content_dir).expect("create content dir");
    fs::write(
        content_dir.join("site.tsv"),
        "title\ttagline\tauthor\tdescription\tbase_url\tgithub_url\n\
         Test Site\tTagline\tAuthor\tDescription\thttps://example.org\thttps://github.com/example\n",
    )
    .unwrap();
    fs::write(
        content_dir.join("nav.tsv"),
        "order\tlabel\thref\texternal\n1\tHome\t/\tfalse\n",
    )
    .unwrap();
    fs::write(
        content_dir.join("projects.tsv"),
        "order\tslug\ttitle\tcategory\tvisibility\trepo_name\tsummary\tdescription\trepo_url\n",
    )
    .unwrap();
    fs::write(
        content_dir.join("studies.tsv"),
        "order\tproject_slug\ttitle\tmethodology\tlimitations\tfigure_title\tfigure_caption\n",
    )
    .unwrap();
    fs::write(
        content_dir.join("measurements.tsv"),
        "order\tid\tproject_slug\tmetric\tvalue\tunit\tworkload\tenvironment\tcommand\tevidence\n",
    )
    .unwrap();
    fs::write(
        content_dir.join("assets.tsv"),
        "path\tmedia_type\talt_text\nassets/site.css\ttext/css\tMain stylesheet\n",
    )
    .unwrap();
}

#[test]
fn path_traversal_and_symlink_rejection_boundaries() {
    let root = temp_dir("traversal");
    let assets_dir = root.join("assets");
    let sub_dir = assets_dir.join("sub");
    fs::create_dir_all(&sub_dir).unwrap();
    fs::write(assets_dir.join("site.css"), b"body { color: #000; }\n").unwrap();
    fs::write(root.join("secret.txt"), b"top-secret").unwrap();

    for hostile in [
        "assets/../secret.txt",
        "assets//site.css",
        "assets/./site.css",
        "assets/sub\\..\\site.css",
        "assets/%2e%2e/secret.txt",
        "../assets/site.css",
        "assets/",
        "/etc/passwd",
        "other/site.css",
    ] {
        let err = read_asset_bytes(&assets_dir, hostile).expect_err(hostile);
        assert!(
            matches!(err, OutputError::Asset { .. }),
            "expected OutputError::Asset for `{hostile}`, got {err:?}"
        );
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;

        let link_file = assets_dir.join("linked.css");
        symlink(root.join("secret.txt"), &link_file).unwrap();
        let err = read_asset_bytes(&assets_dir, "assets/linked.css").unwrap_err();
        assert!(matches!(err, OutputError::SymlinkRejected { .. }));

        let outside_dir = root.join("outside");
        fs::create_dir_all(&outside_dir).unwrap();
        fs::write(outside_dir.join("leak.css"), b"leak").unwrap();
        symlink(&outside_dir, assets_dir.join("linked-dir")).unwrap();
        let err = read_asset_bytes(&assets_dir, "assets/linked-dir/leak.css").unwrap_err();
        assert!(matches!(err, OutputError::SymlinkRejected { .. }));

        let assets_link = root.join("assets-link");
        symlink(&assets_dir, &assets_link).unwrap();
        let err = read_asset_bytes(&assets_link, "assets/site.css").unwrap_err();
        assert!(matches!(err, OutputError::SymlinkRejected { .. }));
        let assets_link_slash = PathBuf::from(format!("{}/", assets_link.display()));
        let err = read_asset_bytes(&assets_link_slash, "assets/site.css").unwrap_err();
        assert!(matches!(err, OutputError::SymlinkRejected { .. }));

        let real_content = root.join("real-content");
        write_minimal_content(&real_content);
        let content_link = root.join("content-link");
        symlink(&real_content, &content_link).unwrap();
        let trailing_slash = PathBuf::from(format!("{}/", content_link.display()));
        let err = load_site(&trailing_slash).unwrap_err();
        assert!(
            matches!(err, ParseError::SymlinkRejected { .. }),
            "expected SymlinkRejected on trailing-slash symlink dir, got {err:?}"
        );

        let nested_parent = root.join("nested-real");
        write_minimal_content(&nested_parent.join("content"));
        let parent_link = root.join("parent-link");
        symlink(&nested_parent, &parent_link).unwrap();
        let intermediate = PathBuf::from(format!("{}/content/", parent_link.display()));
        let err = load_site(&intermediate).unwrap_err();
        assert!(
            matches!(err, ParseError::SymlinkRejected { .. }),
            "expected SymlinkRejected on intermediate symlink dir, got {err:?}"
        );
    }

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn tsv_and_asset_size_caps_and_malformed_inputs_never_panic() {
    let root = temp_dir("dos");
    let content_dir = root.join("content");
    let assets_dir = root.join("assets");
    write_minimal_content(&content_dir);
    fs::create_dir_all(&assets_dir).unwrap();

    // 16 MiB + 1 byte TSV rejected with FileTooLarge.
    let oversized_tsv = vec![b'a'; (MAX_TSV_BYTES as usize) + 1];
    fs::write(content_dir.join("site.tsv"), &oversized_tsv).unwrap();
    let err = load_site(&content_dir).unwrap_err();
    assert!(matches!(
        err,
        ParseError::FileTooLarge {
            limit: MAX_TSV_BYTES,
            ..
        }
    ));

    // 16 MiB + 1 byte asset rejected with OutputError::Asset.
    let oversized_asset = vec![b' '; (MAX_ASSET_BYTES as usize) + 1];
    fs::write(assets_dir.join("huge.css"), &oversized_asset).unwrap();
    let err = read_asset_bytes(&assets_dir, "assets/huge.css").unwrap_err();
    assert!(matches!(err, OutputError::Asset { .. }));

    // BOM, unterminated escape, invalid escape, and control characters.
    assert!(matches!(
        parse_tsv(
            "site.tsv",
            "\u{FEFF}title\ttagline\tauthor\tdescription\tbase_url\tgithub_url\n",
            SITE_HEADERS
        ),
        Err(ParseError::BomNotAllowed { .. })
    ));
    assert!(matches!(
        parse_tsv(
            "site.tsv",
            "title\ttagline\tauthor\tdescription\tbase_url\tgithub_url\na\tb\tc\td\te\tf\\",
            SITE_HEADERS
        ),
        Err(ParseError::UnterminatedEscape { .. })
    ));
    assert!(matches!(
        parse_tsv(
            "site.tsv",
            "title\ttagline\tauthor\tdescription\tbase_url\tgithub_url\na\tb\tc\td\te\t\\x\n",
            SITE_HEADERS
        ),
        Err(ParseError::InvalidEscape { ch: 'x', .. })
    ));
    for bad in [
        "title\ttagline\tauthor\tdescription\tbase_url\tgithub_url\na\tb\x00\tc\td\te\tf\n",
        "title\ttagline\tauthor\tdescription\tbase_url\tgithub_url\na\tb\x1b[31m\tc\td\te\tf\n",
        "title\ttagline\tauthor\tdescription\tbase_url\tgithub_url\r\na\tb\tc\td\te\tf\r\n",
    ] {
        assert!(
            matches!(
                parse_tsv("site.tsv", bad, SITE_HEADERS),
                Err(ParseError::ControlChar { .. })
            ),
            "expected ControlChar for {bad:?}"
        );
    }

    // Invalid UTF-8 in TSV file is cleanly rejected.
    fs::write(content_dir.join("site.tsv"), [0xff, 0xfe, 0xfd]).unwrap();
    assert!(matches!(
        load_site(&content_dir),
        Err(ParseError::InvalidUtf8 { .. })
    ));

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn metric_formatting_and_html_csp_escaping_invariants() {
    assert_eq!(format_metric_value(f64::NAN), "0");
    assert_eq!(format_metric_value(f64::INFINITY), "0");
    assert_eq!(format_metric_value(f64::NEG_INFINITY), "0");
    assert_eq!(format_metric_value(-0.0), "0");
    assert_eq!(format_metric_value(0.0), "0");
    assert_eq!(format_metric_value(1e-9), "1.00e-9");
    let max_fmt = format_metric_value(f64::MAX);
    assert!(!max_fmt.is_empty() && max_fmt.chars().all(|c| c.is_ascii_digit()));

    assert_eq!(compute_bar_width(f64::NAN, 10.0), 0.0);
    assert_eq!(compute_bar_width(10.0, f64::NAN), 0.0);
    assert_eq!(compute_bar_width(f64::INFINITY, 10.0), 0.0);
    assert_eq!(compute_bar_width(-5.0, 10.0), 0.0);
    assert_eq!(compute_bar_width(10.0, 0.0), 0.0);
    assert!((compute_bar_width(1e308, 1e308) - BAR_MAX_WIDTH).abs() < 1e-6);

    let payload = "<script>alert(\"xss\" & 'csp')</script><img src=x onerror=alert(1)>";
    let escaped = escape_html(payload);
    assert!(!escaped.contains('<') && !escaped.contains('>'));
    assert!(!escaped.contains('"') && !escaped.contains('\''));
    assert!(escaped.contains("&lt;script&gt;"));

    let site = Site::new(
        SiteMeta::new(
            payload,
            payload,
            payload,
            payload,
            "https://example.org",
            "https://github.com/example",
        )
        .unwrap(),
        vec![NavItem::new(1, payload, "/", false).unwrap()],
        vec![Project::new(
            1,
            "proj-a",
            payload,
            "systems",
            Visibility::Public,
            payload,
            payload,
            payload,
            Some("https://github.com/example/proj-a"),
        )
        .unwrap()],
        vec![Study::new(
            1,
            "proj-a",
            payload,
            payload,
            payload,
            Some(payload),
            Some(payload),
        )
        .unwrap()],
        vec![Measurement::new(
            1, "m-1", "proj-a", payload, 42.5, "x", payload, payload, payload, payload,
        )
        .unwrap()],
        vec![Asset::new("assets/site.css", "text/css", payload).unwrap()],
    )
    .unwrap();

    let index = RouteIndex::build(&site).unwrap();
    let charts = build_site_charts(&site);
    let chart_meta = charts
        .iter()
        .map(|(k, (p, _))| (k.clone(), p.clone()))
        .collect();
    let pages = render_all_pages(&site, &index, &chart_meta);
    assert!(!pages.is_empty());

    for page in &pages {
        assert!(page.html.contains(STRICT_META_CSP));
        assert!(!page.html.contains("<script"));
        assert!(!page.html.contains("<img src=x"));
        assert!(page.html.contains("&lt;script&gt;"));
        assert!(page.html.contains("&lt;img src=x onerror=alert(1)&gt;"));
    }
    for (_, svg) in charts.values() {
        assert!(!svg.contains("<script"));
        assert!(!svg.contains("<img src=x"));
    }

    // End-to-end build_site with hostile output symlink must fail cleanly.
    let root = temp_dir("build-symlink");
    let content_dir = root.join("content");
    let assets_dir = root.join("assets");
    write_minimal_content(&content_dir);
    fs::create_dir_all(&assets_dir).unwrap();
    fs::write(assets_dir.join("site.css"), b"body { color: #111; }\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        let real_out = root.join("real-out");
        fs::create_dir_all(&real_out).unwrap();
        let out_link = root.join("out-link");
        symlink(&real_out, &out_link).unwrap();
        let err = build_site(&content_dir, &assets_dir, &out_link).unwrap_err();
        assert!(matches!(err, OutputError::SymlinkRejected { .. }));
    }
    let _ = fs::remove_dir_all(&root);
}
