#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use portfolio_ssg::output::build_site;
use portfolio_ssg::render::{escape_html, format_metric_value};
use portfolio_ssg::STRICT_META_CSP;

fn repo_content_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("content")
}

fn collect_tree(root: &Path) -> BTreeMap<String, Vec<u8>> {
    fn walk(base: &Path, cur: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
        let mut entries: Vec<_> = fs::read_dir(cur)
            .expect("read_dir")
            .map(|e| e.expect("dir entry"))
            .collect();
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            let path = entry.path();
            if path.is_dir() {
                walk(base, &path, out);
            } else {
                let rel = path
                    .strip_prefix(base)
                    .expect("strip prefix")
                    .to_string_lossy()
                    .replace('\\', "/");
                out.insert(rel, fs::read(&path).expect("read file"));
            }
        }
    }
    let mut map = BTreeMap::new();
    walk(root, root, &mut map);
    map
}

#[test]
fn html_escaping_and_metric_formatting_are_exact() {
    assert_eq!(
        escape_html("<script>&\"'alert(1)</script>"),
        "&lt;script&gt;&amp;&quot;&#39;alert(1)&lt;/script&gt;"
    );
    assert_eq!(format_metric_value(0.0), "0");
    assert_eq!(format_metric_value(-0.0), "0");
    assert_eq!(format_metric_value(0.00001), "1.00e-5");
    assert_eq!(format_metric_value(8.27), "8.27");
    assert_eq!(format_metric_value(126.4466), "126.4466");
    assert_eq!(format_metric_value(50.0), "50");
}

#[test]
fn rendered_page_links_contain_only_internal_targets() {
    let site = portfolio_ssg::parse::load_site(&repo_content_dir()).expect("load");
    let index = portfolio_ssg::routes::RouteIndex::build(&site).expect("index");
    let pages = portfolio_ssg::render::render_all_pages(&site, &index, &BTreeMap::new());
    for page in &pages {
        assert!(
            page.links.iter().all(|l| !l.starts_with("https://")),
            "external link leaked into internal links on {}",
            page.route
        );
    }
}

