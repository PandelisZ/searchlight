// A memory-only inverted index. The worker owns per-file token caches, while
// queries share immutable snapshots. No file I/O occurs in the keystroke path.
mod extract;

use crate::{
    Prefs,
    catalog::{self, Entry},
    index::Snapshot,
};
use fst::{Automaton, IntoStreamer, Map, Streamer, automaton::Str};
use levenshtein_automata::{Distance, LevenshteinAutomatonBuilder};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, Weak},
};

const MAX_FILES: usize = 4096;
const MAX_TERMS: usize = 1_500_000;
const MAX_WORD: usize = 64;

pub type Requests = async_channel::Sender<Option<Snapshot>>;
pub type Results = async_channel::Receiver<Arc<Index>>;

pub fn start() -> (Requests, Results) {
    let (tx, rx) = async_channel::bounded::<Option<Snapshot>>(1);
    let (publish, results) = async_channel::bounded(1);
    std::thread::Builder::new()
        .name("searchlight-contents".into())
        .spawn(move || {
            let Some(home) = std::env::home_dir() else {
                return;
            };
            let mut cache = Cache::default();
            let mut current = None;
            while let Ok(request) = rx.recv_blocking() {
                let Some(entries) = request else {
                    cache = Cache::default();
                    current = None;
                    continue;
                };
                if cache.refresh(&home, &entries, || !rx.is_empty()) {
                    current = None;
                }
                if rx.is_empty() {
                    let index = current.get_or_insert_with(|| Arc::new(Index::build(&cache)));
                    if publish.force_send(index.clone()).is_err() {
                        break;
                    }
                }
            }
        })
        .expect("start content indexer");
    (tx, results)
}

struct Document {
    stamp: extract::Stamp,
    words: String,
    count: usize,
}

#[derive(Default)]
struct Cache(HashMap<PathBuf, Document>);

impl Cache {
    fn refresh(&mut self, home: &Path, entries: &[Entry], cancelled: impl Fn() -> bool) -> bool {
        let mut next = HashMap::new();
        let mut changed = false;
        let mut count = 0;
        for entry in entries {
            if cancelled() || next.len() >= MAX_FILES || count >= MAX_TERMS {
                break;
            }
            let Some(path) = entry.resource.as_ref().and_then(|r| r.content_path()) else {
                continue;
            };
            if next.contains_key(path) {
                continue;
            }
            let Some(stamp) = extract::inspect(home, path) else {
                continue;
            };
            let doc = if let Some(doc) = self.0.remove(path).filter(|d| d.stamp == stamp) {
                doc
            } else {
                let Some(text) = extract::read(path, stamp) else {
                    continue;
                };
                let (words, count) = tokenize(&text);
                changed = true;
                Document {
                    stamp,
                    words,
                    count,
                }
            };
            count += doc.count;
            next.insert(path.clone(), doc);
        }
        changed |= !self.0.is_empty();
        self.0 = next;
        changed
    }
}

fn tokenize(text: &str) -> (String, usize) {
    let mut words = HashSet::new();
    for word in text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
    {
        if words.len() >= 32_768 {
            break;
        }
        if word.len() > MAX_WORD {
            continue;
        }
        words.insert(word.to_lowercase());
        // Keep the full identifier as well as its camelCase components.
        let mut start = 0;
        let mut lower = false;
        for (i, c) in word.char_indices() {
            if lower && c.is_uppercase() {
                words.insert(word[start..i].to_lowercase());
                start = i;
            }
            lower = c.is_lowercase();
        }
        if start > 0 {
            words.insert(word[start..].to_lowercase());
        }
    }
    let count = words.len();
    (words.into_iter().collect::<Vec<_>>().join(" "), count)
}

type Rows = Arc<[(usize, usize)]>;

pub struct Index {
    // An immutable catalog can reorder rows without changing any file.
    // Resolve each path once per snapshot, off the UI thread.
    rows: Mutex<Option<(Weak<[Entry]>, Rows)>>,
    docs: HashMap<PathBuf, usize>,
    terms: Map<Vec<u8>>,
    postings: Vec<u32>,
    fuzzy: [LevenshteinAutomatonBuilder; 2],
}

