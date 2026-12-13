use crate::aliases::Aliases;
use fuzzy_matcher::{FuzzyMatcher, skim::SkimMatcherV2};
use gpui::{Image, ImageFormat};
use objc2::AnyThread;
use objc2_app_kit::{NSBitmapImageFileType, NSBitmapImageRep, NSWorkspace};
use objc2_foundation::{NSDictionary, NSRect, NSString, NSURL};
use std::{
    fs,
    hash::{DefaultHasher, Hash, Hasher},
    path::{Path, PathBuf},
    sync::Arc,
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Source,
    File,
    Artifact,
}

#[derive(PartialEq, Eq)]
pub struct Resource {
    pub kind: Kind,
    pub thread: Option<String>,
    pub local: Option<PathBuf>,
    pub artifact_source: Option<PathBuf>,
    pub keywords: String,
}

impl Resource {
    pub fn content_path(&self) -> Option<&PathBuf> {
        self.local.as_ref().or(self.artifact_source.as_ref())
    }
}

#[derive(Clone)]
pub struct Entry {
    pub name: String,
    key: String,
    pub detail: String,
    detail_key: String,
    pub url: Option<String>,
    pub resource: Option<Arc<Resource>>,
    pub path: PathBuf,
    pub modified: Option<std::time::SystemTime>,
    pub icon: Option<Arc<Image>>,
}

impl Entry {
    pub(crate) fn new(path: PathBuf) -> Self {
        let name = path.file_stem().unwrap().to_string_lossy().into_owned();
        Self {
            key: name.to_lowercase(),
            detail: String::new(),
            detail_key: String::new(),
            url: None,
            resource: None,
            modified: path.metadata().and_then(|m| m.modified()).ok(),
            name,
            path,
            icon: None,
        }
    }
    pub fn link(&self, name: String, detail: String, url: String) -> Self {
        Self {
            key: name.to_lowercase(),
            name,
            detail_key: detail.to_lowercase(),
            detail,
            url: Some(url),
            ..self.clone()
        }
    }
    pub fn thread(&self) -> Option<&str> {
        if let Some(resource) = &self.resource {
            return resource.thread.as_deref();
        }
        self.url.as_deref().filter(|s| {
            s.starts_with("codex://threads/") || s.starts_with("claude://code/continue?session=")
        })
    }
    pub fn matches_resource(&self, resource: &Resource, scope: &str, thread: Option<&str>) -> bool {
        if thread.is_some_and(|t| self.thread() != Some(t)) {
            return false;
        }
        match scope {
            "" | "file" | "content" => true,
            "source" => resource.kind == Kind::Source,
            "artifact" | "artefact" => resource.kind == Kind::Artifact,
            "codex" | "claude" => self.detail_key.starts_with(scope),
            _ => false,
        }
    }
    pub fn matches_metadata(&self, resource: &Resource, word: &str) -> bool {
        self.key.contains(word)
            || self.detail_key.contains(word)
            || resource.keywords.contains(word)
    }

    pub fn subtitle(&self, recent: bool, scoped: bool) -> String {
        if recent {
            return "Recent".into();
        }
        if scoped
            && let Some(parent) = self
                .resource
                .as_ref()
                .and_then(|r| r.local.as_deref())
                .and_then(Path::parent)
        {
            let kind = self.detail.split(" · ").next().unwrap_or("File");
            let path = parent.to_string_lossy();
            let folder = if let Some((offset, _)) = path.char_indices().rev().nth(58) {
                format!("…{}", &path[offset..])
            } else {
                path.into_owned()
            };
            return format!("{kind} · {folder}");
        }
        self.detail.clone()
    }

