use super::*;
use crate::catalog::{Kind, Resource};
use std::{
    fs,
    io::{Cursor, Write},
    os::unix::fs::symlink,
    time::Instant,
};

fn fixture(name: &str) -> PathBuf {
    let path = std::env::temp_dir()
        .canonicalize()
        .unwrap()
        .join(format!("searchlight-body-{}-{name}", std::process::id()));
    fs::create_dir_all(&path).unwrap();
    path
}

fn entry(home: &Path, name: &str, thread: &str) -> Entry {
    let path = home.join(name);
    let mut file = Entry::new("Codex.app".into()).link(
        name.into(),
        "Codex source · Atlas".into(),
        format!("file://{}", path.display()),
    );
    file.resource = Some(Arc::new(Resource {
        kind: Kind::Source,
        thread: Some(thread.into()),
        local: Some(path),
        artifact_source: None,
        keywords: name.into(),
    }));
    file
}

#[test]
fn exact_prefix_typos_and_filters() {
    let home = fixture("matches");
    fs::write(home.join("one.md"), "Frosting cafés calculateElapsedTime").unwrap();
    fs::write(home.join("two.rs"), "frostingGlass frosted waterfront").unwrap();
    fs::write(home.join("more.txt"), "frost").unwrap();
    let files = [
        entry(&home, "one.md", "a"),
        entry(&home, "two.rs", "b"),
        entry(&home, "more.txt", "a"),
        entry(&home, "one.md", "b"),
    ];
    let mut cache = Cache::default();
    assert!(cache.refresh(&home, &files, || false));
    let index = Index::build(&cache);
    assert_eq!(index.len(), 3);
    fs::remove_dir_all(&home).unwrap(); // Querying the snapshot needs no disk.
    let files: Snapshot = files.into();
    let find = |q| index.search(&files, q, None, false, Prefs::default());
    assert_eq!(find("frost"), [2, 0, 1, 3]);
    assert_eq!(find("file café"), [0, 3]);
    assert_eq!(find("elapsed"), [0, 3]);
    assert_eq!(find("codex atLas frsoting"), [0, 1, 3]);
    assert_eq!(find("source waterfrnt"), [1]);
    assert_eq!(find("file watefrnot"), [1]);
    assert!(find("content atlas").is_empty());
    assert!(find("claude frost").is_empty());
    assert!(find("thread frost").is_empty());
    assert!(find("app frost").is_empty());
    assert!(find("frost nonexistent").is_empty());
    assert!(find("one.md").is_empty());
    assert_eq!(find("one.md frost"), [0, 3]);
    assert_eq!(
        index.search(&files, "frost", Some("a"), true, Prefs::default()),
        [2, 0]
    );
    let reversed: Snapshot = files.iter().rev().cloned().collect();
    assert_eq!(
        index.search(&reversed, "waterfront", None, true, Prefs::default()),
        [2]
    );
    for prefs in [
        Prefs {
            contents: false,
            ..Prefs::default()
        },
        Prefs {
            codex: false,
            ..Prefs::default()
        },
        Prefs {
            agents: false,
            ..Prefs::default()
        },
        Prefs {
            files: false,
            ..Prefs::default()
        },
    ] {
        assert!(index.search(&files, "frost", None, true, prefs).is_empty());
    }
}

