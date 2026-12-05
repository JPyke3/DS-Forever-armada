import hashlib
import io
import os
import ssl
import struct
import sys
import tempfile
import unittest
import zlib
from concurrent.futures import ThreadPoolExecutor, TimeoutError as FutureTimeout
from pathlib import Path
from threading import Barrier, Event, Lock
from unittest.mock import patch
from urllib.error import HTTPError, URLError
from urllib.parse import urlsplit

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import client_install as client


def md5(data):
    return hashlib.md5(data, usedforsecurity=False).digest()


def blte(parts):
    chunks = [(b"N" + data if plain else b"Z" + zlib.compress(data), len(data)) for plain, data in parts]
    header = b"BLTE" + struct.pack(">II", 12 + len(chunks) * 24, 0x0F000000 | len(chunks))
    header += b"".join(struct.pack(">II16s", len(raw), size, md5(raw)) for raw, size in chunks)
    return md5(header).hex(), header + b"".join(raw for raw, _ in chunks)


def manifest(entries):
    tags = {tag: group for group, names in enumerate(("Windows", "x86_64 arm64", "enUS", "US EU", "text speech"), 1)
            for tag in names.split()}
    body = b"IN\x01\x10" + struct.pack(">HI", len(tags), len(entries))
    for tag, group in tags.items():
        mask = bytearray((len(entries) + 7) // 8)
        for i, (_, _, marked) in enumerate(entries):
            if tag in marked.split():
                mask[i // 8] |= 128 >> (i % 8)
        body += tag.encode() + b"\0" + struct.pack(">H", group) + mask
    for name, data, _ in entries:
        body += name.encode() + b"\0" + md5(data) + struct.pack(">I", len(data))
    return body


def encoding(payloads):
    records = sorted((md5(data), len(data), bytes.fromhex(ekey)) for data, ekey in payloads)
    page = b"".join(b"\x01" + size.to_bytes(5, "big") + ckey + ekey for ckey, size, ekey in records).ljust(1024, b"\0")
    header = struct.pack(">2sBBBHHIIBI", b"EN", 1, 16, 16, 1, 1, 1, 0, 0, 0)
    return header + records[0][0] + md5(page) + page


def index(ekey, size, offset=None):
    last = bytes.fromhex(ekey)
    block = (last + struct.pack(">I", size) + (b"" if offset is None else struct.pack(">I", offset))).ljust(1024, b"\0")
    toc = last + md5(block)[:8]
    footer = md5(toc)[:8] + bytes([1, 0, 0, 1, 0 if offset is None else 4, 4, 16, 8])
    footer += struct.pack("<I", 1) + b"checksum"
    return md5(footer).hex(), block + toc + footer


class Response(io.BytesIO):
    def __init__(self, body, status=200, **headers):
        super().__init__(body)
        self.status = status
        self.headers = {"Content-Length": str(len(body)), **headers}


class Blizzard:
    def __init__(self, *, utility=r"Utils\Voice.dll", x64_only=False, extra_paths=(),
                 version="1.60.1.70959", wow=b"Windows ARM64 client\x00" * 8192, dll=b"Windows ARM64 utility"):
        self.wow = wow
        self.eu_wow = b"Windows ARM64 Europe"
        self.dll = dll
        self.group = "b" * 32
        self.patch_group = "c" * 32
        self.requests = []
        self.overrides = {}
        self.bad_range = None
        self.objects = {}

        exe = b"BLTE\0\0\0\0Z" + zlib.compress(self.wow)
        self.exe_key = md5(exe).hex()
        eu_key, eu_exe = blte([(True, self.eu_wow)])
        self.dll_key, dll = blte([(True, self.dll)])
        self.add("data", self.exe_key, exe)
        self.add("data", eu_key, eu_exe)
        prefix = b"earlier content in the archive"
        self.archive, self.archive_index = index(self.dll_key, len(dll), len(prefix))
        self.add("data", self.archive, prefix + dll + b"later bytes")
        self.add("data", self.archive + ".index", self.archive_index)
        self.patch_archive, patch = index(self.exe_key, len(exe), 123)
        self.file_index, loose = index(self.exe_key, len(exe))
        self.patch_file_index, patch_loose = index(self.dll_key, len(dll))
        self.add("patch", self.patch_archive + ".index", patch)
        self.add("data", self.file_index + ".index", loose)
        self.add("patch", self.patch_file_index + ".index", patch_loose)

        entries = [
            ("Wow.exe", b"Windows AMD64", "Windows x86_64 US EU enUS text"),
            ("Wow-arm64.exe", self.eu_wow, "Windows arm64 EU enUS text"),
            ("Wow-arm64.exe", self.wow, "Windows arm64 US enUS text"),
            (utility, self.dll, "Windows arm64 US EU enUS speech"),
            *((path, self.dll, "Windows arm64 US EU enUS text") for path in extra_paths),
        ]
        install = manifest(entries[:1] if x64_only else entries)
        self.install_key, encoded = blte([(False, install[:180]), (True, install[180:])])
        self.add("data", self.install_key, encoded)
        self.install_size = len(encoded)
        table = encoding([(self.wow, self.exe_key), (self.eu_wow, eu_key), (self.dll, self.dll_key)])
        self.encoding_key, encoded = blte([(True, table[:65]), (False, table[65:])])
        self.add("data", self.encoding_key, encoded)
        build = f"install = {md5(install).hex()} {self.install_key}\nencoding = {md5(table).hex()} {self.encoding_key}\n".encode()
        cdn = (f"archives = {self.archive}\npatch-archives = {self.patch_archive}\n"
               f"file-index = {self.file_index}\npatch-file-index = {self.patch_file_index}\n"
               f"archive-group = {self.group}\npatch-archive-group = {self.patch_group}\n").encode()
        self.build_key, self.cdn_key = md5(build).hex(), md5(cdn).hex()
        self.add("config", self.build_key, build)
        self.add("config", self.cdn_key, cdn)
        self.objects["/v2/products/wowf/versions"] = (
            "Region!STRING:0|BuildConfig!HEX:16|CDNConfig!HEX:16|VersionsName!STRING:0\n## seqn = 1\n"
            f"us|{self.build_key}|{self.cdn_key}|{version}\n"
            f"eu|{self.build_key}|{self.cdn_key}|{version}\n"
        ).encode()
        row = "|tpr/wow|level3.blizzard.com mirror.test|http://level3.blizzard.com/ https://level3.ssl.blizzard.com/\n"
        self.objects["/v2/products/wowf/cdns"] = ("Name!STRING:0|Path!STRING:0|Hosts!STRING:0|Servers!STRING:0\n"
                                                 f"us{row}eu{row}").encode()

    @staticmethod
    def path(kind, key):
        return f"/tpr/wow/{kind}/{key[:2]}/{key[2:4]}/{key}"

    def add(self, kind, key, body):
        self.objects[self.path(kind, key)] = body

    def open(self, request, *, timeout):
        url = urlsplit(request.full_url)
        assert url.scheme == "https" and url.username is None
        assert not request.has_header("Authorization")
        span = request.get_header("Range")
        self.requests.append((url.hostname, url.path, span))
        body = self.overrides.get((url.hostname, url.path), self.objects.get(url.path, 404))
        if isinstance(body, OSError):
            raise body
        if isinstance(body, int):
            raise HTTPError(request.full_url, body, "fake CDN", {}, io.BytesIO())
        if span:
            start, end = map(int, span.removeprefix("bytes=").split("-"))
            if url.path == self.bad_range:
                return Response(body[start:end + 1], 206, **{"Content-Range": f"bytes {start + 1}-{end + 1}/{len(body)}"})
            assert end < len(body), (start, end, len(body))
            return Response(body[start:end + 1], 206, **{"Content-Range": f"bytes {start}-{end}/{len(body)}"})
        return Response(body)


class ClientInstallTest(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name) / "WoW Forever"
        self.progress = []

    def install(self, cdn, region="us"):
        with patch.object(client, "build_opener", return_value=cdn):
            return client.install(self.root, region, self.progress.append)

    def check(self, cdn, region=None):
        with patch.object(client, "build_opener", return_value=cdn):
            return client.check_version(self.root, region)

    def update(self, cdn, region="us"):
        with patch.object(client, "build_opener", return_value=cdn):
            return client.update(self.root, region, self.progress.append)

    def new_build(self, installed, *, version="1.60.1.70960", **kwargs):
        cdn = Blizzard(version=version, wow=b"updated ARM64 client", dll=b"updated Windows ARM64 utility", **kwargs)
        cdn.add("data", installed.install_key, installed.objects[installed.path("data", installed.install_key)])
        return cdn

    def snapshot(self):
        return {path.relative_to(self.root): path.read_bytes() if path.is_file() else None
                for path in self.root.rglob("*")}

    def test_first_run_installs_arm64_from_loose_and_archive_and_reuses_checked_files(self):
        cdn = Blizzard()
        self.assertIsNone(self.install(cdn))
        flavor = self.root / "_forever_"
        self.assertEqual((flavor / "Wow-arm64.exe").read_bytes(), cdn.wow)
        self.assertFalse((flavor / "Wow.exe").exists())
        self.assertEqual((flavor / "Utils/Voice.dll").read_bytes(), cdn.dll)
        self.assertEqual(sorted(p.name for p in (self.root / "Data/indices").iterdir()),
                         sorted(key + ".index" for key in (cdn.archive, cdn.patch_archive, cdn.file_index, cdn.patch_file_index)))
        for key in (cdn.build_key, cdn.cdn_key):
            self.assertEqual(md5((self.root / "Data/config" / key[:2] / key[2:4] / key).read_bytes()).hex(), key)
        self.assertEqual(list((self.root / "Data/data").iterdir()), [])
        self.assertTrue((self.root / ".ds-streamed").is_file())
        header, values = (self.root / ".build.info").read_text().splitlines()
        row = dict(zip((item.split("!")[0] for item in header.split("|")), values.split("|")))
        self.assertEqual({field: row[field] for field in ("Product", "Branch", "Version", "Install Key", "IM Size", "Tags")},
                         {"Product": "wowf", "Branch": "us", "Version": "1.60.1.70959", "Install Key": cdn.install_key,
                          "IM Size": str(cdn.install_size), "Tags": "Windows arm64 US? enUS speech?:Windows arm64 US? enUS text?"})
        self.assertTrue(any(path.endswith(cdn.archive) and span for _, path, span in cdn.requests))
        self.assertIn("ready", self.progress[-1])
        cdn.requests.clear()
        self.install(cdn)
        self.assertEqual({path.rsplit("/", 1)[-1] for _, path, _ in cdn.requests},
                         {"versions", "cdns", cdn.install_key, cdn.group + ".index", cdn.patch_group + ".index"})

    def test_independent_client_downloads_overlap_before_install_is_published(self):
        cdn = Blizzard()
        both_downloads = Barrier(2, timeout=2)
        open_request = cdn.open

        def open_with_delayed_client(request, *, timeout):
            url = urlsplit(request.full_url)
            if url.hostname == "level3.ssl.blizzard.com" and url.path.endswith((cdn.exe_key, cdn.dll_key)):
                self.assertFalse((self.root / ".build.info").exists())
                both_downloads.wait()
            return open_request(request, timeout=timeout)

        with patch.object(cdn, "open", side_effect=open_with_delayed_client):
            self.install(cdn)
        flavor = self.root / "_forever_"
        self.assertEqual((flavor / "Wow-arm64.exe").read_bytes(), cdn.wow)
        self.assertEqual((flavor / "Utils/Voice.dll").read_bytes(), cdn.dll)
        self.assertTrue((self.root / ".build.info").exists())

    def test_completed_client_downloads_free_slots_while_one_is_slow(self):
        utilities = tuple(f"Utils\\Extra{number}.dll" for number in range(4))
        cdn = Blizzard(extra_paths=utilities)
        open_request = cdn.open
        gate = Event()
        lock = Lock()
        started = 0

        def open_with_one_slow_utility(request, *, timeout):
            nonlocal started
            url = urlsplit(request.full_url)
            if url.hostname == "level3.ssl.blizzard.com" and url.path.endswith(cdn.dll_key):
                with lock:
                    started += 1
                    number = started
                if number == 5:
                    gate.set()
                if number == 1:
                    self.assertTrue(gate.wait(2), "a completed request should free a slot while another waits")
            return open_request(request, timeout=timeout)

        with patch.object(cdn, "open", side_effect=open_with_one_slow_utility):
            self.install(cdn)
        for name in utilities:
            self.assertEqual((self.root / "_forever_" / name.replace("\\", "/")).read_bytes(), cdn.dll)

    def test_mixed_case_directory_aliases_share_one_path_on_install_and_retry(self):
        cdn = Blizzard(extra_paths=(r"UTILS\Proxy.dll", r"UTILS\Nested\first.dll", r"Utils\NESTED\second.dll",
                                     r"locales\enUS.txt", r"LOCALES\enGB.txt"))
        self.install(cdn)
        flavor = self.root / "_forever_"
        self.assertEqual({path.name for path in flavor.iterdir() if path.is_dir()}, {"Utils", "locales"})
        self.assertEqual({path.name for path in (flavor / "Utils").iterdir() if path.is_dir()}, {"Nested"})
        for name in ("Utils/Proxy.dll", "Utils/Nested/first.dll", "Utils/Nested/second.dll",
                     "locales/enUS.txt", "locales/enGB.txt"):
            self.assertEqual((flavor / name).read_bytes(), cdn.dll)
        cdn.requests.clear()
        self.install(cdn)
        self.assertFalse(any(path.endswith((cdn.encoding_key, cdn.archive, cdn.exe_key)) for _, path, _ in cdn.requests))
        self.assertEqual({path.name for path in flavor.iterdir() if path.is_dir()}, {"Utils", "locales"})

    def test_eu_row_and_binary_win_even_if_us_version_service_fails(self):
        cdn = Blizzard()
        cdn.overrides[("us.version.battle.net", "/v2/products/wowf/versions")] = 503
        self.install(cdn, "EU")
        self.assertEqual((self.root / "_forever_/Wow-arm64.exe").read_bytes(), cdn.eu_wow)
        self.assertIn("Windows arm64 EU?", (self.root / ".build.info").read_text())

    def test_corrupt_client_tries_next_https_mirror(self):
        cdn = Blizzard()
        cdn.overrides[("level3.ssl.blizzard.com", cdn.path("data", cdn.exe_key))] = b"a portal page"
        self.install(cdn)
        self.assertEqual((self.root / "_forever_/Wow-arm64.exe").read_bytes(), cdn.wow)

    def test_install_skips_untrusted_mirror_until_next_operation(self):
        cdn = Blizzard()
        primary = "level3.ssl.blizzard.com"
        for path in cdn.objects:
            cdn.overrides[primary, path] = URLError(ssl.SSLCertVerificationError("expired certificate"))
        self.install(cdn)
        self.assertEqual((self.root / "_forever_/Wow-arm64.exe").read_bytes(), cdn.wow)
        self.assertEqual([path for host, path, _ in cdn.requests if host == primary],
                         [cdn.path("config", cdn.build_key)])

        cdn.overrides.clear()
        cdn.requests.clear()
        self.install(cdn)
        self.assertIn((primary, cdn.path("data", cdn.install_key), None), cdn.requests)

    def test_install_retries_mirror_after_transient_failure(self):
        cdn = Blizzard()
        primary = "level3.ssl.blizzard.com"
        cdn.overrides[primary, cdn.path("config", cdn.build_key)] = URLError(TimeoutError("connection timed out"))
        self.install(cdn)
        self.assertEqual((self.root / "_forever_/Wow-arm64.exe").read_bytes(), cdn.wow)
        self.assertIn((primary, cdn.path("data", cdn.exe_key), None), cdn.requests)

    def test_damaged_client_does_not_publish_build_or_executable(self):
        cdn = Blizzard()
        cdn.add("data", cdn.exe_key, b"BLTE\0\0\0\0Nbad client")
        with self.assertRaisesRegex(client.InstallError, r"Wow-arm64\.exe.*checksum"):
            self.install(cdn)
        self.assertFalse((self.root / ".build.info").exists())
        self.assertFalse((self.root / "_forever_/Wow-arm64.exe").exists())

    def test_wrong_archive_range_is_rejected_and_retry_succeeds(self):
        cdn = Blizzard()
        cdn.bad_range = cdn.path("data", cdn.archive)
        with self.assertRaisesRegex(client.InstallError, "requested range"):
            self.install(cdn)
        self.assertFalse((self.root / ".build.info").exists())
        self.assertFalse((self.root / "_forever_/Wow-arm64.exe").exists())
        cdn.bad_range = None
        self.install(cdn)
        self.assertTrue((self.root / ".build.info").is_file())

    def test_corrupt_index_body_is_not_saved_even_with_genuine_footer(self):
        cdn = Blizzard()
        cdn.add("data", cdn.archive + ".index", b"\x00" + cdn.archive_index[1:])
        with self.assertRaisesRegex(client.InstallError, "index block checksum"):
            self.install(cdn)
        self.assertFalse((self.root / ".build.info").exists())
        self.assertFalse((self.root / "Data/indices" / (cdn.archive + ".index")).exists())

    def test_x64_only_manifest_and_unsafe_paths_are_rejected(self):
        for cdn, error in ((Blizzard(x64_only=True), "Windows ARM64"), (Blizzard(utility="../bad.dll"), "Unsafe install")):
            with self.subTest(error=error), self.assertRaisesRegex(client.InstallError, error):
                self.install(cdn)
            self.assertFalse((self.root / ".build.info").exists())
            self.assertFalse((self.root / "bad.dll").exists())

    def test_existing_game_is_not_overwritten(self):
        self.root.mkdir()
        marker = self.root / ".build.info"
        marker.write_text("a different install\n")
        with self.assertRaisesRegex(client.InstallError, "different .build.info"):
            self.install(Blizzard())
        self.assertEqual(list(self.root.iterdir()), [marker])
        self.assertEqual(marker.read_text(), "a different install\n")

    def test_symlinked_client_directory_is_rejected(self):
        self.root.mkdir()
        outside = self.root.parent / "outside"
        outside.mkdir()
        (self.root / "_forever_").symlink_to(outside, target_is_directory=True)
        with self.assertRaisesRegex(client.InstallError, "Refusing symlink"):
            self.install(Blizzard())
        self.assertEqual(list(outside.iterdir()), [])

    def test_check_is_read_only_and_detects_a_different_build_key_at_the_same_version(self):
        old = Blizzard()
        self.install(old, "EU")
        before = self.snapshot()
        old.requests.clear()
        result = self.check(old)
        self.assertEqual(result, client.VersionCheck("eu", "1.60.1.70959", "1.60.1.70959", False))
        self.assertEqual({path.rsplit("/", 1)[-1] for _, path, _ in old.requests}, {"versions", "cdns"})
        new = self.new_build(old, version="1.60.1.70959")
        self.assertEqual(self.check(new, " EU "), client.VersionCheck("eu", "1.60.1.70959", "1.60.1.70959", True))
        self.assertEqual(self.snapshot(), before)

    def test_check_does_not_create_an_install_root(self):
        cdn = Blizzard()
        with self.assertRaises(client.InstallError):
            self.check(cdn)
        self.assertFalse(self.root.exists())
        self.assertEqual(cdn.requests, [])

    def test_unavailable_patch_service_does_not_report_current(self):
        cdn = Blizzard()
        self.install(cdn)
        before = self.snapshot()
        cdn.objects["/v2/products/wowf/versions"] = 503
        with self.assertRaises(client.InstallError):
            self.check(cdn)
        self.assertEqual(self.snapshot(), before)

    def test_check_and_update_refuse_unmanaged_wrong_region_and_multirow_installs(self):
        old = Blizzard()
        self.install(old)
        new = self.new_build(old)
        with self.assertRaises(client.InstallError):
            self.check(new, "eu")
        with self.assertRaises(client.InstallError):
            self.update(new, "eu")
        marker = self.root / ".build.info"
        streamed = self.root / ".ds-streamed"
        record = marker.read_bytes()
        row = record.splitlines(keepends=True)[1]
        for data, ds_marker in ((record, False), (record + row, True), (record.replace(b"|wowf", b"|wow"), True),
                                (record.replace(b"Windows arm64", b"Windows x86_64"), True)):
            with self.subTest(data=data, ds_marker=ds_marker):
                marker.write_bytes(data)
                if ds_marker:
                    streamed.touch()
                else:
                    streamed.unlink()
                before = self.snapshot()
                with self.assertRaises(client.InstallError):
                    self.check(new)
                with self.assertRaises(client.InstallError):
                    self.update(new)
                self.assertEqual(self.snapshot(), before)
        self.assertEqual(new.requests, [])

    def test_older_version_is_not_offered_or_installed(self):
        old = Blizzard(version="1.60.1.71000")
        self.install(old)
        before = self.snapshot()
        new = self.new_build(old, version="1.60.1.9999")
        self.assertFalse(self.check(new).update_available)
        self.update(new)
        self.assertEqual(self.snapshot(), before)

    def test_explicit_update_preserves_streamed_data_addons_and_settings(self):
        old = Blizzard(extra_paths=("old-client.txt",))
        self.install(old)
        flavor = self.root / "_forever_"
        protected = ("Data/data/data.000", "Data/data/0000000001.idx", "_forever_/Interface/AddOns/Custom/init.lua",
                     "_forever_/WTF/Config.wtf", "_forever_/Screenshots/screenshot.png", "_forever_/old-client.txt")
        for name in protected[:-1]:
            path = self.root / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(name.encode())
        def protected_state():
            return {name: (path.read_bytes(), path.stat().st_ino, path.stat().st_mtime_ns)
                    for name in protected for path in (self.root / name,)}

        saved = protected_state()
        before = self.snapshot()
        new = self.new_build(old, utility=r"UTILS\VOICE.dll", extra_paths=("new-client.txt",))
        with self.assertRaises(client.InstallError):
            self.install(new)
        self.assertEqual(self.snapshot(), before)
        self.assertTrue(self.check(new).update_available)
        self.update(new)
        self.assertEqual((flavor / "Wow-arm64.exe").read_bytes(), new.wow)
        self.assertEqual((flavor / "Utils/Voice.dll").read_bytes(), new.dll)
        self.assertEqual((flavor / "new-client.txt").read_bytes(), new.dll)
        self.assertEqual([path.name for path in (flavor / "Utils").iterdir()], ["Voice.dll"])
        self.assertEqual(protected_state(), saved)
        self.assertTrue(any(path.endswith(new.archive) and span for _, path, span in new.requests))
        marker = (self.root / ".build.info").read_text()
        self.assertIn("1.60.1.70960", marker)
        self.assertIn(new.build_key, marker)
        self.assertIn(new.cdn_key, marker)
        self.assertIn(new.install_key, marker)
        self.assertFalse(self.check(new).update_available)
        after = self.snapshot()
        new.requests.clear()
        self.update(new)
        self.assertEqual(self.snapshot(), after)
        self.assertEqual({path.rsplit("/", 1)[-1] for _, path, _ in new.requests}, {"versions", "cdns"})

    def test_update_rejects_protected_manifest_paths_and_unowned_files(self):
        old = Blizzard()
        self.install(old)
        flavor = self.root / "_forever_"
        (flavor / "custom.dll").write_bytes(b"user file")
        for name in (r"iNtErFaCe\AddOns\Custom.lua", r"WTF\Config.wtf", r"Data\data\data.000", "CUSTOM.DLL"):
            with self.subTest(name=name):
                new = self.new_build(old, extra_paths=(name,))
                with self.assertRaises(client.InstallError):
                    self.update(new)
                self.assertEqual((flavor / "Wow-arm64.exe").read_bytes(), old.wow)
                self.assertEqual((flavor / "custom.dll").read_bytes(), b"user file")
                self.assertEqual((flavor / "Utils/Voice.dll").read_bytes(), old.dll)
                self.assertIn(old.build_key, (self.root / ".build.info").read_text())
                self.assertFalse((flavor / Path(name.replace("\\", "/"))).exists())
        utility = flavor / "Utils/Voice.dll"
        utility.write_bytes(b"modified client file")
        with self.assertRaises(client.InstallError):
            self.update(self.new_build(old))
        self.assertEqual(utility.read_bytes(), b"modified client file")
        self.assertIn(old.build_key, (self.root / ".build.info").read_text())

    def test_update_rejects_a_symlink_in_a_client_destination(self):
        old = Blizzard()
        self.install(old)
        outside = self.root.parent / "outside"
        outside.mkdir()
        (self.root / "_forever_/Extra").symlink_to(outside, target_is_directory=True)
        with self.assertRaises(client.InstallError):
            self.update(self.new_build(old, extra_paths=(r"extra\custom.dll",)))
        self.assertEqual(list(outside.iterdir()), [])
        self.assertIn(old.build_key, (self.root / ".build.info").read_text())

    def test_download_failure_leaves_old_build_usable_and_retry_succeeds(self):
        old = Blizzard()
        self.install(old)
        new = self.new_build(old, extra_paths=("new-client.txt",))
        exe = new.objects[new.path("data", new.exe_key)]
        new.add("data", new.exe_key, b"BLTE\0\0\0\0Nbad client")
        with self.assertRaises(client.InstallError):
            self.update(new)
        flavor = self.root / "_forever_"
        self.assertEqual((flavor / "Wow-arm64.exe").read_bytes(), old.wow)
        self.assertEqual((flavor / "Utils/Voice.dll").read_bytes(), old.dll)
        self.assertFalse((flavor / "new-client.txt").exists())
        self.assertTrue(self.check(new).update_available)
        new.add("data", new.exe_key, exe)
        self.update(new)
        self.assertEqual((flavor / "Wow-arm64.exe").read_bytes(), new.wow)

    def test_failed_build_info_publish_restores_old_client_and_removes_only_new_files(self):
        old = Blizzard()
        self.install(old)
        new = self.new_build(old, extra_paths=("new-client.txt",))
        marker = self.root / ".build.info"
        before = marker.read_bytes()
        replace = Path.replace

        def fail_publish(source, dest):
            if dest == marker:
                raise OSError("build record is read-only")
            return replace(source, dest)

        with patch.object(Path, "replace", fail_publish), self.assertRaises(client.InstallError):
            self.update(new)
        flavor = self.root / "_forever_"
        self.assertEqual((flavor / "Wow-arm64.exe").read_bytes(), old.wow)
        self.assertEqual((flavor / "Utils/Voice.dll").read_bytes(), old.dll)
        self.assertFalse((flavor / "new-client.txt").exists())
        self.assertEqual(marker.read_bytes(), before)
        self.assertTrue(self.check(new).update_available)
        self.update(new)
        self.assertFalse(self.check(new).update_available)

    def test_retry_recovers_failed_rollback_before_requesting_a_build(self):
        old = Blizzard()
        self.install(old)
        new = self.new_build(old, extra_paths=("new-client.txt",))
        flavor = self.root / "_forever_"
        utility, executable = flavor / "Utils/Voice.dll", flavor / "Wow-arm64.exe"
        replace = Path.replace
        failed = False

        def fail_swap_and_rollback(source, dest):
            nonlocal failed
            if dest == executable:
                failed = True
            if failed and dest in (executable, utility):
                raise OSError("client file is locked")
            return replace(source, dest)

        with patch.object(Path, "replace", fail_swap_and_rollback), self.assertRaises(client.UpdateInterrupted):
            self.update(new)
        self.assertEqual(utility.read_bytes(), new.dll)
        with self.assertRaises(client.UpdateInterrupted):
            self.check(new)
        with self.assertRaises(client.UpdateInterrupted):
            self.install(new)
        offline = Blizzard()
        offline.objects["/v2/products/wowf/versions"] = 503
        with self.assertRaises(client.InstallError) as error:
            self.update(offline)
        self.assertNotIsInstance(error.exception, client.UpdateInterrupted)
        self.assertEqual(utility.read_bytes(), old.dll)
        self.assertEqual(executable.read_bytes(), old.wow)
        self.assertFalse((flavor / "new-client.txt").exists())
        self.assertIn(old.build_key, (self.root / ".build.info").read_text())
        self.update(new)
        self.assertEqual(executable.read_bytes(), new.wow)
        self.assertFalse(self.check(new).update_available)

    def test_exit_after_publishing_build_keeps_new_client_on_retry(self):
        old = Blizzard()
        self.install(old)
        new = self.new_build(old)
        marker = self.root / ".build.info"
        replace = Path.replace

        def exit_after_publish(source, dest):
            result = replace(source, dest)
            if dest == marker:
                os._exit(75)
            return result

        child = os.fork()
        if child == 0:
            try:
                with patch.object(Path, "replace", exit_after_publish):
                    self.update(new)
            finally:
                os._exit(1)
        _, status = os.waitpid(child, 0)
        self.assertEqual(os.waitstatus_to_exitcode(status), 75)
        self.assertIn(new.build_key, marker.read_text())
        with self.assertRaises(client.UpdateInterrupted):
            self.check(new)
        self.update(new)
        self.assertFalse(self.check(new).update_available)
        self.assertEqual((self.root / "_forever_/Wow-arm64.exe").read_bytes(), new.wow)
        self.assertEqual((self.root / "_forever_/Utils/Voice.dll").read_bytes(), new.dll)

    def test_cancelling_download_drains_workers_and_preserves_current_build(self):
        cdn = Blizzard()
        self.install(cdn)
        old_files = self.snapshot()
        newer = self.new_build(cdn)
        open_request = newer.open
        slow_started, release_slow, cancelled = Event(), Event(), Event()

        def open_with_slow_executable(request, *, timeout):
            url = urlsplit(request.full_url)
            if url.hostname == "level3.ssl.blizzard.com" and url.path.endswith(newer.exe_key):
                slow_started.set()
                self.assertTrue(release_slow.wait(3))
                raise URLError(TimeoutError("Fixture disconnected"))
            return open_request(request, timeout=timeout)

        def progress(message):
            if message.startswith("Checked client files"):
                self.assertTrue(slow_started.wait(3))
                cancelled.set()

        with (patch.object(newer, "open", side_effect=open_with_slow_executable),
              patch.object(client, "build_opener", return_value=newer),
              ThreadPoolExecutor(max_workers=1) as runner):
            update = runner.submit(client.update, self.root, "us", progress, cancelled=cancelled)
            try:
                self.assertTrue(cancelled.wait(3))
                with self.assertRaises(FutureTimeout):
                    update.result(.1)
            finally:
                release_slow.set()
            with self.assertRaises(client.InstallError) as error:
                update.result(3)
            self.assertIsInstance(error.exception.__cause__, InterruptedError)

        for relative, content in old_files.items():
            if content is not None:
                self.assertEqual((self.root / relative).read_bytes(), content)
        self.assertFalse(tuple(self.root.glob(".dsf-install-*")))
        self.assertNotIn(("mirror.test", newer.path("data", newer.exe_key), None), newer.requests)
        self.update(newer)
        self.assertEqual((self.root / "_forever_/Wow-arm64.exe").read_bytes(), newer.wow)

    def test_bad_config_content_is_not_saved(self):
        cdn = Blizzard()
        cdn.add("config", cdn.build_key, b"not the config named by this key")
        with self.assertRaisesRegex(client.InstallError, "config checksum"):
            self.install(cdn)
        key = cdn.build_key
        self.assertFalse((self.root / "Data/config" / key[:2] / key[2:4] / key).exists())
        self.assertFalse((self.root / ".build.info").exists())


if __name__ == "__main__":
    unittest.main()
