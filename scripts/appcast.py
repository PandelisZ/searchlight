"""Sign one stable GitHub release and verify its public Sparkle feed."""
import argparse
import base64
import os
from pathlib import Path
import plistlib
import re
import subprocess
import tempfile
import xml.etree.ElementTree as ET

from changelog import read_entries, version

ROOT = Path(__file__).resolve().parents[1]
RELEASES = "https://github.com/PandelisZ/searchlight/releases"
NS = "http://www.andymatuschak.org/xml-namespaces/sparkle"
ET.register_namespace("sparkle", NS)


def metadata(info, tag):
    version(tag)
    if tag != "v" + info["CFBundleShortVersionString"]:
        raise ValueError("Release tag does not match Info.plist")
    if not re.fullmatch("[1-9][0-9]*", info["CFBundleVersion"]):
        raise ValueError("Expected an increasing integer build number")
    name = f"Searchlight-{tag[1:]}-arm64.zip"
    return name, f"{RELEASES}/download/{tag}/{name}"


def render(info, entry, url, size, signature):
    root = ET.Element("rss", version="2.0")
    channel = ET.SubElement(root, "channel")
    ET.SubElement(channel, "title").text = "Searchlight"
    ET.SubElement(channel, f"{{{NS}}}bundleIdentifier").text = info["CFBundleIdentifier"]
    item = ET.SubElement(channel, "item")
    ET.SubElement(item, "title").text = entry["title"]
    ET.SubElement(item, "description", {f"{{{NS}}}format": "plain-text"}).text = "\n\n".join(
        [entry["summary"], *entry.get("changes", [])]
    ).replace("`", "")
    for field, key in [("version", "CFBundleVersion"), ("shortVersionString", "CFBundleShortVersionString"),
                       ("minimumSystemVersion", "LSMinimumSystemVersion")]:
        ET.SubElement(item, f"{{{NS}}}{field}").text = info[key]
    ET.SubElement(item, "enclosure", {"url": url, "length": str(size),
                  "type": "application/octet-stream", f"{{{NS}}}edSignature": signature})
    return ET.tostring(root, encoding="utf-8", xml_declaration=True)


def sign(info, tag, directory, tool):
    name, url = metadata(info, tag)
    archive = directory / name
    entry = dict(read_entries(ROOT / "site/changelog.json"))[tag]
    cmd = [tool, "--account", info["CFBundleIdentifier"]]
    signature = subprocess.check_output([*cmd, "-p", archive], text=True).strip()
    feed = directory / "appcast.xml"
    feed.write_bytes(render(info, entry, url, archive.stat().st_size, signature))
    subprocess.run([*cmd, feed], check=True)


def verify(info, tag, directory):
    name, url = metadata(info, tag)
    archive = directory / name
    feed = (directory / "appcast.xml").read_bytes()
    data, _, trailer = feed.rpartition(b"<!-- sparkle-signatures:")
    match = re.fullmatch(rb"\s*edSignature: (\S+)\s+length: (\d+)\s*-->\s*", trailer)
    if not match or int(match[2]) != len(data):
        raise ValueError("Missing or invalid Sparkle feed signature trailer")
    # Validate with just the public Ed25519 key in Info.plist, including in CI.
    with tempfile.TemporaryDirectory() as tmp:
        path = Path(tmp)
        public = base64.b64decode(info["SUPublicEDKey"], validate=True)
        # RFC 8410 SubjectPublicKeyInfo prefix for a 32-byte Ed25519 key.
        (path / "public.der").write_bytes(bytes.fromhex("302a300506032b6570032100") + public)

        def verify_file(file, signature):
            (path / "signature").write_bytes(base64.b64decode(signature, validate=True))
            subprocess.run([os.environ.get("OPENSSL", "/opt/homebrew/opt/openssl@3/bin/openssl"),
                            "pkeyutl", "-verify", "-rawin", "-pubin", "-keyform", "DER",
                            "-inkey", path / "public.der", "-sigfile", path / "signature",
                            "-in", file], check=True, capture_output=True)

        (path / "data").write_bytes(data)
        verify_file(path / "data", match[1])
        channel = ET.fromstring(data).find("channel")
        if channel.findtext(f"{{{NS}}}bundleIdentifier") != info["CFBundleIdentifier"]:
            raise ValueError("Wrong feed bundle identifier")
        item, = channel.findall("item")
        enclosure, = item.findall("enclosure")
        if (item.findtext(f"{{{NS}}}version") != info["CFBundleVersion"]
                or item.findtext(f"{{{NS}}}shortVersionString") != tag[1:]
                or item.findtext(f"{{{NS}}}minimumSystemVersion") != info["LSMinimumSystemVersion"]
                or enclosure.get("url") != url
                or enclosure.get("length") != str(archive.stat().st_size)):
            raise ValueError("Appcast does not match the release")
        verify_file(archive, enclosure.attrib[f"{{{NS}}}edSignature"])


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("tag")
    parser.add_argument("directory", type=Path)
    parser.add_argument("--sign-with", type=Path, help="Sparkle sign_update executable. Omit to verify only.")
    args = parser.parse_args()
    plist = plistlib.loads((ROOT / "Info.plist").read_bytes())
    if args.sign_with:
        sign(plist, args.tag, args.directory, args.sign_with)
    verify(plist, args.tag, args.directory)
