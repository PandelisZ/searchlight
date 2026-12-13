use crate::{
    Prefs,
    catalog::{self, Entry},
};
use notify::{RecursiveMode, Watcher};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, Weak, mpsc},
    time::{Duration, Instant},
};

pub type Snapshot = Arc<[Entry]>;
pub struct Update {
    pub entries: Snapshot,
    pub complete: bool,
}

#[derive(Default)]
pub struct Request {
    pub prefs: Prefs,
    pub extra: Vec<PathBuf>,
}

enum Event {
    Refresh(Request),
    Apps,
    History(u64, Vec<Entry>),
}

pub struct Requests(Arc<mpsc::Sender<Event>>);

impl Requests {
    pub fn send(&self, request: Request) -> Result<(), ()> {
        self.0.send(Event::Refresh(request)).map_err(|_| ())
    }

    pub fn check_apps(&self) {
        let _ = self.0.send(Event::Apps);
    }
}

pub fn start(
    request: Request,
    contents: crate::content::Requests,
) -> (Requests, async_channel::Receiver<Update>) {
    worker(
        request,
        contents,
        Duration::from_secs(30),
        catalog::app_roots(),
    )
}

fn watch(roots: &[PathBuf], tx: Weak<mpsc::Sender<Event>>) -> Option<notify::RecommendedWatcher> {
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        // Ignore writes inside bundles (installers may unpack thousands of files).
        if let Ok(e) = event
            && !e.need_rescan()
            && !e.paths.is_empty()
            && e.paths.iter().all(|path| {
                path.ancestors().skip(1).any(|p| {
                    p.extension()
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("app"))
                })
            })
        {
            return;
        }
        if let Some(tx) = tx.upgrade() {
            let _ = tx.send(Event::Apps);
        }
    })
    .ok()?;
    for root in roots {
        // Opening the launcher and the periodic scan also cover missing roots.
        let _ = watcher.watch(root, RecursiveMode::Recursive);
    }
    Some(watcher)
}

// Keep long history reads off the app worker. Only the latest requested
// generation can replace history, and it never replaces the apps themselves.
fn history_worker(
    tx: Weak<mpsc::Sender<Event>>,
) -> async_channel::Sender<(u64, Prefs, Vec<Entry>)> {
    let (run, jobs) = async_channel::bounded::<(u64, Prefs, Vec<Entry>)>(1);
    std::thread::Builder::new()
        .name("searchlight-history".into())
        .spawn(move || {
            let mut files = crate::projects::files::Index::default();
            while let Ok((generation, prefs, mut entries)) = jobs.recv_blocking() {
                let count = entries.len();
                crate::projects::append(&mut entries, prefs.sources());
                if let Some(home) = std::env::home_dir() {
                    files.append(&home, &mut entries, prefs);
                }
                entries.drain(..count);
                let Some(tx) = tx.upgrade() else { break };
                if tx.send(Event::History(generation, entries)).is_err() {
                    break;
                }
            }
        })
        .expect("start history worker");
    run
}

fn is_host(entry: &Entry) -> bool {
    matches!(entry.name.as_str(), "Claude" | "ChatGPT" | "Codex")
}

fn hosts(apps: &[Entry]) -> impl Iterator<Item = (&PathBuf, Option<std::time::SystemTime>)> {
    apps.iter()
        .filter(|e| is_host(e))
        .map(|e| (&e.path, e.modified))
}

fn worker(
    mut current: Request,
    contents: crate::content::Requests,
    interval: Duration,
    roots: Vec<PathBuf>,
) -> (Requests, async_channel::Receiver<Update>) {
    let (tx, requests) = mpsc::channel();
    let request = Requests(Arc::new(tx));
    let weak = Arc::downgrade(&request.0);
    let (publish, updates) = async_channel::bounded(2);
    std::thread::Builder::new()
        .name("searchlight-index".into())
        .spawn(move || {
            let _watcher = watch(&roots, weak.clone());
            let history = history_worker(weak);
            let mut generation = 0;
            let mut waiting = false;
            let mut loading = true;
            let mut previous: Option<Snapshot> = None;
            let mut deadline = Instant::now();
            let mut icons = HashMap::new();
            loop {
                let timeout = deadline.saturating_duration_since(Instant::now());
                let event = match requests.recv_timeout(timeout) {
                    Ok(event) => event,
                    Err(mpsc::RecvTimeoutError::Timeout) => Event::Apps,
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                };
                let due = Instant::now() >= deadline;
                if due {
                    deadline = Instant::now() + interval;
                }
                let mut full = due && !waiting;
                let mut check = due;
                let mut result = None;
                // Drain bursts, but keep the timer independent of app-only requests.
                for event in std::iter::once(event).chain(requests.try_iter()) {
                    match event {
                        Event::Refresh(new) => {
                            current = new;
                            full = true;
                            check = true;
                        }
                        Event::Apps => check = true,
                        Event::History(id, rows) if id == generation => result = Some(rows),
                        Event::History(..) => (),
                    }
                }

                let old = previous.as_deref().unwrap_or_default();
                let (apps, links) = old.split_at(old.partition_point(|e| e.url.is_none()));
                let mut next = if check {
                    catalog::applications(&roots, &current.extra)
                } else {
                    apps.to_vec()
                };
                if check {
                    for e in &mut next {
                        e.icon = icons.get(&(e.path.clone(), e.modified)).cloned();
                    }
                    let changed = previous.is_none() || !same(apps, &next);
                    if !changed && !full && result.is_none() {
                        continue;
                    }
                    full |= !hosts(apps).eq(hosts(&next));
                    if changed && next.iter().any(|e| e.icon.is_none()) {
                        let entries = next.iter().chain(links).cloned().collect();
                        if publish
                            .send_blocking(Update {
                                entries,
                                complete: !loading,
                            })
                            .is_err()
                        {
                            break;
                        }
                    }
                    icons.clear();
                    for e in &mut next {
                        if e.icon.is_none() {
                            e.icon = e.load_icon();
                        }
                        if let Some(icon) = &e.icon {
                            icons.insert((e.path.clone(), e.modified), icon.clone());
                        }
                    }
                }
                if full {
                    deadline = Instant::now() + interval;
                    generation += 1;
                    waiting = true;
                    let providers = next.iter().filter(|e| is_host(e)).cloned().collect();
                    let _ = history.force_send((generation, current.prefs, providers));
                    result = None;
                }
                let finished = result.is_some();
                if finished {
                    waiting = false;
                }
                if let Some(rows) = result {
                    next.extend(rows);
                } else if current.prefs.agents {
                    if previous.is_some() && same(apps, &next) {
                        if full && !current.prefs.search_contents() {
                            let _ = contents.force_send(None);
                        }
                        continue;
                    }
                    next.extend_from_slice(links);
                }
                let changed = previous.is_none() || !same(old, &next);

                if changed {
                    previous = Some(next.into());
                }
                let complete =
                    !loading || finished || !current.prefs.agents || !current.prefs.files;
                if changed || loading && complete {
                    loading = !complete;
                    if publish
                        .send_blocking(Update {
                            entries: previous.clone().unwrap(),
                            complete,
                        })
                        .is_err()
                    {
                        break;
                    }
                }
                if finished || full && !current.prefs.search_contents() {
                    let _ = contents
                        .force_send(previous.clone().filter(|_| current.prefs.search_contents()));
                }
            }
        })
        .expect("start index worker");
    (request, updates)
}