#[cfg(unix)]
#[test]
fn build_site_rejects_fifo_asset_without_blocking() {
    let root = std::env::temp_dir().join(format!("portfolio-ssg-gen-fifo-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let assets_dir = root.join("assets");
    let out_dir = root.join("dist");
    fs::create_dir_all(&assets_dir).expect("mkdir assets");
    let fifo = assets_dir.join("site.css");
    let status = Command::new("mkfifo")
        .arg(&fifo)
        .status()
        .expect("run mkfifo");
    assert!(status.success());

    let err = build_site(&repo_content_dir(), &assets_dir, &out_dir)
        .expect_err("FIFO asset must be rejected");
    assert!(err.to_string().contains("not a regular file"));
    assert!(!out_dir.exists(), "output must not be published on failure");

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn repeated_builds_are_byte_identical_and_enforce_security_invariants() {
    let root = std::env::temp_dir().join(format!("portfolio-ssg-gen-det-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let assets_dir = root.join("assets");
    let out1 = root.join("dist1");
    let out2 = root.join("dist2");
    fs::create_dir_all(&assets_dir).expect("mkdir assets");
    fs::write(assets_dir.join("site.css"), "body { margin: 0; }\n").expect("write css");

    let r1 = build_site(&repo_content_dir(), &assets_dir, &out1).expect("build 1");
    let r2 = build_site(&repo_content_dir(), &assets_dir, &out2).expect("build 2");
    assert_eq!(r1, r2);
    assert_eq!(r1.pages_written, 31); // /, /projects/, /benchmarks/, 14 projects, 14 studies
    assert_eq!(r1.assets_written, 1);

    let tree1 = collect_tree(&out1);
    let tree2 = collect_tree(&out2);
    assert_eq!(tree1, tree2, "repeated builds must be byte-identical");

    // Verify CSP, zero scripts, zero inline styles, and semantic landmarks on every HTML file
    let expected_csp =
        format!("<meta http-equiv=\"Content-Security-Policy\" content=\"{STRICT_META_CSP}\">");
    for (rel, bytes) in &tree1 {
        if !rel.ends_with(".html") {
            continue;
        }
        let html = std::str::from_utf8(bytes).expect("utf-8 html");
        let csp_pos = html.find(&expected_csp).expect("strict meta CSP present");
        let css_pos = html
            .find("<link rel=\"stylesheet\" href=\"/assets/site.css\">")
            .expect("stylesheet link present");
        assert!(
            csp_pos < css_pos,
            "CSP must appear before stylesheet load in {rel}"
        );
        assert!(!html.contains("<script"), "no scripts allowed in {rel}");
        assert!(
            !html.contains(" style="),
            "no inline styles allowed in {rel}"
        );
        assert!(html.contains("<header "), "missing header in {rel}");
        assert!(html.contains("<nav "), "missing nav in {rel}");
        assert!(
            html.contains("<main id=\"main-content\""),
            "missing main in {rel}"
        );
        assert!(html.contains("<footer "), "missing footer in {rel}");
        assert_eq!(html.matches("<h1>").count(), 1, "exactly one h1 in {rel}");
    }

    // Verify CLI build subcommand succeeds and overwrites cleanly on rebuild
    let bin = env!("CARGO_BIN_EXE_portfolio-ssg");
    let out3 = root.join("dist-cli");
    for _ in 0..2 {
        let res = Command::new(bin)
            .args(["build", "--input"])
            .arg(repo_content_dir())
            .arg("--assets")
            .arg(&assets_dir)
            .arg("--output")
            .arg(&out3)
            .output()
            .expect("run cli build");
        assert!(
            res.status.success(),
            "stderr: {}",
            String::from_utf8_lossy(&res.stderr)
        );
    }
    assert_eq!(collect_tree(&out3), tree1);

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn raw_html_in_tsv_records_is_escaped_and_never_interpolated() {
    let root = std::env::temp_dir().join(format!("portfolio-ssg-gen-xss-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let content = root.join("content");
    let assets = root.join("assets");
    let out = root.join("dist");
    fs::create_dir_all(&content).expect("mkdir content");
    fs::create_dir_all(&assets).expect("mkdir assets");
    fs::write(assets.join("site.css"), "body { margin: 0; }\n").expect("css");

    fs::write(
        content.join("site.tsv"),
        "title\ttagline\tauthor\tdescription\tbase_url\tgithub_url\nSite <script>\tTag & \"quote\"\tAuthor 'A'\tDesc <b>bold</b>\thttps://example.com\thttps://github.com/anuragmanoj\n",
    )
    .expect("site");
    fs::write(
        content.join("nav.tsv"),
        "order\tlabel\thref\texternal\n1\tHome\t/\tfalse\n",
    )
    .expect("nav");
    fs::write(
        content.join("projects.tsv"),
        "order\tslug\ttitle\tcategory\tvisibility\trepo_name\tsummary\tdescription\trepo_url\n1\txss-test\t<img src=x onerror=alert(1)>\tsystems\tprivate\torg/xss\tSum <iframe>\tBody <svg onload=1>\t\n",
    )
    .expect("projects");
    fs::write(
        content.join("studies.tsv"),
        "order\tproject_slug\ttitle\tmethodology\tlimitations\tfigure_title\tfigure_caption\n",
    )
    .expect("studies");
    fs::write(
        content.join("measurements.tsv"),
        "order\tid\tproject_slug\tmetric\tvalue\tunit\tworkload\tenvironment\tcommand\tevidence\n",
    )
    .expect("measurements");
    fs::write(
        content.join("assets.tsv"),
        "path\tmedia_type\talt_text\nassets/site.css\ttext/css\tStylesheet\n",
    )
    .expect("assets");

    build_site(&content, &assets, &out).expect("build xss fixture");
    let index_html = fs::read_to_string(out.join("index.html")).expect("read index");
    assert!(!index_html.contains("<script>"));
    assert!(!index_html.contains("<img src=x"));
    assert!(index_html.contains("&lt;script&gt;"));
    assert!(index_html.contains("&lt;img src=x onerror=alert(1)&gt;"));

    let _ = fs::remove_dir_all(&root);
}
