// Session paths can originate in generated messages. Never traverse the disk or
// fetch a URL. Only open eligible regular files, without following symlinks.
use objc2::{AnyThread, rc::autoreleasepool};
use objc2_foundation::NSData;
use objc2_pdf_kit::PDFDocument;
use quick_xml::{Reader, events::Event};
use std::{
    fs::{self, Metadata, OpenOptions},
    io::{Cursor, Read},
    os::{
        macos::fs::MetadataExt as _,
        unix::fs::{MetadataExt, OpenOptionsExt},
    },
    path::{Component, Path},
};
use zip::ZipArchive;

const MAX_TEXT: usize = 2 * 1024 * 1024;
const MAX_DOCUMENT: usize = 12 * 1024 * 1024;
const SF_DATALESS: u32 = 0x40000000; // macOS sys/stat.h, cloud placeholders

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Stamp {
    dev: u64,
    inode: u64,
    size: u64,
    modified: (i64, i64),
    changed: (i64, i64),
}

fn stamp(meta: Metadata) -> Option<Stamp> {
    (meta.is_file() && meta.st_flags() & SF_DATALESS == 0 && meta.nlink() == 1).then(|| Stamp {
        dev: meta.dev(),
        inode: meta.ino(),
        size: meta.len(),
        modified: (meta.mtime(), meta.mtime_nsec()),
        changed: (meta.ctime(), meta.ctime_nsec()),
    })
}

pub(super) fn inspect(home: &Path, path: &Path) -> Option<Stamp> {
    let relative = path.strip_prefix(home).ok()?;
    for part in relative.components() {
        let Component::Normal(name) = part else {
            return None;
        };
        let name = name.to_str()?.to_ascii_lowercase();
        if name.starts_with('.')
            || matches!(
                name.as_str(),
                "library" | "node_modules" | "vendor" | "target"
            )
            || name.contains("credentials")
            || name.contains("secrets")
            || name.contains("password")
            || matches!(
                name.as_str(),
                "id_rsa" | "id_ed25519" | "id_ecdsa" | "id_dsa"
            )
        {
            return None;
        }
    }
    let ext = path
        .extension()
        .and_then(|x| x.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let limit = match ext.as_str() {
        "pdf" | "docx" | "pptx" | "xlsx" => MAX_DOCUMENT,
        "" | "txt" | "md" | "mdx" | "markdown" | "rst" | "tex" | "csv" | "tsv" | "json"
        | "jsonl" | "yaml" | "yml" | "toml" | "xml" | "html" | "htm" | "css" | "scss" | "js"
        | "ts" | "mjs" | "cjs" | "tsx" | "jsx" | "vue" | "svelte" | "py" | "rs" | "go"
        | "swift" | "m" | "mm" | "java" | "kt" | "cpp" | "c" | "h" | "hpp" | "cs" | "rb"
        | "php" | "sh" | "zsh" | "bash" | "lua" | "sql" | "dart" | "r" | "scala" | "ex" | "exs"
        | "zig" | "graphql" | "ipynb" => MAX_TEXT,
        _ => return None,
    };
    let id = stamp(fs::symlink_metadata(path).ok()?)?;
    (id.size > 0 && id.size <= limit as u64).then_some(id)
}

pub(super) fn read(path: &Path, id: Stamp) -> Option<String> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW_ANY | libc::O_NONBLOCK)
        .open(path)
        .ok()?;
    if stamp(file.metadata().ok()?)? != id {
        return None;
    }
    let mut bytes = Vec::with_capacity(id.size as usize);
    (&file).take(id.size + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 != id.size || stamp(file.metadata().ok()?)? != id {
        return None;
    }
    match path
        .extension()
        .unwrap_or_default()
        .to_ascii_lowercase()
        .to_str()?
    {
        "pdf" => pdf(bytes),
        "docx" | "pptx" | "xlsx" => office(bytes),
        _ if !bytes.contains(&0) => String::from_utf8(bytes).ok(),
        _ => None,
    }
}

fn pdf(bytes: Vec<u8>) -> Option<String> {
    if !bytes.starts_with(b"%PDF-") {
        return None;
    }
    // SAFETY: PDFKit owns the copied data. The document stays on this single
    // worker, only existing pages are queried, and no views or actions are used.
    autoreleasepool(|_| unsafe {
        let doc = PDFDocument::initWithData(PDFDocument::alloc(), &NSData::from_vec(bytes))?;
        if doc.isLocked() {
            return None;
        }
        let mut text = String::new();
        for i in 0..doc.pageCount().min(120) {
            if let Some(page) = doc.pageAtIndex(i).and_then(|p| p.string()) {
                if page.length() > MAX_TEXT - text.len() {
                    break;
                }
                text.push_str(&page.to_string());
                text.push(' ');
                if text.len() >= MAX_TEXT {
                    break;
                }
            }
        }
        Some(text)
    })
}

fn office(bytes: Vec<u8>) -> Option<String> {
    let mut archive = ZipArchive::new(Cursor::new(bytes)).ok()?;
    let mut budget = 8 * 1024 * 1024_u64;
    let mut text = String::new();
    for i in 0..archive.len().min(2048) {
        let name = archive.name_for_index(i)?.ok()?;
        let name = name.as_ref();
        if !(matches!(name, "word/document.xml" | "xl/sharedStrings.xml")
            || (name.starts_with("ppt/slides/slide") || name.starts_with("xl/worksheets/sheet"))
                && name.ends_with(".xml"))
        {
            continue;
        }
        // Limit decompression independent of sizes declared in the ZIP.
        let file = archive.by_index(i).ok()?;
        let mut xml = Vec::new();
        file.take(budget).read_to_end(&mut xml).ok()?;
        budget -= xml.len() as u64;
        let mut reader = Reader::from_reader(xml.as_slice());
        let mut in_text = false;
        loop {
            match reader.read_event() {
                Ok(Event::Start(e)) => in_text = e.local_name().as_ref() == b"t",
                Ok(Event::Text(e)) if in_text => {
                    text.push_str(&e.decode().ok()?);
                    text.push(' ');
                    if text.len() >= MAX_TEXT {
                        return Some(text);
                    }
                }
                Ok(Event::End(_)) => in_text = false,
                Ok(Event::Eof) | Err(_) => break,
                _ => {}
            }
        }
        if budget == 0 {
            break;
        }
    }
    Some(text)
}
