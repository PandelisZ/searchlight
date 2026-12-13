// Session files are read only by the background indexer. Keep paths, titles and
// routing metadata in memory. The separate content worker never sees message bodies.
use super::*;
use crate::catalog::{Kind, Resource};
use serde_json::Value;
use std::{
    collections::HashMap,
    io::{BufRead, BufReader, Read, Seek, SeekFrom},
    os::unix::fs::MetadataExt,
    sync::Arc,
};

#[derive(Default, Clone, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct Artifact {
    title: Option<String>,
    url: Option<String>,
    source_path: Option<PathBuf>,
    updated_at: Option<i64>,
}

#[derive(Default)]
pub struct Index {
    codex: HashMap<String, History>,
    claude: HashMap<PathBuf, Log>,
}

#[derive(Default)]
struct History {
    next: i64,
    paths: HashMap<PathBuf, (Kind, i64)>,
}

fn resolve(cwd: &Path, raw: &str) -> Option<PathBuf> {
    if raw.is_empty()
        || raw.len() > 4096
        || raw.contains("://")
        || raw.chars().any(char::is_control)
    {
        return None;
    }
    let path = cwd.join(raw);
    (path.is_absolute() && path.file_name().is_some()).then_some(path)
}

impl History {
    fn record(&mut self, cwd: &Path, raw: &str, kind: Kind, stamp: i64) {
        let Some(path) = resolve(cwd, raw) else {
            return;
        };
        let item = self.paths.entry(path).or_insert((kind, stamp));
        if kind == Kind::Source {
            item.0 = kind;
        }
        item.1 = item.1.max(stamp);
    }

