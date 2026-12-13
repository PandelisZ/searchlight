use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
};

#[derive(Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Aliases(BTreeMap<PathBuf, Vec<String>>);

impl Aliases {
    fn file() -> PathBuf {
        std::env::home_dir()
            .unwrap()
            .join("Library/Application Support/Searchlight/aliases.json")
    }

    fn read(file: &Path) -> io::Result<Self> {
        match fs::read(file) {
            Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e),
        }
    }

    pub fn load() -> Self {
        Self::read(&Self::file()).unwrap_or_default()
    }

    pub fn get(&self, path: &Path) -> &[String] {
        self.0.get(path).map(Vec::as_slice).unwrap_or_default()
    }

    // Keep aliases for system apps discoverable after the app quits.
    pub fn extra_apps(&self, mut extra: Vec<PathBuf>) -> Vec<PathBuf> {
        for path in self.0.keys() {
            if path.is_absolute()
                && path
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("app"))
                && !extra.contains(path)
            {
                extra.push(path.clone());
            }
        }
        extra
    }

    pub fn save(&mut self, path: &Path, input: &str) -> Result<(), String> {
        self.save_to(&Self::file(), path, input)
    }

    fn save_to(&mut self, file: &Path, path: &Path, input: &str) -> Result<(), String> {
        let mut next = Self::read(file)
            .map_err(|_| "Couldn’t read aliases.json. Existing aliases were left untouched.")?;
        let mut names = Vec::<String>::new();
        for alias in input.split(',').map(str::trim).filter(|s| !s.is_empty()) {
            let key = alias.to_lowercase();
            if crate::catalog::split_scope(&key, false).is_some() {
                return Err(format!(
                    "“{alias}” starts with a search filter. Choose a different name."
                ));
            }
            if let Some((owner, _)) = next
                .0
                .iter()
                .find(|(p, aliases)| **p != path && aliases.iter().any(|a| a.to_lowercase() == key))
            {
                return Err(format!(
                    "“{alias}” is already used by {}.",
                    owner.file_stem().unwrap_or_default().to_string_lossy()
                ));
            }
            if !names.iter().any(|s| s.to_lowercase() == key) {
                names.push(alias.to_owned());
            }
        }
        if names.is_empty() {
            next.0.remove(path);
        } else {
            next.0.insert(path.to_owned(), names);
        }
        let write = || -> io::Result<()> {
            fs::create_dir_all(file.parent().unwrap())?;
            let temp = file.with_extension(format!("{}.tmp", std::process::id()));
            fs::write(&temp, serde_json::to_vec_pretty(&next)?)?;
            fs::rename(temp, file)
        };
        write().map_err(
            |_| "Couldn’t save aliases. Check the permissions for Searchlight’s settings folder.",
        )?;
        *self = next;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::{Entry, search_with_aliases};

    #[test]
    fn alias_search_is_scoped_case_insensitive_and_unique() {
        let app = Entry::new("/Applications/Firefox.app".into());
        let thread = app.link(
            "Web design".into(),
            "Codex thread".into(),
            "codex://threads/one".into(),
        );
        let mut aliases = Aliases::default();
        aliases.0.insert(
            app.path.clone(),
            vec!["FF".into(), "Web browser".into(), "Fire".into()],
        );
        let entries = [Entry::new("/Applications/FFmpeg.app".into()), app, thread];
        let search = |q| search_with_aliases(&entries, q, &aliases);
        assert_eq!(search("ff")[0], 1);
        assert_eq!(search("App WEB BROWSER"), [1]);
        assert_eq!(search("browser"), [1]);
        assert_eq!(search("fire"), [1]);
        assert!(search("thread ff").is_empty());
        assert_eq!(search("thread web"), [2]);
        assert!(search("file browser").is_empty());
        assert_eq!(search(""), [0, 1]);
    }

    #[test]
    fn add_edit_clear_and_reload_without_overwriting_another_app() {
        let dir =
            std::env::temp_dir().join(format!("searchlight-alias-test-{}", std::process::id()));
        let file = dir.join("aliases.json");
        let path = Path::new("/System/Applications/Notes.app");
        let other = Path::new("/Applications/Pages.app");
        let mut aliases = Aliases::default();
        aliases
            .save_to(&file, path, " Memo , quick note, memo , ,")
            .unwrap();
        let mut restored = Aliases::read(&file).unwrap();
        assert_eq!(restored.get(path), ["Memo", "quick note"]);
        assert_eq!(restored.extra_apps(vec![]), [path]);
        assert!(restored.save_to(&file, other, "MEMO").is_err());
        assert!(restored.save_to(&file, other, "files report").is_err());
        restored.save_to(&file, other, "Draft").unwrap();
        restored.save_to(&file, path, "ideas").unwrap();
        assert_eq!(restored.get(path), ["ideas"]);
        restored.save_to(&file, path, "").unwrap();
        assert!(Aliases::read(&file).unwrap().get(path).is_empty());
        assert_eq!(Aliases::read(&file).unwrap().get(other), ["Draft"]);
        fs::write(&file, "malformed").unwrap();
        assert!(restored.save_to(&file, path, "new").is_err());
        assert_eq!(fs::read_to_string(file).unwrap(), "malformed");
        fs::remove_dir_all(dir).unwrap();
    }
}