    pub fn open_link(link: &str) -> bool {
        NSURL::URLWithString(&NSString::from_str(link))
            .is_some_and(|url| NSWorkspace::sharedWorkspace().openURL(&url))
    }
    pub fn open(&self) -> bool {
        // References come from session records. Reveal local paths without
        // executing scripts, launching bundles or following embedded URLs.
        if let Some(path) = self.resource.as_ref().and_then(|r| r.local.as_ref()) {
            return NSWorkspace::sharedWorkspace().selectFile_inFileViewerRootedAtPath(
                Some(&NSString::from_str(&path.to_string_lossy())),
                &NSString::from_str(""),
            );
        }
        if let Some(link) = &self.url {
            return Self::open_link(link);
        }
        NSWorkspace::sharedWorkspace().openURL(&NSURL::fileURLWithPath(&NSString::from_str(
            &self.path.to_string_lossy(),
        )))
    }
    pub fn load_icon(&self) -> Option<Arc<Image>> {
        let mut hash = DefaultHasher::new();
        self.path.hash(&mut hash);
        self.modified.hash(&mut hash);
        let dir = std::env::home_dir()?.join("Library/Caches/dev.searchlight.launcher");
        let file = dir.join(format!("{:x}.png", hash.finish()));
        let bytes = fs::read(&file)
            .ok()
            .filter(|b| b.starts_with(b"\x89PNG"))
            .or_else(|| {
                let bytes = objc2::rc::autoreleasepool(|_| png(&self.path))?;
                let _ = fs::create_dir_all(dir);
                let tmp = file.with_extension(format!("{}.tmp", std::process::id()));
                if fs::write(&tmp, &bytes).is_ok() {
                    let _ = fs::rename(tmp, file);
                }
                Some(bytes)
            })?;
        Some(Arc::new(Image::from_bytes(ImageFormat::Png, bytes)))
    }
}

fn png(path: &Path) -> Option<Vec<u8>> {
    let icon = NSWorkspace::sharedWorkspace().iconForFile(&NSString::from_str(path.to_str()?));
    let mut rect = NSRect::default();
    rect.size.width = 64.;
    rect.size.height = 64.;
    // AppKit receives a valid in/out rectangle and no optional drawing hints.
    let cg = unsafe { icon.CGImageForProposedRect_context_hints(&mut rect, None, None) }?;
    let bitmap = NSBitmapImageRep::initWithCGImage(NSBitmapImageRep::alloc(), &cg);
    // Empty properties request the encoder defaults.
    let data = unsafe {
        bitmap.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new())
    }?;
    Some(data.to_vec())
}

fn visit(dir: &Path, entries: &mut Vec<Entry>) {
    let Ok(items) = fs::read_dir(dir) else { return };
    for item in items.flatten() {
        if item.file_name().as_encoded_bytes().starts_with(b".") {
            continue;
        }
        let path = item.path();
        if path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("app"))
            && path.is_dir()
        {
            entries.push(Entry::new(path));
        } else if item.file_type().is_ok_and(|t| t.is_dir()) {
            visit(&path, entries)
        }
    }
}
pub fn app_roots() -> Vec<PathBuf> {
    let mut roots = vec![PathBuf::from("/Applications")];
    if let Some(home) = std::env::home_dir() {
        roots.push(home.join("Applications"));
    }
    roots
}

pub fn applications(roots: &[PathBuf], extra: &[PathBuf]) -> Vec<Entry> {
    let mut entries = vec![];
    for root in roots {
        visit(root, &mut entries);
    }
    // Only include specific regular apps reported by macOS outside /Applications.
    // Checking paths and fetching their icons stays on the index worker.
    for path in extra {
        if path.is_dir() && !entries.iter().any(|e| e.path == *path) {
            entries.push(Entry::new(path.clone()));
        }
    }
    entries.sort_by(|a, b| a.key.cmp(&b.key).then(a.path.cmp(&b.path)));
    entries
}

#[cfg(test)]
pub fn scan(prefs: crate::Prefs, extra: &[PathBuf]) -> Vec<Entry> {
    let mut entries = applications(&app_roots(), extra);
    crate::projects::append(&mut entries, prefs.sources());
    entries
}
pub fn search(entries: &[Entry], query: &str) -> Vec<usize> {
    rank(entries, query, false, None, None)
}

pub fn search_with_aliases(entries: &[Entry], query: &str, aliases: &Aliases) -> Vec<usize> {
    rank(entries, query, false, None, Some(aliases))
}

pub fn search_files(entries: &[Entry], query: &str, thread: Option<&str>) -> Vec<usize> {
    rank(entries, query, true, thread, None)
}

