// Read-only project and session metadata. File discovery is isolated in files.
pub mod files;
use crate::catalog::Entry;
pub mod running;
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use rusqlite::{Connection, OpenFlags};
use serde::Deserialize;
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};

fn encode(s: &str) -> String {
    utf8_percent_encode(s, NON_ALPHANUMERIC).to_string()
}
fn folder_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}
fn database(dir: &Path, prefix: &str) -> rusqlite::Result<Connection> {
    let db = fs::read_dir(dir)
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter_map(|p| {
            let version = p
                .file_name()?
                .to_str()?
                .strip_prefix(prefix)?
                .strip_suffix(".sqlite")?
                .parse::<u32>()
                .ok()?;
            Some((version, p))
        })
        .max()
        .map(|(_, p)| p)
        .ok_or(rusqlite::Error::QueryReturnedNoRows)?;
    let conn = Connection::open_with_flags(db, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    conn.busy_timeout(std::time::Duration::from_millis(200))?;
    Ok(conn)
}

fn codex(home: &Path, entries: &mut Vec<Entry>, icon: &Entry) -> rusqlite::Result<()> {
    let dir = home.join(".codex");
    let conn = database(&dir, "state_")?;
    let mut roots = std::collections::HashMap::new();
    let project_sql = "SELECT p.id,p.name,r.path FROM projects p LEFT JOIN project_roots r
        ON p.id=r.project_id ORDER BY p.position,r.position";
    if let Ok(mut stmt) = conn.prepare(project_sql) {
        let mut seen = BTreeSet::new();
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, Option<String>>(2)?,
            ))
        })?;
        for (id, name, path) in rows.flatten() {
            if let Some(path) = path {
                roots.insert(path, name.clone());
            }
            if seen.insert(id.clone()) {
                entries.push(icon.link(
                    name,
                    "Codex project".into(),
                    format!("codex://new?projectId={}", encode(&id)),
                ));
            }
        }
    }
    let sql = "SELECT id,coalesce(nullif(name,''),title),cwd FROM threads
        WHERE archived=0 AND source NOT LIKE '%subagent%' AND agent_role IS NULL ORDER BY updated_at DESC";
    let legacy = "SELECT id,title,cwd FROM threads WHERE archived=0
        AND source NOT LIKE '%subagent%' ORDER BY updated_at DESC";
    let mut stmt = conn.prepare(sql).or_else(|_| conn.prepare(legacy))?;
    for (id, title, cwd) in stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        })?
        .flatten()
    {
        let path = Path::new(&cwd);
        let label = roots
            .get(&cwd)
            .cloned()
            .unwrap_or_else(|| folder_name(path));
        if !roots.contains_key(&cwd)
            && !path.starts_with(&dir)
            && path.is_absolute()
            && path.is_dir()
            && !label.is_empty()
        {
            roots.insert(cwd.clone(), label.clone());
            entries.push(icon.link(
                label.clone(),
                "Codex project".into(),
                format!("codex://new?path={}", encode(&cwd)),
            ));
        }
        let title = title
            .lines()
            .map(str::trim)
            .find(|l| !l.is_empty())
            .unwrap_or("Untitled thread")
            .chars()
            .take(160)
            .collect();
        let detail = if label.is_empty() || path.starts_with(&dir) {
            "Codex thread".into()
        } else {
            format!("Codex thread · {label}")
        };
        entries.push(icon.link(title, detail, format!("codex://threads/{}", encode(&id))));
    }
    Ok(())
}

