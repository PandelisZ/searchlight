"""Render Searchlight's public updates, RSS and per-version GitHub notes."""
import argparse
import json
import re
import xml.etree.ElementTree as ET
from datetime import date, datetime, timezone
from email.utils import format_datetime
from html import escape
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SITE = ROOT / "site"
URL = "https://pandelisz.github.io/searchlight/changelog/"
REPO = "https://github.com/PandelisZ/searchlight"


def version(tag):
    if not re.fullmatch(r"v(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)", tag):
        raise ValueError(f"Invalid release tag {tag}")
    return tuple(map(int, tag[1:].split(".")))


def read_entries(path):
    entries = json.loads(path.read_text(encoding="utf-8"))
    seen = set()
    last = date.max
    for entry in entries:
        if ("version" in entry) == ("slug" in entry):
            raise ValueError("Each entry needs either version or slug")
        if "version" in entry:
            key = "v" + entry["version"]
            version(key)
        else:
            key = entry["slug"]
            if not re.fullmatch(r"[a-z][a-z0-9-]*", key):
                raise ValueError(f"Invalid post slug {key}")
        if key in seen:
            raise ValueError(f"Duplicate changelog entry {key}")
        seen.add(key)
        day = date.fromisoformat(entry["date"])
        if last < day:
            raise ValueError(f"Order entries newest first near {key}")
        last = day
        changes = entry.get("changes", [])
        if not isinstance(changes, list) or any(
            not isinstance(text, str) or not text.strip()
            for text in (entry["title"], entry["summary"], *changes)
        ):
            raise ValueError(f"Invalid text in {key}")
        yield key, entry


def inline(text):
    return re.sub(r"`([^`]+)`", r"<code>\1</code>", escape(text))


def signing_note(entry):
    if entry.get("notarized") is True:
        return "Signed with Developer ID and notarized by Apple."
    return "The app is ad-hoc signed and has no Apple notarization. macOS may block it."


def render(entries, tag, published, out):
    current = version(tag)
    if tag not in entries:
        raise ValueError(f"Missing changelog for {tag}")
    home = (SITE / "index.html").read_text(encoding="utf-8")
    home = home.replace("{{version}}", entries[tag]["version"])
    home = home.replace("{{signing_note}}", escape(signing_note(entries[tag])))
    out.parent.mkdir(parents=True, exist_ok=True)
    (out.parent / "index.html").write_text(home, encoding="utf-8")
    channel = ET.Element("channel")
    for name, value in [("title", "Searchlight updates"), ("link", URL),
                        ("description", "New features and releases of Searchlight for Mac.")]:
        ET.SubElement(channel, name).text = value
    articles = []
    for key, entry in entries.items():
        release = "version" in entry
        if release and (version(key) > current or published is not None and key not in published):
            continue
        day = date.fromisoformat(entry["date"])
        title = escape(entry["title"])
        label = key if release else "Update"
        badge = '<span class="latest">Latest</span>' if key == tag else ""
        notes = (f'<a class="notes" href="{REPO}/releases/tag/{key}">'
                 f'View {key} on GitHub <span aria-hidden="true">↗</span></a>') if release else ""
        body = f'<p>{inline(entry["summary"])}</p>'
        if entry.get("changes"):
            body += "<ul>" + "".join(f"<li>{inline(x)}</li>" for x in entry["changes"]) + "</ul>"
        articles.append(f'''      <article id="{key}" aria-labelledby="title-{key}">
        <div class="meta"><span class="version">{label}</span>{badge}
          <time datetime="{day}">{day.day} {day:%B %Y}</time>
        </div>
        <div>
          <h2 id="title-{key}"><a href="#{key}">{title}</a></h2>
          {body}
          {notes}
        </div>
      </article>''')
        item = ET.SubElement(channel, "item")
        ET.SubElement(item, "title").text = f'{label} — {entry["title"]}'
        ET.SubElement(item, "link").text = URL + "#" + key
        ET.SubElement(item, "guid").text = URL + "#" + key
        midnight = datetime(day.year, day.month, day.day, tzinfo=timezone.utc)
        ET.SubElement(item, "pubDate").text = format_datetime(midnight, usegmt=True)
        ET.SubElement(item, "description").text = body + notes
    page = (SITE / "changelog.html").read_text(encoding="utf-8")
    out.mkdir(parents=True, exist_ok=True)
    (out / "index.html").write_text(page.replace("{{entries}}", "\n".join(articles)), encoding="utf-8")
    rss = ET.Element("rss", version="2.0")
    rss.append(channel)
    ET.ElementTree(rss).write(out / "feed.xml", encoding="utf-8", xml_declaration=True)


def release_notes(entries, tag):
    version(tag)
    entry = entries[tag]
    print(entry["summary"], end="\n\n")
    for line in entry.get("changes", []):
        print("- " + line)
    print(f"""
[Changelog]({URL}#{tag}) · [Install with Homebrew]({REPO}/tree/{tag}#install-with-homebrew) · [Verify the download]({REPO}/tree/{tag}#verify-the-download)

Requires Apple silicon and macOS 26 or later. The ZIP has a detached OpenPGP signature. {signing_note(entry)}""")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=["build", "notes"])
    parser.add_argument("tag")
    parser.add_argument("--published", type=Path, help="One published stable release tag per line")
    args = parser.parse_args()
    entries = dict(read_entries(SITE / "changelog.json"))
    if args.action == "notes":
        release_notes(entries, args.tag)
    else:
        published = None
        if args.published:
            published = set(args.published.read_text().splitlines())
            if args.tag not in published:
                parser.error(f"{args.tag} is not published")
        render(entries, args.tag, published, ROOT / "target/pages/changelog")