    fn item(&mut self, cwd: &Path, stamp: i64, ty: &str, item: &Value) {
        match ty {
            "userMessage" => {
                for block in item["content"].as_array().into_iter().flatten() {
                    if let Some(path) = block["path"].as_str() {
                        self.record(cwd, path, Kind::Source, stamp);
                    }
                    // Desktop injects a structured file list before the request.
                    let Some(list) = block["text"].as_str().and_then(|s| {
                        s.trim_start()
                            .strip_prefix("# Files mentioned by the user:")
                    }) else {
                        continue;
                    };
                    for line in list.lines().take_while(|l| !l.starts_with("# My request")) {
                        if let Some((_, path)) =
                            line.strip_prefix("## ").and_then(|s| s.split_once(": /"))
                        {
                            self.record(cwd, &format!("/{}", path.trim()), Kind::Source, stamp);
                        }
                    }
                }
            }
            "fileChange" if item["status"] == "completed" => {
                for change in item["changes"].as_array().into_iter().flatten() {
                    if let Some(path) = change["path"].as_str() {
                        self.record(cwd, path, Kind::File, stamp);
                    }
                }
            }
            "agentMessage" if item["phase"] == "final_answer" => {
                // Only explicit local Markdown links in final answers.
                for part in item["text"]
                    .as_str()
                    .unwrap_or_default()
                    .split("](")
                    .skip(1)
                {
                    if let Some((path, _)) = part.split_once(')')
                        && path.starts_with('/')
                        && !path.starts_with("//")
                    {
                        let path = path.split('#').next().unwrap_or_default();
                        if let Ok(path) = percent_encoding::percent_decode_str(path).decode_utf8() {
                            self.record(cwd, &path, Kind::File, stamp);
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

struct Context<'a> {
    host: &'a Entry,
    provider: &'static str,
    thread: Option<String>,
    title: &'a str,
    cwd: &'a Path,
}
type Rows = Vec<(i64, Entry)>;

impl Context<'_> {
    fn entry(
        &self,
        kind: Kind,
        name: String,
        url: String,
        path: Option<PathBuf>,
        keywords: String,
    ) -> Entry {
        let label = match kind {
            Kind::Source => "source",
            Kind::File => "file",
            Kind::Artifact => "artifact",
        };
        let mut detail = format!("{} {label}", self.provider);
        for s in [
            folder_name(self.cwd).as_str(),
            self.title.lines().next().unwrap_or_default().trim(),
        ] {
            if !s.is_empty() {
                detail.push_str(" · ");
                detail.extend(s.chars().take(160));
            }
        }
        let mut entry = self.host.link(name, detail, url);
        entry.resource = Some(Arc::new(Resource {
            kind,
            thread: self.thread.clone(),
            local: path,
            // Keep opening the published URL even when a local source can be indexed.
            artifact_source: if kind == Kind::Artifact {
                resolve(self.cwd, &keywords)
            } else {
                None
            },
            keywords: keywords.to_lowercase(),
        }));
        entry
    }

    fn files(&self, history: &History, rows: &mut Rows) {
        for (path, (kind, stamp)) in &history.paths {
            let raw = path.to_string_lossy();
            let url = format!("file://{raw}");
            rows.push((
                *stamp,
                self.entry(
                    *kind,
                    folder_name(path),
                    url,
                    Some(path.clone()),
                    raw.into_owned(),
                ),
            ));
        }
    }

    fn artifacts(&self, session: &Session, rows: &mut Rows) {
        let mut seen = BTreeSet::new();
        for a in session.published_artifacts.iter().flatten().rev() {
            let Some(url) = &a.url else { continue };
            if !url
                .strip_prefix("https://claude.ai/artifact/")
                .is_some_and(valid_id)
                || !seen.insert(url)
            {
                continue;
            }
            let name = a
                .title
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("Untitled artifact");
            let source = a.source_path.as_deref().unwrap_or(Path::new(""));
            let entry = self.entry(
                Kind::Artifact,
                name.chars().take(160).collect(),
                url.clone(),
                None,
                source.to_string_lossy().into_owned(),
            );
            rows.push((
                a.updated_at.or(session.last_activity_at).unwrap_or(0),
                entry,
            ));
        }
    }
}

fn valid_id(id: &str) -> bool {
    (1..=128).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

impl Index {
    pub fn append(&mut self, home: &Path, entries: &mut Vec<Entry>, prefs: crate::Prefs) {
        let prefs = prefs.sources();
        let app = |name: &str| entries.iter().find(|e| e.url.is_none() && e.name == name);
        let mut rows = Rows::new();
        if prefs.files
            && prefs.codex
            && let Some(host) = app("Codex").or_else(|| app("ChatGPT"))
        {
            let _ = self.codex(home, host, &mut rows);
        } else {
            self.codex.clear();
        }
        if prefs.files
            && prefs.claude
            && let Some(host) = app("Claude")
        {
            self.claude(home, host, &mut rows);
        } else {
            self.claude.clear();
        }
        rows.sort_unstable_by(|(a, x), (b, y)| {
            b.cmp(a)
                .then_with(|| x.url.cmp(&y.url))
                .then_with(|| x.thread().cmp(&y.thread()))
        });
        entries.extend(rows.into_iter().map(|(_, e)| e));
    }

    fn codex(&mut self, home: &Path, host: &Entry, rows: &mut Rows) -> rusqlite::Result<()> {
        let dir = home.join(".codex");
        let db = database(&dir, "state_")?;
        let history = database(&dir, "thread_history_")?;
        let mut threads = db.prepare("SELECT id,coalesce(nullif(name,''),title),cwd FROM threads WHERE source NOT LIKE '%subagent%' AND agent_role IS NULL")
            .or_else(|_| db.prepare("SELECT id,title,cwd FROM threads WHERE source NOT LIKE '%subagent%'"))?;
        let mut offsets = history.prepare("SELECT next_rollout_ordinal FROM thread_history_projection_state WHERE thread_id=?1").ok();
        let mut items = history.prepare("SELECT item_type,created_at_ms,item_json FROM thread_items
            WHERE thread_id=?1 AND rollout_ordinal>=?2 AND item_type IN ('userMessage','fileChange','agentMessage') ORDER BY rollout_ordinal")?;
        let mut seen = BTreeSet::new();
        let mut threads = threads.query([])?;
        while let Some(row) = threads.next()? {
            let id: String = row.get(0)?;
            if !valid_id(&id) {
                continue;
            }
            let cwd = PathBuf::from(row.get::<_, String>(2)?);
            let title: String = row.get(1)?;
            let ctx = Context {
                host,
                provider: "Codex",
                thread: Some(format!("codex://threads/{}", encode(&id))),
                title: &title,
                cwd: &cwd,
            };
            let cache = self.codex.entry(id.clone()).or_default();
            let end = offsets
                .as_mut()
                .and_then(|s| s.query_row([&id], |r| r.get::<_, i64>(0)).ok())
                .unwrap_or(0);
            if end == 0 || end < cache.next {
                *cache = History::default();
            }
            if end == 0 || cache.next != end {
                let mut records = items.query((&id, cache.next))?;
                while let Some(record) = records.next()? {
                    let raw = record.get_ref(2)?.as_bytes()?;
                    if let Ok(item) = serde_json::from_slice(raw) {
                        cache.item(&cwd, record.get(1)?, record.get_ref(0)?.as_str()?, &item);
                    }
                }
                cache.next = end;
            }
            // The corresponding history item may contain megabytes of inline
            // image data. Read just the names of generated files instead.
            let mut generated = History::default();
            for file in children(&dir.join("generated_images").join(&id)) {
                if cache.paths.contains_key(&file) {
                    continue;
                }
                if let Ok(m) = file.symlink_metadata()
                    && m.is_file()
                {
                    generated.record(&cwd, &file.to_string_lossy(), Kind::File, m.mtime() * 1000);
                }
            }
            ctx.files(cache, rows);
            ctx.files(&generated, rows);
            seen.insert(id);
        }
        self.codex.retain(|id, _| seen.contains(id));
        Ok(())
    }

    fn claude(&mut self, home: &Path, host: &Entry, rows: &mut Rows) {
        let mut desktop = HashMap::new();
        sessions(home, |s| {
            let thread = s.link();
            let cwd = s
                .origin
                .as_deref()
                .or(s.cwd.as_deref())
                .unwrap_or(Path::new(""));
            let ctx = Context {
                host,
                provider: "Claude",
                thread,
                title: s.title.as_deref().unwrap_or_default(),
                cwd,
            };
            ctx.artifacts(s, rows);
            if let Some(id) = &s.cli_session_id {
                desktop.insert(
                    id.clone(),
                    (ctx.thread, ctx.title.to_owned(), cwd.to_owned()),
                );
            }
        });
        let mut old = std::mem::take(&mut self.claude);
        for file in children(&home.join(".claude/projects")).flat_map(|p| children(&p)) {
            if file.extension().is_none_or(|ext| ext != "jsonl") {
                continue;
            }
            let mut log = old.remove(&file).unwrap_or_default();
            if log.refresh(&file).is_err() {
                continue;
            }
            let id = file.file_stem().unwrap_or_default().to_string_lossy();
            let session = desktop.get(id.as_ref());
            let title = session
                .map(|(_, text, _)| text.as_str())
                .filter(|t| !t.is_empty())
                .unwrap_or(&log.title);
            let ctx = Context {
                host,
                provider: "Claude",
                thread: session.and_then(|s| s.0.clone()),
                title,
                cwd: session.map(|s| &s.2).unwrap_or(&log.cwd),
            };
            ctx.files(&log.history, rows);
            self.claude.insert(file, log);
        }
    }
}

#[derive(Default)]
struct Log {
    stamp: Option<(u64, i64, i64, u64)>,
    offset: u64,
    title: String,
    cwd: PathBuf,
    history: History,
}

impl Log {
    fn refresh(&mut self, path: &Path) -> std::io::Result<()> {
        let meta = path.symlink_metadata()?;
        if !meta.is_file() {
            return Err(std::io::ErrorKind::InvalidData.into());
        }
        let stamp = (meta.ino(), meta.mtime(), meta.mtime_nsec(), meta.len());
        if self.stamp == Some(stamp) {
            return Ok(());
        }
        if self
            .stamp
            .is_some_and(|(ino, _, _, len)| ino != meta.ino() || meta.len() <= len)
        {
            *self = Self::default();
        }
        let mut file = fs::File::open(path)?;
        file.seek(SeekFrom::Start(self.offset))?;
        let mut reader = BufReader::with_capacity(128 * 1024, file.take(meta.len() - self.offset));
        let mut line = Vec::new();
        const LIMIT: u64 = 8 * 1024 * 1024;
        loop {
            line.clear();
            let n = (&mut reader).take(LIMIT).read_until(b'\n', &mut line)? as u64;
            if n == 0 {
                break;
            }
            if line.last() != Some(&b'\n') && n == LIMIT {
                self.offset += n + reader.skip_until(b'\n')? as u64;
                continue;
            }
            // Skip inline media, reasoning, API traces and other large records.
            let head = &line[..line.len().min(1024)];
            let prefix = head
                .utf8_chunks()
                .next()
                .map(|c| c.valid())
                .unwrap_or_default();
            if (prefix.contains("\"attachment\"")
                || prefix.contains("\"file-history-snapshot\"")
                || prefix.contains("\"custom-title\"")
                || prefix.contains("\"ai-title\"")
                || (prefix.contains("\"assistant\"")
                    && memchr::memmem::find(&line, b"\"file_path\"").is_some())
                || (prefix.contains("\"user\"")
                    && memchr::memmem::find(&line, b"\"filePath\"").is_some())
                || self.cwd.as_os_str().is_empty() && prefix.contains("\"cwd\""))
                && let Ok(record) = serde_json::from_slice::<Value>(&line)
            {
                self.record(&record, meta.mtime() * 1000);
            }
            // A partially written final line is reconsidered on the next append.
            if line.last() != Some(&b'\n') {
                break;
            }
            self.offset += n;
        }
        self.stamp = Some(stamp);
        Ok(())
    }

    fn record(&mut self, record: &Value, stamp: i64) {
        if let Some(cwd) = record["cwd"].as_str() {
            self.cwd = cwd.into();
        }
        match record["type"].as_str() {
            Some("custom-title" | "ai-title") => {
                if let Some(title) = record["customTitle"]
                    .as_str()
                    .or_else(|| record["aiTitle"].as_str().filter(|_| self.title.is_empty()))
                {
                    self.title = title.chars().take(160).collect();
                }
            }
            Some("file-history-snapshot") => {
                if let Some(files) = record["snapshot"]["trackedFileBackups"].as_object() {
                    for name in files.keys() {
                        self.history.record(&self.cwd, name, Kind::File, stamp);
                    }
                }
            }
            Some("attachment") => {
                let a = &record["attachment"];
                if let Some(name) = a["filename"].as_str().or_else(|| a["filePath"].as_str()) {
                    let kind = if a["type"] == "edited_text_file" {
                        Kind::File
                    } else {
                        Kind::Source
                    };
                    self.history.record(&self.cwd, name, kind, stamp);
                }
            }
            Some("assistant") => {
                for item in record["message"]["content"]
                    .as_array()
                    .into_iter()
                    .flatten()
                {
                    if item["type"] == "tool_use"
                        && matches!(item["name"].as_str(), Some("Edit" | "Write" | "MultiEdit"))
                        && let Some(path) = item["input"]["file_path"].as_str()
                    {
                        self.history.record(&self.cwd, path, Kind::File, stamp);
                    }
                }
            }
            Some("user") => {
                if let Some(name) = record["toolUseResult"]["filePath"].as_str() {
                    self.history.record(&self.cwd, name, Kind::File, stamp);
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Prefs,
        catalog::{search, search_files},
    };
    use std::time::Instant;

    fn fixture(name: &str) -> PathBuf {
        let home =
            std::env::temp_dir().join(format!("searchlight-test-{name}-{}", std::process::id()));
        fs::create_dir_all(&home).unwrap();
        home
    }

    #[test]
    fn codex_attachments_and_outputs_remain_scoped_and_refresh_incrementally() {
        let home = fixture("attachments");
        let dir = home.join(".codex");
        fs::create_dir_all(dir.join("generated_images/alpha")).unwrap();
        fs::write(dir.join("generated_images/alpha/render.png"), b"").unwrap();
        let db = Connection::open(dir.join("state_5.sqlite")).unwrap();
        db.execute_batch("CREATE TABLE threads(id TEXT,name TEXT,title TEXT,cwd TEXT,source TEXT,archived INT,agent_role TEXT);
          INSERT INTO threads VALUES('alpha',NULL,'Launch report','/Work/Atlas','desktop',1,NULL),
          ('beta','Roadmap','original','/Work/Atlas','desktop',0,NULL),
          ('sub',NULL,'Other','/Work/Atlas','subagent',0,NULL);").unwrap();
        let history = Connection::open(dir.join("thread_history_1.sqlite")).unwrap();
        history.execute_batch(r##"CREATE TABLE thread_items(thread_id TEXT,rollout_ordinal INT,item_type TEXT,created_at_ms INT,item_json TEXT);
            CREATE TABLE thread_history_projection_state(thread_id TEXT,next_rollout_ordinal INT);
            INSERT INTO thread_history_projection_state VALUES('alpha',4);
            INSERT INTO thread_items VALUES
            ('alpha',0,'userMessage',1,'{"content":[{"type":"localImage","path":"/work/SCR-123.png"},{"type":"text","text":"\n# Files mentioned by the user:\n\n## SCR-123.png: /work/SCR-123.png\n## Q4.pdf: /work/Q4.pdf\n# My request:\n## ignored: /work/private.txt"}]}'),
            ('alpha',1,'fileChange',2,'{"status":"completed","changes":[{"path":"deck.pptx"}]}'),
            ('alpha',2,'agentMessage',3,'{"phase":"final_answer","text":"[PDF](/work/Final%20Draft.pdf) [external](https://example.com)"}'),
            ('alpha',3,'userMessage',4,'invalid json'),
            ('beta',0,'userMessage',5,'{"content":[{"path":"/work/SCR-123.png"}]}'),
            ('sub',0,'userMessage',5,'{"content":[{"path":"/work/private.txt"}]}');"##).unwrap();
        let mut index = Index::default();
        let mut scan = |prefs| {
            let mut entries = vec![Entry::new("Codex.app".into())];
            index.append(&home, &mut entries, prefs);
            entries
        };
        let data = scan(Prefs::default());
        assert_eq!(search(&data, ""), [0]);
        assert_eq!(search(&data, "source SCR-123").len(), 2);
        assert_eq!(search(&data, "file atlas launch pdf").len(), 2);
        assert!(search(&data, "private.txt").is_empty());
        assert_eq!(search(&data, "files roadmap").len(), 1);
        assert_eq!(
            search_files(&data, "", Some("codex://threads/alpha")).len(),
            5
        );
        assert_eq!(
            search_files(&data, "sources", Some("codex://threads/alpha")).len(),
            2
        );
        let first = search(&data, "Final Draft.pdf")[0];
        assert_eq!(data[first].name, "Final Draft.pdf");
        assert_eq!(data[first].thread(), Some("codex://threads/alpha"));
        history.execute_batch(r#"INSERT INTO thread_items VALUES('alpha',4,'fileChange',6,'{"status":"completed","changes":[{"path":"notes.md"}]}');
            UPDATE thread_history_projection_state SET next_rollout_ordinal=5;"#).unwrap();
        assert_eq!(search(&scan(Prefs::default()), "files").len(), 7);
        assert_eq!(
            scan(Prefs {
                codex: false,
                ..Default::default()
            })
            .len(),
            1
        );
        assert!(index.codex.is_empty());
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn claude_links_artifacts_and_sources_to_desktop_and_tolerates_partial_writes() {
        use std::io::Write;
        let home = fixture("artifacts");
        let dir =
            home.join("Library/Application Support/Claude/claude-code-sessions/account/profile");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("local_123.json"),r#"{"sessionId":"local_123","cliSessionId":"cli","title":"Map editor","originCwd":"/Work/Atlas","publishedArtifacts":[
          {"url":"https://claude.ai/artifact/abc","title":"Old"},
          {"url":"https://claude.ai/artifact/abc","title":"Trail planner","sourcePath":"map.tsx","updatedAt":888},
          {"url":"https://claude.ai.example.com/artifact/other","title":"Untrusted"},
          {"url":"file:///forbidden","title":"Untrusted"}]}"#).unwrap();
        let dir = home.join(".claude/projects/atlas");
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("cli.jsonl");
        fs::write(&file,r#"{"type":"attachment","cwd":"/Work/Atlas","attachment":{"type":"file","filename":"routes.csv"}}
{"type":"user","toolUseResult":{"filePath":"report.html"}}
{"type":"file-history-snapshot","snapshot":{"trackedFileBackups":{"report.html":{}}}}
{"type":"assistant","message":{"content":[{"type":"tool_use","name":"Write","input":{"file_path":"summary.txt","content":"private"}}]}}
{"type":"user","message":{"content":"private note with /tmp/surprise.pdf"}}
{"type":"attachment","attachment":{"filename":"#).unwrap();
        let mut index = Index::default();
        let mut scan = |prefs| {
            let mut entries = vec![Entry::new("Claude.app".into())];
            index.append(&home, &mut entries, prefs);
            entries
        };
        let data = scan(Prefs::default());
        assert_eq!(search(&data, "artefacts trail").len(), 1);
        assert_eq!(search(&data, "artifacts map.tsx").len(), 1);
        let artifact = data[search(&data, "artifacts map.tsx")[0]]
            .resource
            .as_ref()
            .unwrap();
        assert!(artifact.local.is_none());
        assert_eq!(
            artifact.content_path().unwrap(),
            Path::new("/Work/Atlas/map.tsx")
        );
        assert!(search(&data, "untrusted").is_empty());
        assert!(search(&data, "private").is_empty());
        assert_eq!(search(&data, "files atlas").len(), 4);
        assert_eq!(
            search_files(&data, "", Some("claude://code/continue?session=local_123")).len(),
            4
        );
        assert_eq!(search(&data, "sources").len(), 1);
        assert_eq!(search(&data, "codex").len(), 0);
        let mut log = fs::OpenOptions::new().append(true).open(&file).unwrap();
        log.write_all(b"\"/tmp/pins.png\"}}\n").unwrap();
        assert_eq!(search(&scan(Prefs::default()), "source pins").len(), 1);
        fs::write(&file, "{}\n").unwrap();
        assert_eq!(search(&scan(Prefs::default()), "files").len(), 1);
        assert_eq!(
            scan(Prefs {
                files: false,
                ..Default::default()
            })
            .len(),
            1
        );
        assert_eq!(
            scan(Prefs {
                agents: false,
                ..Default::default()
            })
            .len(),
            1
        );
        assert!(index.claude.is_empty());
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    #[ignore = "Measures local history discovery and ranking without printing titles or paths"]
    fn local_files() {
        let mut index = Index::default();
        let prefs = Prefs::default();
        let home = std::env::home_dir().unwrap();
        let base = crate::catalog::scan(prefs, &[]);
        let mut data = base.clone();
        for pass in 0..3 {
            data = base.clone();
            let start = Instant::now();
            index.append(&home, &mut data, prefs);
            println!(
                "Pass {pass}: {:?}, {} file references",
                start.elapsed(),
                data.len() - base.len()
            );
        }
        for q in [
            "source",
            "file codex",
            "file claude",
            "artifacts",
            "file png",
        ] {
            println!("{q} {}", search(&data, q).len());
        }
        let mut times = Vec::new();
        for q in [
            "c",
            "codex",
            "app",
            "file",
            "file png",
            "file claude",
            "artifact",
            "sources",
            "searchlight",
            "atlas png",
        ]
        .into_iter()
        .cycle()
        .take(10000)
        {
            let now = Instant::now();
            let result = std::hint::black_box(search(&data, q));
            times.push(now.elapsed());
            drop(result);
        }
        times.sort_unstable();
        println!(
            "{} entries, ranking median {:?}, p95 {:?}",
            data.len(),
            times[5000],
            times[9499]
        );
        if let Ok(name) = std::env::var("SEARCHLIGHT_SAMPLE_FILE") {
            assert!(!search_files(&data, &name, None).is_empty());
        }
    }
}