impl Index {
    fn build(cache: &Cache) -> Self {
        let mut docs = HashMap::new();
        let mut terms = BTreeMap::<&str, Vec<u32>>::new();
        for (path, doc) in &cache.0 {
            if doc.words.is_empty() {
                continue;
            }
            let id = docs.len();
            docs.insert(path.clone(), id);
            for token in doc.words.split_ascii_whitespace() {
                terms.entry(token).or_default().push(id as u32);
            }
        }
        // Each FST value packs the offset and length of a slice of document IDs.
        let mut postings = Vec::new();
        let terms = Map::from_iter(terms.into_iter().map(|(token, ids)| {
            let slice = (postings.len() as u64) << 32 | ids.len() as u64;
            postings.extend(ids);
            (token, slice)
        }))
        .expect("sorted unique terms");
        Self {
            rows: Mutex::new(None),
            docs,
            terms,
            postings,
            fuzzy: [1, 2].map(|d| LevenshteinAutomatonBuilder::new(d, true)),
        }
    }

    pub fn len(&self) -> usize {
        self.docs.len()
    }

    fn rows(&self, entries: &Snapshot) -> Rows {
        let mut cached = self.rows.lock().unwrap();
        let key = Arc::downgrade(entries);
        if let Some((last, rows)) = cached.as_ref()
            && last.ptr_eq(&key)
        {
            return rows.clone();
        }
        let rows: Rows = entries
            .iter()
            .enumerate()
            .filter_map(|(i, entry)| {
                let path = entry.resource.as_ref()?.content_path()?;
                Some((i, *self.docs.get(path)?))
            })
            .collect();
        *cached = Some((key, rows.clone()));
        rows
    }

    fn lookup(&self, word: &str) -> Vec<u8> {
        let mut costs = vec![u8::MAX; self.docs.len()];
        let mut record = |slice: u64, cost: u8| {
            let start = (slice >> 32) as usize;
            for &id in &self.postings[start..start + slice as u32 as usize] {
                let best = &mut costs[id as usize];
                *best = (*best).min(cost);
            }
        };
        let n = word.chars().count();
        if n <= 2 {
            if let Some(slice) = self.terms.get(word) {
                record(slice, 0);
            }
        } else if n < 5 {
            let mut stream = self
                .terms
                .search(Str::new(word).starts_with())
                .into_stream();
            while let Some((key, slice)) = stream.next() {
                record(slice, u8::from(key != word.as_bytes()));
            }
        } else {
            let dfa = self.fuzzy[usize::from(n >= 9)].build_prefix_dfa(word);
            let mut stream = self.terms.search_with_state(&dfa).into_stream();
            while let Some((key, slice, state)) = stream.next() {
                if let Distance::Exact(d) = dfa.distance(state) {
                    record(slice, 2 * d + u8::from(key.len() != word.len()));
                }
            }
        }
        costs
    }

    pub fn search(
        &self,
        entries: &Snapshot,
        query: &str,
        thread: Option<&str>,
        files_only: bool,
        prefs: Prefs,
    ) -> Vec<usize> {
        let q = query.trim().to_lowercase();
        let (scope, term) = catalog::split_scope(&q, files_only).unwrap_or(("", &q));
        if !prefs.search_contents() || matches!(scope, "app" | "project" | "thread") {
            return vec![];
        }
        let words: Vec<_> = term
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .take(9)
            .collect();
        if words.is_empty()
            || words.len() > 8
            || words.iter().any(|w| w.len() > MAX_WORD)
            || (scope.is_empty() && !files_only && term.chars().count() < 3)
        {
            return vec![];
        }
        let costs: Vec<_> = words.iter().map(|w| self.lookup(w)).collect();
        let mut hits = Vec::new();
        for &(i, id) in self.rows(entries).iter() {
            let e = &entries[i];
            let Some(r) = &e.resource else { continue };
            if !e.matches_resource(r, scope, thread) || !prefs.includes(e) {
                continue;
            }
            if words.len() == 1 && costs[0][id] == u8::MAX {
                continue;
            }
            let mut score = 0_u16;
            let mut body = false;
            for (word, cost) in words.iter().zip(&costs) {
                if cost[id] == u8::MAX {
                    if scope != "content" && e.matches_metadata(r, word) {
                        continue;
                    }
                    body = false;
                    break;
                }
                body = true;
                score += u16::from(cost[id]);
            }
            // A filename or project hit is already in the synchronous list.
            if body
                && (scope == "content"
                    || !term.split_whitespace().all(|w| e.matches_metadata(r, w)))
            {
                hits.push((score, i));
            }
        }
        hits.sort_unstable();
        hits.into_iter().map(|(_, i)| i).collect()
    }
}

#[cfg(test)]
mod tests;
