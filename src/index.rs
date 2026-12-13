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
pub fn start(prefs: Prefs) -> (mpsc::Sender<Prefs>, async_channel::Receiver<Snapshot>) {
    worker(prefs, Duration::from_secs(30), catalog::scan)
}

fn worker(
    mut prefs: Prefs,
    interval: Duration,
    mut scan: impl FnMut(Prefs) -> Vec<Entry> + Send + 'static,
) -> (mpsc::Sender<Prefs>, async_channel::Receiver<Snapshot>) {
    let (request, requests) = mpsc::channel();
    let (publish, updates) = async_channel::bounded(2);
    std::thread::Builder::new()
        .name("searchlight-index".into())
        .spawn(move || {
            let mut previous: Option<Snapshot> = None;
            let mut icons = HashMap::new();
            loop {
                let mut next = scan(prefs.sources());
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
                if previous.is_none() && missing {
                    let first: Snapshot = next.clone().into();
                    if publish.send_blocking(first.clone()).is_err() {
                        return;
                    }
                    previous = Some(first);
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
                if previous.as_deref().is_none_or(|old| !same(old, &next)) {
                    let snapshot: Snapshot = next.into();
                    if publish.send_blocking(snapshot.clone()).is_err() {
                        return;
                    }
                    previous = Some(snapshot);
                }
                match requests.recv_timeout(interval) {
                    Ok(new) => prefs = requests.try_iter().last().unwrap_or(new),
                    Err(mpsc::RecvTimeoutError::Timeout) => (),
                    Err(mpsc::RecvTimeoutError::Disconnected) => return,
                }
            }
        })
        .expect("start index worker");
    (request, updates)
}

fn same(old: &[Entry], new: &[Entry]) -> bool {
    old.len() == new.len()
        && old.iter().zip(new).all(|(a, b)| {
            a.path == b.path
                && a.modified == b.modified
                && a.url == b.url
                && a.name == b.name
                && a.detail == b.detail
                && a.icon.is_some() == b.icon.is_some()
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn refreshes_while_idle_and_skips_unchanged_results() {
        let (tx, rx) = mpsc::channel();
        let (refresh, updates) =
            worker(Prefs::default(), Duration::from_millis(20), move |prefs| {
                let _ = tx.send(prefs.codex);
                Vec::new()
            });
        assert!(updates.recv_blocking().unwrap().is_empty());
        let wait = || rx.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(wait());
        assert!(wait());
        refresh
            .send(Prefs {
                codex: false,
                ..Prefs::default()
            })
            .unwrap();
        assert!((0..20).any(|_| !wait()));
        assert!(updates.is_empty());
    }
}