#[derive(Deserialize)]
struct ClaudeConfig {
    projects: std::collections::BTreeMap<PathBuf, serde::de::IgnoredAny>,
}
#[derive(Deserialize, Clone, Default)]
#[serde(rename_all = "camelCase", default)]
struct Session {
    session_id: Option<String>,
    cli_session_id: Option<String>,
    published_artifacts: Option<Vec<files::Artifact>>,
    title: Option<String>,
    is_archived: Option<bool>,
    is_running: Option<bool>,
    status: Option<String>,
    last_activity_at: Option<i64>,
    interrupted_by_quit_at: Option<i64>,
    cwd: Option<PathBuf>,
    #[serde(rename = "originCwd")]
    origin: Option<PathBuf>,
}
impl Session {
    fn link(&self) -> Option<String> {
        let id = self.session_id.as_deref()?;
        let key = id.strip_prefix("local_")?;
        ((1..=64).contains(&key.len())
            && key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'))
        .then(|| format!("claude://code/continue?session={id}"))
    }
}
fn children(path: &Path) -> impl Iterator<Item = PathBuf> + use<> {
    fs::read_dir(path)
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
}
// Keep only routing, title and status metadata, never the session document.
type SessionCache = std::collections::HashMap<(PathBuf, std::time::SystemTime, u64), Session>;
static SESSIONS: std::sync::Mutex<Option<SessionCache>> = std::sync::Mutex::new(None);

fn sessions(home: &Path, mut visit: impl FnMut(&Session)) {
    let root = home.join("Library/Application Support/Claude/claude-code-sessions");
    let mut previous = SESSIONS.lock().unwrap().take().unwrap_or_default();
    let mut current = SessionCache::new();
    for file in children(&root)
        .flat_map(|p| children(&p))
        .flat_map(|p| children(&p))
    {
        if !file
            .file_name()
            .and_then(|s| s.to_str())
            .is_some_and(|s| s.starts_with("local_") && s.ends_with(".json"))
        {
            continue;
        }
        let Ok(meta) = file.metadata() else { continue };
        let Ok(stamp) = meta.modified() else { continue };
        let key = (file, stamp, meta.len());
        if let Some(session) = previous
            .remove(&key)
            .or_else(|| serde_json::from_slice(&fs::read(&key.0).ok()?).ok())
        {
            visit(&session);
            current.insert(key, session);
        }
    }
    *SESSIONS.lock().unwrap() = Some(current);
}
fn claude(home: &Path, entries: &mut Vec<Entry>, icon: &Entry) {
    let mut folders = BTreeSet::new();
    if let Some(config) = fs::read(home.join(".claude.json"))
        .ok()
        .and_then(|b| serde_json::from_slice::<ClaudeConfig>(&b).ok())
    {
        folders.extend(config.projects.into_keys());
    }
    sessions(home, |session| {
        if let Some(path) = session.origin.as_ref().or(session.cwd.as_ref()) {
            folders.insert(path.clone());
        }
        if session.is_archived != Some(true)
            && let Some(url) = session.link()
            && let Some(title) = session
                .title
                .as_deref()
                .and_then(|s| s.lines().next())
                .filter(|t| !t.trim().is_empty())
        {
            let project = session
                .origin
                .as_ref()
                .or(session.cwd.as_ref())
                .map(|p| folder_name(p))
                .unwrap_or_default();
            let label = if project.is_empty() {
                "Claude thread".into()
            } else {
                format!("Claude thread · {project}")
            };
            entries.push(icon.link(title.chars().take(160).collect(), label, url));
        }
    });
    for path in folders {
        if path.is_absolute() && path.is_dir() && path != home && path.parent().is_some() {
            entries.push(icon.link(
                folder_name(&path),
                "Claude project".into(),
                format!(
                    "claude://code/new?folder={}",
                    encode(&path.to_string_lossy())
                ),
            ));
        }
    }
}
pub fn append(entries: &mut Vec<Entry>, prefs: crate::Prefs) {
    let Some(home) = std::env::home_dir() else {
        return;
    };
    let app = |name: &str| entries.iter().find(|e| e.name == name).cloned();
    let codex_app = app("Codex").or_else(|| app("ChatGPT"));
    let claude_app = app("Claude");
    if prefs.codex
        && let Some(icon) = codex_app
        && let Err(e) = codex(&home, entries, &icon)
    {
        eprintln!("Codex index unavailable: {e}")
    }
    if !prefs.claude {
        SESSIONS.lock().unwrap().take();
    }
    if prefs.claude
        && let Some(icon) = claude_app
    {
        claude(&home, entries, &icon)
    }
}
