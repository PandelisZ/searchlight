// Read only turn lifecycle fields and session routing metadata. A recent edit
// alone doesn't mean a thread is still doing work.
use super::*;
use std::collections::HashMap;

type Threads = Vec<(i64, Entry)>;

fn codex_turns(history: &Connection, now: i64) -> rusqlite::Result<HashMap<String, i64>> {
    // An interrupted client can leave a stale inProgress row. Check both the
    // newest turn and the time of the last item, including long-running turns.
    let mut stmt = history.prepare(
        "SELECT t.thread_id, max(t.started_at * 1000, coalesce((
            SELECT created_at_ms FROM thread_items i
            WHERE i.thread_id=t.thread_id AND i.turn_id=t.turn_id
            ORDER BY i.rollout_ordinal DESC LIMIT 1), 0))
         FROM thread_turns t
         WHERE t.status='inProgress' AND t.completed_at IS NULL
           AND NOT EXISTS (SELECT 1 FROM thread_turns newer
               WHERE newer.thread_id=t.thread_id AND newer.rollout_ordinal>t.rollout_ordinal)",
    )?;
    let mut active = HashMap::new();
    for row in stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))? {
        let (id, stamp) = row?;
        if now.saturating_sub(stamp) <= 2 * 60 * 60 * 1000 {
            active.insert(format!("codex://threads/{}", encode(&id)), stamp);
        }
    }
    Ok(active)
}

