use crate::{
    Prefs,
    catalog::{self, Entry},
};
use std::{
    collections::HashMap,
    sync::{Arc, mpsc},
    time::Duration,
};

pub type Snapshot = Arc<[Entry]>;
pub struct Update {
    pub entries: Snapshot,
    pub complete: bool,
}

#[derive(Default)]
pub struct Request {
    pub prefs: Prefs,
    pub extra: Vec<std::path::PathBuf>,
}

pub fn start(
    request: Request,
    contents: crate::content::Requests,
) -> (mpsc::Sender<Request>, async_channel::Receiver<Update>) {
    worker(request, contents, Duration::from_secs(30), |r| {
        catalog::scan(r.prefs, &r.extra)
    })
}

fn worker(
    mut current: Request,
    contents: crate::content::Requests,
    interval: Duration,
    mut scan: impl FnMut(&Request) -> Vec<Entry> + Send + 'static,
) -> (mpsc::Sender<Request>, async_channel::Receiver<Update>) {
    let (request, requests) = mpsc::channel();
    let (publish, updates) = async_channel::bounded(2);
    std::thread::Builder::new()
        .name("searchlight-index".into())
        .spawn(move || {
            let mut previous: Option<Snapshot> = None;
            let mut icons = HashMap::new();
            let mut files = crate::projects::files::Index::default();
            loop {
                let mut next = scan(&current);
                let mut fresh = HashMap::new();
                for entry in next.iter_mut().filter(|e| e.url.is_none()) {
                    let key = (entry.path.clone(), entry.modified);
                    entry.icon = icons.remove(&key);
                    if let Some(icon) = &entry.icon {
                        fresh.insert(key, icon.clone());
                    }
                }
                icons = fresh;
                for e in next.iter_mut().filter(|e| e.url.is_some()) {
                    e.icon = icons.get(&(e.path.clone(), e.modified)).cloned();
                }
                // Make the first catalog searchable before extracting uncached icons.
                let missing = next.iter().any(|e| e.url.is_none() && e.icon.is_none());
                if previous.is_none()
                    && missing
                    && publish
                        .send_blocking(Update {
                            entries: next.clone().into(),
                            complete: false,
                        })
                        .is_err()
                {
                    return;
                }
                if missing {
                    for e in &mut next {
                        let key = (e.path.clone(), e.modified);
                        if e.url.is_none()
                            && e.icon.is_none()
                            && let Some(icon) = e.load_icon()
                        {
                            icons.insert(key.clone(), icon);
                        }
                        e.icon = icons.get(&key).cloned();
                    }
                }
                // Deliver apps with icons before scanning local file history.
                if previous.is_none()
                    && current.prefs.files
                    && current.prefs.agents
                    && next.iter().any(|e| e.icon.is_some())
                    && publish
                        .send_blocking(Update {
                            entries: next.clone().into(),
                            complete: false,
                        })
                        .is_err()
                {
                    return;
                }
                if let Some(home) = std::env::home_dir() {
                    files.append(&home, &mut next, current.prefs);
                }
                if previous.as_deref().is_none_or(|old| !same(old, &next)) {
                    let snapshot: Snapshot = next.into();
                    if publish
                        .send_blocking(Update {
                            entries: snapshot.clone(),
                            complete: true,
                        })
                        .is_err()
                    {
                        return;
                    }
                    previous = Some(snapshot);
                }
                // Content changes independently of session metadata. The slower
                // reader always takes the newest catalog, even on a cache hit.
                let _ = contents
                    .force_send(previous.clone().filter(|_| current.prefs.search_contents()));
                match requests.recv_timeout(interval) {
                    Ok(new) => current = requests.try_iter().last().unwrap_or(new),
                    Err(mpsc::RecvTimeoutError::Timeout) => (),
                    Err(mpsc::RecvTimeoutError::Disconnected) => return,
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
    #[test]
    fn refreshes_while_idle_and_skips_unchanged_results() {
        let (tx, rx) = mpsc::channel();
        let (refresh, updates) = worker(
            Request::default(),
            async_channel::bounded(1).0,
            Duration::from_millis(20),
            move |req| {
                let _ = tx.send(req.prefs.codex);
                Vec::new()
            },
        );
        assert!(updates.recv_blocking().unwrap().entries.is_empty());
        let wait = || rx.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(wait());
        assert!(wait());
        refresh
            .send(Request {
                prefs: Prefs {
                    codex: false,
                    ..Prefs::default()
                },
                ..Request::default()
            })
            .unwrap();
        assert!((0..20).any(|_| !wait()));
        assert!(updates.is_empty());
    }
}