pub fn split_scope(query: &str, files_only: bool) -> Option<(&str, &str)> {
    let (first, rest) = query.split_once(' ').unwrap_or((query, ""));
    let scope = first.trim_end_matches([':', 's']);
    let recognized = match scope {
        "app" | "project" | "thread" => !files_only,
        "content" | "codex" | "claude" | "file" | "source" | "artifact" | "artefact" => true,
        _ => false,
    };
    recognized.then_some((scope, rest.trim()))
}

fn rank(
    entries: &[Entry],
    query: &str,
    files_only: bool,
    thread: Option<&str>,
    aliases: Option<&Aliases>,
) -> Vec<usize> {
    let q = query.trim().to_lowercase();
    if !files_only && q.is_empty() {
        return (0..entries.len())
            .take_while(|&i| entries[i].url.is_none())
            .collect();
    }
    let matcher = SkimMatcherV2::default();
    let (scope, term) = split_scope(&q, files_only).unwrap_or(("", &q));
    let filtered = !scope.is_empty();
    let file_scope = matches!(
        scope,
        "content" | "file" | "source" | "artifact" | "artefact"
    );
    let words: Vec<_> = term.split_whitespace().collect();
    let mut matches: Vec<_> = entries
        .iter()
        .enumerate()
        .filter_map(|(i, e)| {
            let detail = e.detail_key.as_str();
            let kind = detail.split(" · ").next().unwrap_or_default();
            if let Some(r) = &e.resource {
                if scope == "content" || !e.matches_resource(r, scope, thread) {
                    return None;
                }
                // Match tokens across filename, folder, project and thread title.
                // Avoid fuzzy matching long paths or flooding short app queries.
                if !filtered && !files_only && term.len() < 3 && e.key != term {
                    return None;
                }
                let named = e.key.contains(term);
                if !named && !words.iter().all(|w| e.matches_metadata(r, w)) {
                    return None;
                }
                return Some((
                    e.key != q,
                    e.key != term,
                    !e.key.starts_with(term),
                    !named,
                    if named { 0 } else { 1100 },
                    i,
                ));
            }
            if files_only || file_scope {
                return None;
            }
            if filtered
                && !(if e.url.is_none() {
                    scope == "app" || (term.is_empty() && e.key == scope)
                } else {
                    kind.contains(scope)
                })
            {
                return None;
            }
            let project = detail.split_once(" · ").map_or("", |(_, name)| name);
            let rank_name = |name: &str| {
                let score = if term.is_empty() {
                    0
                } else if let Some(score) = matcher.fuzzy_match(name, term) {
                    score
                } else if detail.contains(term) {
                    -1000
                } else {
                    return None;
                };
                Some((
                    name != q,
                    name != term,
                    !name.starts_with(term),
                    !name.contains(term) && !project.contains(term),
                    -score,
                    i,
                ))
            };
            let mut best = rank_name(&e.key);
            if e.url.is_none()
                && !term.is_empty()
                && let Some(aliases) = aliases
            {
                for alias in aliases.get(&e.path) {
                    let key = alias.to_lowercase();
                    if key == term {
                        return Some((false, false, false, false, i64::MIN, i));
                    }
                    if let Some(rank) = rank_name(&key) {
                        best = Some(best.map_or(rank, |old| old.min(rank)));
                    }
                }
            }
            best
        })
        .collect();
    matches.sort_unstable();
    matches.into_iter().map(|m| m.5).collect()
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ranking() {
        let apps =
            ["My Code", "Code Editor", "Code", "Visual Studio Code"].map(|s| Entry::new(s.into()));
        assert_eq!(&search(&apps, " CODE ")[..2], &[2, 1]);
        assert_eq!(search(&apps, "vsc"), [3]);
        assert!(search(&apps, "zzz").is_empty());
        assert_eq!(search(&apps, "").len(), 4);
    }
    #[test]
    fn project_before_loose_title() {
        let app = Entry::new("ChatGPT.app".into());
        let entries = [
            app.link(
                "Research disabling Spotlight indexing".into(),
                "Codex thread".into(),
                "".into(),
            ),
            app.link(
                "Build launcher".into(),
                "Codex thread · searchlight".into(),
                "".into(),
            ),
        ];
        assert_eq!(search(&entries, "thread searchlight")[0], 1);
    }
    #[test]
    fn scopes() {
        let app = Entry::new("Claude.app".into());
        let entries = [
            app.clone(),
            app.link("Editor".into(), "Claude project".into(), "".into()),
            app.link("Editor".into(), "Codex project".into(), "".into()),
            app.link(
                "Fix layout".into(),
                "Codex thread · Editor".into(),
                "".into(),
            ),
        ];
        assert_eq!(search(&entries, ""), [0]);
        assert_eq!(search(&entries, "claude ed"), [1]);
        assert_eq!(search(&entries, "projects editor"), [1, 2]);
        assert_eq!(search(&entries, "thread editor"), [3]);
        assert_eq!(search(&entries, "codex layout"), [3]);
    }
    #[test]
    fn bundles_are_leaves() {
        let dir = std::env::temp_dir().join(format!("searchlight-test-{}", std::process::id()));
        fs::create_dir_all(dir.join("Tools/Editor.app/Contents/Helper.app")).unwrap();
        fs::create_dir_all(dir.join(".Hidden.app")).unwrap();
        let mut entries = vec![];
        visit(&dir, &mut entries);
        fs::remove_dir_all(dir).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].name, "Editor");
    }

    #[test]
    #[ignore = "Measures the local /Applications index"]
    fn local_search_latency() {
        let start = std::time::Instant::now();
        let entries = scan(crate::Prefs::default(), &[]);
        println!("First index {:?}", start.elapsed());
        assert!(!entries.is_empty());
        for kind in ["Codex project", "Codex thread", "Claude project"] {
            let n = entries
                .iter()
                .filter(|e| e.detail.starts_with(kind))
                .count();
            println!("{kind}: {n}");
            if let Some(example) = entries.iter().find(|e| e.detail.starts_with(kind)) {
                let url = NSURL::URLWithString(&NSString::from_str(example.url.as_ref().unwrap()))
                    .unwrap();
                let target = NSWorkspace::sharedWorkspace()
                    .URLForApplicationToOpenURL(&url)
                    .unwrap();
                println!("Handler: {}", target.path().unwrap());
            }
        }
        fn bench<T>(label: &str, n: usize, mut f: impl FnMut() -> T) {
            let mut runs = Vec::with_capacity(n);
            for _ in 0..n {
                let start = std::time::Instant::now();
                let result = std::hint::black_box(f());
                runs.push(start.elapsed());
                drop(result);
            }
            runs.sort_unstable();
            println!(
                "{label} n={n} median {:?} p95 {:?}",
                runs[n / 2],
                runs[(n * 95).div_ceil(100) - 1]
            );
        }
        let apps: Vec<_> = entries.iter().filter(|e| e.url.is_none()).collect();
        println!("{} apps, {} total", apps.len(), entries.len());
        let prefs = crate::Prefs::default();
        for (name, codex, claude) in [
            ("apps", false, false),
            ("apps + codex", true, false),
            ("apps + claude", false, true),
            ("full index", true, true),
        ] {
            bench(name, 40, || {
                scan(
                    crate::Prefs {
                        codex,
                        claude,
                        ..prefs
                    },
                    &[],
                )
            });
        }
        bench("cached icons", 40, || {
            apps.iter()
                .filter_map(|e| e.load_icon())
                .collect::<Vec<_>>()
        });
        bench("native PNG export", 20, || {
            objc2::rc::autoreleasepool(|_| {
                apps.iter().filter_map(|e| png(&e.path)).collect::<Vec<_>>()
            })
        });
        let mut queries = [
            "c",
            "ch",
            "gch",
            "code",
            "zzz",
            "thread searchlight",
            "claude",
            "project",
            "codex ui",
            "searchlight",
        ]
        .into_iter()
        .cycle();
        bench("ranking", 10000, || {
            search(&entries, queries.next().unwrap())
        });
    }
}