fn codex_live(home: &Path, icon: &Entry, now: i64, output: &mut Threads) -> rusqlite::Result<()> {
    let history = database(&home.join(".codex"), "thread_history_")?;
    let mut active = codex_turns(&history, now)?;
    if active.is_empty() {
        return Ok(());
    }
    // Reuse the normal archive/subagent filtering, including threads created
    // since the last background catalog refresh.
    let mut entries = Vec::new();
    codex(home, &mut entries, icon)?;
    for entry in entries {
        if let Some(stamp) = entry.url.as_ref().and_then(|url| active.remove(url)) {
            output.push((stamp, entry));
        }
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Probe {
    session_id: String,
    status: String,
    pid: i32,
    updated_at: i64,
    parked_job_id: Option<String>,
}

fn busy(status: &str) -> bool {
    matches!(
        status,
        "busy" | "running" | "shell" | "working" | "in_progress"
    )
}

fn claude_live(home: &Path, icon: &Entry, now: i64, output: &mut Threads) {
    let mut probes = HashMap::new();
    for file in children(&home.join(".claude/sessions")) {
        if file.extension().is_none_or(|s| s != "json") {
            continue;
        }
        let Some(probe) = fs::read(file)
            .ok()
            .and_then(|data| serde_json::from_slice::<Probe>(&data).ok())
        else {
            continue;
        };
        // Signal 0 only checks whether this local session process still exists.
        if probe.pid > 0 && unsafe { libc::kill(probe.pid, 0) } == 0 {
            probes.insert(probe.session_id.clone(), probe);
        }
    }
    let mut seen = BTreeSet::new();
    sessions(home, |s| {
        if s.is_archived == Some(true) || s.interrupted_by_quit_at.is_some() {
            return;
        }
        let Some(id) = s.session_id.as_deref() else {
            return;
        };
        let Some(key) = id.strip_prefix("local_") else {
            return;
        };
        if !(1..=64).contains(&key.len())
            || !key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        {
            return;
        }
        let probe = s
            .cli_session_id
            .as_ref()
            .and_then(|id| probes.get(id))
            .or_else(|| probes.get(id));
        let stamp = if let Some(p) = probe {
            if !busy(&p.status) || p.parked_job_id.is_some() {
                return;
            }
            p.updated_at
        } else {
            if !s
                .is_running
                .unwrap_or_else(|| s.status.as_deref().is_some_and(busy))
            {
                return;
            }
            let Some(stamp) = s.last_activity_at else {
                return;
            };
            if now.saturating_sub(stamp) > 2 * 60 * 60 * 1000 {
                return;
            }
            stamp
        };
        if !seen.insert(id.to_owned()) {
            return;
        }
        let folder = s
            .origin
            .as_ref()
            .or(s.cwd.as_ref())
            .map(|p| folder_name(p))
            .unwrap_or_default();
        let detail = if folder.is_empty() {
            "Claude thread".to_owned()
        } else {
            format!("Claude thread · {folder}")
        };
        let name = s
            .title
            .as_deref()
            .and_then(|t| t.lines().next())
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .unwrap_or("Untitled thread");
        output.push((
            stamp,
            icon.link(
                name.chars().take(160).collect(),
                detail,
                format!("claude://code/continue?session={id}"),
            ),
        ));
    });
}

pub fn scan(apps: &[Entry], prefs: crate::Prefs) -> Vec<Entry> {
    let prefs = prefs.sources();
    let Some(home) = std::env::home_dir() else {
        return vec![];
    };
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64;
    let app = |name: &str| apps.iter().find(|e| e.url.is_none() && e.name == name);
    let mut threads = Threads::new();
    if prefs.codex
        && let Some(icon) = app("Codex").or_else(|| app("ChatGPT"))
    {
        let _ = codex_live(&home, icon, now, &mut threads);
    }
    if prefs.claude
        && let Some(icon) = app("Claude")
    {
        claude_live(&home, icon, now, &mut threads);
    }
    threads.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.url.cmp(&b.1.url)));
    threads.into_iter().map(|(_, entry)| entry).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codex_requires_latest_unfinished_turn_with_recent_activity() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch("
            CREATE TABLE thread_turns(thread_id TEXT,turn_id TEXT,rollout_ordinal INTEGER,status TEXT,started_at INTEGER,completed_at INTEGER);
            CREATE TABLE thread_items(thread_id TEXT,turn_id TEXT,rollout_ordinal INTEGER,created_at_ms INTEGER);
            INSERT INTO thread_turns VALUES
              ('busy','a',1,'inProgress',9900,NULL),
              ('long','b',1,'inProgress',1,NULL),
              ('stale','c',1,'inProgress',1,NULL),
              ('stop','d',1,'interrupted',9901,NULL),
              ('done','e',1,'inProgress',9902,9903),
              ('old','f',1,'inProgress',9901,NULL),
              ('old','g',2,'completed',9902,9903);
            INSERT INTO thread_items VALUES ('long','b',2,9999000);
        ").unwrap();
        let live = codex_turns(&db, 10_000_000).unwrap();
        assert_eq!(live.len(), 2);
        assert_eq!(live["codex://threads/busy"], 9_900_000);
        assert_eq!(live["codex://threads/long"], 9_999_000);
        db.execute_batch("UPDATE thread_turns SET status='completed'")
            .unwrap();
        assert!(codex_turns(&db, 10_000_000).unwrap().is_empty());
    }

    #[test]
    fn claude_maps_busy_cli_id_to_desktop_link_and_removes_idle_sessions() {
        let home =
            std::env::temp_dir().join(format!("searchlight-claude-test-{}", std::process::id()));
        let desktop =
            home.join("Library/Application Support/Claude/claude-code-sessions/org/account");
        let probes = home.join(".claude/sessions");
        fs::create_dir_all(&desktop).unwrap();
        fs::create_dir_all(&probes).unwrap();
        let host = Entry::new("Claude.app".into());
        for (id, archived) in [
            ("local_abc-123", false),
            ("local_old", true),
            ("local_bad&query", false),
        ] {
            let meta = serde_json::json!({"sessionId":id,"cliSessionId":"cli-123","isArchived":archived,"title":"Map controls","cwd":"/demo/Atlas"});
            fs::write(desktop.join(format!("{id}.json")), meta.to_string()).unwrap();
        }
        for (status, expected) in [("busy", 1), ("idle", 0), ("waiting", 0)] {
            let probe = serde_json::json!({"sessionId":"cli-123","status":status,"pid":std::process::id(),"updatedAt":1000});
            fs::write(probes.join("live.json"), probe.to_string()).unwrap();
            let mut rows = vec![];
            claude_live(&home, &host, 1000, &mut rows);
            assert_eq!(rows.len(), expected);
            if expected == 1 {
                let entry = &rows[0].1;
                assert_eq!(entry.detail, "Claude thread · Atlas");
                assert_eq!(
                    entry.url.as_deref(),
                    Some("claude://code/continue?session=local_abc-123")
                );
            }
        }
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn disabled_agent_search_returns_no_sessions() {
        let hosts = ["Codex.app", "Claude.app"].map(|name| Entry::new(name.into()));
        let prefs = crate::Prefs {
            agents: false,
            ..Default::default()
        };
        assert!(scan(&hosts, prefs).is_empty());
    }

    #[test]
    #[ignore = "Measures live local thread lookup without printing session data"]
    fn local_running_threads() {
        let hosts = ["ChatGPT.app", "Claude.app"].map(|name| Entry::new(name.into()));
        let start = std::time::Instant::now();
        let rows = scan(&hosts, crate::Prefs::default());
        println!("Live threads {} in {:?}", rows.len(), start.elapsed());
        for entry in rows {
            let url = entry.url.unwrap();
            assert!(
                url.starts_with("codex://threads/")
                    || url.starts_with("claude://code/continue?session=local_")
            );
        }
    }
}