pub fn same(old: &[Entry], new: &[Entry]) -> bool {
    old.len() == new.len()
        && old.iter().zip(new).all(|(a, b)| {
            a.path == b.path
                && a.modified == b.modified
                && a.url == b.url
                && a.name == b.name
                && a.detail == b.detail
                && a.resource == b.resource
                && a.icon.is_some() == b.icon.is_some()
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    fn apps_only() -> Request {
        Request {
            prefs: Prefs {
                agents: false,
                ..Prefs::default()
            },
            ..Request::default()
        }
    }

    fn wait_for(
        updates: &async_channel::Receiver<Update>,
        matches: impl Fn(&[Entry]) -> bool,
    ) -> Snapshot {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(4) {
            if let Ok(update) = updates.try_recv()
                && matches(&update.entries)
            {
                return update.entries;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("index did not update");
    }

    #[test]
    fn detects_installs_renames_and_removals_without_agent_search() {
        let root = std::env::temp_dir().join(format!("searchlight-watch-{}", std::process::id()));
        fs::create_dir_all(root.join("Tools/Agent Relay.app")).unwrap();
        fs::create_dir_all(root.join("Antigravity.app")).unwrap();
        let (_requests, updates) = worker(
            apps_only(),
            async_channel::bounded(1).0,
            Duration::from_secs(60),
            vec![root.clone()],
        );
        let old = wait_for(&updates, |rows| rows.len() == 2);
        assert_eq!(catalog::search(&old, "ray").len(), 2);
        let ray = root.join("Tools/Raycast.app");
        let start = Instant::now();
        fs::create_dir(&ray).unwrap();
        let new = wait_for(&updates, |rows| rows.len() == 3);
        println!("Install to searchable {:?}", start.elapsed());
        assert_eq!(new[catalog::search(&new, "ray")[0]].path, ray);
        fs::rename(&ray, root.join("Renamed.app")).unwrap();
        wait_for(&updates, |rows| rows.iter().any(|e| e.name == "Renamed"));
        fs::remove_dir(root.join("Renamed.app")).unwrap();
        wait_for(&updates, |rows| rows.len() == 2);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn checks_on_open_and_skips_unchanged_results() {
        let root = std::env::temp_dir().join(format!("searchlight-open-{}", std::process::id()));
        let (requests, updates) = worker(
            apps_only(),
            async_channel::bounded(1).0,
            Duration::from_secs(60),
            vec![root.clone()],
        );
        assert!(updates.recv_blocking().unwrap().entries.is_empty());
        fs::create_dir_all(root.join("New.app")).unwrap();
        requests.check_apps();
        wait_for(&updates, |rows| rows.len() == 1 && rows[0].icon.is_some());
        requests.check_apps();
        requests
            .send(Request {
                extra: vec![root.join("New.app")],
                ..apps_only()
            })
            .unwrap();
        fs::remove_dir_all(root).unwrap();
        requests.check_apps();
        assert!(wait_for(&updates, |_| true).is_empty());
    }

    #[test]
    fn refreshes_while_idle_and_skips_unchanged_results() {
        let (tx, rx) = async_channel::bounded(1);
        let (_request, updates) = worker(apps_only(), tx, Duration::from_millis(30), vec![]);
        assert!(updates.recv_blocking().unwrap().entries.is_empty());
        for _ in 0..3 {
            let start = Instant::now();
            while rx.try_recv().is_err() {
                assert!(start.elapsed() < Duration::from_secs(3));
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        assert!(updates.is_empty());
    }
}
