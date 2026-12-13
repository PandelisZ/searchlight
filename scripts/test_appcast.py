"""Exercise the release verifier without access to a maintainer's Keychain."""
import base64
import os
from pathlib import Path
import subprocess
import tempfile
import unittest

import appcast


class AppcastTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.path = Path(tmp.name)
        self.openssl = os.environ.get("OPENSSL", "/opt/homebrew/opt/openssl@3/bin/openssl")
        self.key = self.path / "test.pem"
        subprocess.run([self.openssl, "genpkey", "-algorithm", "Ed25519", "-out", self.key], check=True)
        public = subprocess.check_output([self.openssl, "pkey", "-in", self.key, "-pubout", "-outform", "DER"])
        self.info = dict(CFBundleVersion="42", CFBundleShortVersionString="2.0.0",
                         CFBundleIdentifier="test.launcher", LSMinimumSystemVersion="26.0",
                         SUPublicEDKey=base64.b64encode(public[-32:]).decode())
        self.tag = "v2.0.0"
        name, url = appcast.metadata(self.info, self.tag)
        self.archive = self.path / name
        self.archive.write_bytes(b"test archive")
        self.feed = self.path / "appcast.xml"
        data = appcast.render(self.info, dict(title="Test & verify", summary="A < B"), url,
                              self.archive.stat().st_size, self.signature(self.archive))
        self.feed.write_bytes(data)
        with self.feed.open("ab") as stream:
            stream.write(f"<!-- sparkle-signatures: edSignature: {self.signature(self.feed)} length: {len(data)} -->".encode())

    def signature(self, file):
        sig = subprocess.check_output([self.openssl, "pkeyutl", "-sign", "-rawin",
                                       "-inkey", self.key, "-in", file])
        return base64.b64encode(sig).decode()

    def test_valid_release(self):
        appcast.verify(self.info, self.tag, self.path)

    def test_rejects_changed_feed(self):
        self.feed.write_bytes(self.feed.read_bytes().replace(b"Test", b"Fake"))
        with self.assertRaises(subprocess.CalledProcessError):
            appcast.verify(self.info, self.tag, self.path)

    def test_rejects_same_length_archive_change(self):
        self.archive.write_bytes(b"fake archive")
        with self.assertRaises(subprocess.CalledProcessError):
            appcast.verify(self.info, self.tag, self.path)

    def test_rejects_wrong_app_build_or_tag(self):
        with self.assertRaises(ValueError):
            appcast.verify(self.info, "v2.0.1", self.path)
        for key in ("CFBundleIdentifier", "CFBundleVersion"):
            with self.subTest(key=key), self.assertRaises(ValueError):
                appcast.verify({**self.info, key: "123"}, self.tag, self.path)