#[test]
fn changes_without_a_new_thread_and_removals() {
    let home = fixture("changes");
    let files = [entry(&home, "notes.md", "a")];
    let path = home.join("notes.md");
    let mut cache = Cache::default();
    fs::write(&path, "peach").unwrap();
    assert!(cache.refresh(&home, &files, || false));
    assert!(!cache.refresh(&home, &files, || false));
    fs::write(home.join("tmp"), "mango").unwrap();
    fs::rename(home.join("tmp"), &path).unwrap();
    assert!(cache.refresh(&home, &files, || false));
    let index = Index::build(&cache);
    assert_eq!(index.lookup("peach"), [u8::MAX]);
    assert_eq!(index.lookup("mango"), [0]);
    fs::remove_file(&path).unwrap();
    assert!(cache.refresh(&home, &files, || false));
    assert!(cache.0.is_empty());
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn skips_sensitive_binary_oversize_and_redirected_paths() {
    let home = fixture("safe");
    fs::create_dir_all(home.join("Library")).unwrap();
    for name in [
        "Library/config.txt",
        ".env",
        "credentials.json",
        "secrets.txt",
        "test.png",
    ] {
        fs::write(home.join(name), "excluded").unwrap();
    }
    fs::write(home.join("binary.txt"), b"x\0y").unwrap();
    fs::write(home.join("visible.txt"), "ordinary").unwrap();
    fs::File::create(home.join("big.txt"))
        .unwrap()
        .set_len(3_000_000)
        .unwrap();
    symlink(home.join("visible.txt"), home.join("redirect.txt")).unwrap();
    symlink(&home, home.join("via")).unwrap();
    let files = [
        "Library/config.txt",
        ".env",
        "credentials.json",
        "secrets.txt",
        "test.png",
        "binary.txt",
        "big.txt",
        "redirect.txt",
        "via/visible.txt",
        "Library/../visible.txt",
        "/etc/hosts",
    ]
    .map(|name| entry(&home, name, "a"));
    let mut cache = Cache::default();
    cache.refresh(&home, &files, || false);
    assert_eq!(Index::build(&cache).len(), 0);
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn office_indexes_document_text_only() {
    let home = fixture("office");
    for (file, part) in [
        ("plan.docx", "word/document.xml"),
        ("slides.pptx", "ppt/slides/slide1.xml"),
        ("grid.xlsx", "xl/sharedStrings.xml"),
    ] {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        zip.start_file(part, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(b"<x><t>Strawberry</t><id>hidden</id></x>")
            .unwrap();
        fs::write(home.join(file), zip.finish().unwrap().into_inner()).unwrap();
        let path = home.join(file);
        assert_eq!(
            extract::read(&path, extract::inspect(&home, &path).unwrap())
                .unwrap()
                .trim(),
            "Strawberry"
        );
    }
    fs::remove_dir_all(home).unwrap();
}

#[test]
#[ignore = "Benchmarks local file content search without printing paths or text"]
fn local_content() {
    let prefs = Prefs::default();
    let home = std::env::home_dir().unwrap();
    let mut entries = catalog::scan(prefs, &[]);
    crate::projects::files::Index::default().append(&home, &mut entries, prefs);
    let mut cache = Cache::default();
    let start = Instant::now();
    cache.refresh(&home, &entries, || false);
    let scan = start.elapsed();
    let index = Index::build(&cache);
    let built = start.elapsed();
    let start = Instant::now();
    cache.refresh(&home, &entries, || false);
    println!(
        "{} rows, {} files, {} terms, {} postings, extract {:?}, cold total {:?}, cached {:?}",
        entries.len(),
        index.len(),
        index.terms.len(),
        index.postings.len(),
        scan,
        built,
        start.elapsed()
    );
    let entries: Snapshot = entries.into();
    let mut times = Vec::new();
    for q in [
        "rust",
        "desktop",
        "func",
        "implement",
        "applicaiton",
        "config server",
        "readme",
        "background",
        "rendring",
        "indxe",
    ]
    .into_iter()
    .cycle()
    .take(1000)
    {
        let now = Instant::now();
        std::hint::black_box(index.search(&entries, q, None, true, prefs));
        times.push(now.elapsed());
    }
    times.sort_unstable();
    println!("content median {:?} p95 {:?}", times[500], times[949]);
}

#[test]
fn pdf_uses_selectable_text() {
    let home = fixture("pdf");
    let path = home.join("guide.pdf");
    let stream = "BT /F1 16 Tf 30 60 Td (Orchard) Tj ET";
    let mut pdf = String::from("%PDF-1.4\n");
    let mut xref = String::from("xref\n0 6\n0000000000 65535 f \n");
    for (i, value) in [
        "<< /Type /Catalog /Pages 2 0 R >>",
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 200] /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>",
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
        &format!("<< /Length {} >>\nstream\n{stream}\nendstream", stream.len()),
    ].into_iter().enumerate() {
        xref.push_str(&format!("{:010} 00000 n \n",pdf.len()));
        pdf.push_str(&format!("{} 0 obj\n{value}\nendobj\n",i+1));
    }
    pdf.push_str(&format!(
        "{xref}trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n{}\n%%EOF\n",
        pdf.len()
    ));
    fs::write(&path, pdf).unwrap();
    let text = extract::read(&path, extract::inspect(&home, &path).unwrap()).unwrap();
    assert!(text.contains("Orchard"));
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn published_artifact_uses_local_source_without_changing_open_target() {
    let home = fixture("artifact");
    let path = home.join("screen.tsx");
    fs::write(&path, "const highlightColor = 'lavender'").unwrap();
    let mut artifact = Entry::new("Claude.app".into()).link(
        "Demo".into(),
        "Claude artifact".into(),
        "https://claude.ai/artifact/demo".into(),
    );
    artifact.resource = Some(Arc::new(Resource {
        kind: Kind::Artifact,
        thread: None,
        local: None,
        keywords: String::new(),
        artifact_source: Some(path),
    }));
    let entries: Snapshot = Arc::from([artifact]);
    let mut cache = Cache::default();
    cache.refresh(&home, &entries, || false);
    let index = Index::build(&cache);
    assert_eq!(
        index.search(&entries, "artifacts lavendr", None, true, Prefs::default()),
        [0]
    );
    assert_eq!(
        entries[0].url.as_deref(),
        Some("https://claude.ai/artifact/demo")
    );
    assert!(entries[0].resource.as_ref().unwrap().local.is_none());
    fs::remove_dir_all(home).unwrap();
}
