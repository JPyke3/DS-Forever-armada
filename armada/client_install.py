"""Install and update the managed WoW Forever streaming client."""

import hashlib
import io
import json
import os
import re
import shutil
import ssl
import stat
import struct
import tempfile
import zlib
from bisect import bisect_right
from collections.abc import Callable
from concurrent.futures import FIRST_COMPLETED, ThreadPoolExecutor, wait
from contextlib import contextmanager
from dataclasses import dataclass
from http.client import HTTPException
from itertools import islice
from pathlib import Path
from threading import Event
from urllib.error import HTTPError, URLError
from urllib.parse import urlsplit
from urllib.request import HTTPRedirectHandler, Request, build_opener


_PATCH = tuple(f"https://{host}.version.battle.net/v2/products/wowf" for host in ("us", "eu"))
_REGIONS = {"us", "eu", "kr", "tw", "cn"}
_BUFFER = 1 << 16
_SMALL = 64 << 20
_INDEX_MAX = 256 << 20
_METADATA_MAX = 1 << 20
_VERSION = re.compile(r"[0-9]{1,10}(?:\.[0-9]{1,10}){3}")
_UPDATE = ".dsf-update"
_FLAVOR = Path("_forever_")
_PROTECTED = {"data", "interface", "addons", "wtf", "screenshots", "cache", "logs", "errors"}
_HEADER = (
    "Branch!STRING:0|Active!DEC:1|Build Key!HEX:16|CDN Key!HEX:16|Install Key!HEX:16|"
    "IM Size!DEC:4|CDN Path!STRING:0|CDN Hosts!STRING:0|CDN Servers!STRING:0|Tags!STRING:0|"
    "Armadillo!STRING:0|Last Activated!STRING:0|Version!STRING:0|KeyRing!HEX:16|Product!STRING:0"
)


class InstallError(RuntimeError):
    """Blizzard metadata or a game file could not be installed."""


class UpdateInterrupted(InstallError):
    """A game update is unsettled. Retry update() before launching the game."""


@dataclass(frozen=True)
class VersionCheck:
    region: str
    local_version: str
    remote_version: str
    update_available: bool


class _HttpsOnly(HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        url = urlsplit(newurl)
        if url.scheme != "https" or url.username is not None:
            raise InstallError("Blizzard redirected the download to an unsafe URL")
        return super().redirect_request(req, fp, code, msg, headers, newurl)


def _md5(data=b""):
    return hashlib.md5(data, usedforsecurity=False)


def _key(value, label):
    if not re.fullmatch(r"[0-9a-fA-F]{32}", value):
        raise InstallError(f"Invalid {label} in Blizzard metadata")
    return value.lower()


def _get(opener, url, out, limit, span=None, check_cancelled=None):
    headers = {"Accept-Encoding": "identity"}
    if span is not None:
        offset, length = span
        end = offset + length - 1
        headers["Range"] = f"bytes={offset}-{end}"
        limit = length
    with opener.open(Request(url, headers=headers), timeout=30) as response:
        if span is not None:
            part = re.fullmatch(r"bytes ([0-9]{1,20})-([0-9]{1,20})/([0-9]{1,20})", response.headers.get("Content-Range", ""))
            if response.status != 206 or not part or tuple(map(int, part.group(1, 2))) != (offset, end) or int(part[3]) <= end:
                raise InstallError(f"CDN did not return the requested range {offset}-{end}")
        elif response.status != 200:
            raise InstallError(f"Unexpected HTTP {response.status}")
        if response.headers.get("Content-Encoding", "identity").lower() != "identity":
            raise InstallError("Unexpected HTTP content encoding")
        size = response.headers.get("Content-Length")
        if size is not None and (not re.fullmatch(r"[0-9]{1,20}", size) or int(size) > limit):
            raise InstallError("Invalid or oversized CDN Content-Length")
        expected = limit if span is not None else (int(size) if size is not None else None)
        count = 0
        while True:
            if check_cancelled is not None:
                check_cancelled()
            block = response.read1(min(_BUFFER, limit - count + 1))
            if not block:
                break
            count += len(block)
            if count > limit:
                raise InstallError("CDN response exceeded its size limit")
            out.write(block)
        if (expected is not None and count != expected) or (size is not None and count != int(size)):
            raise InstallError(f"Short CDN response ({count} bytes, expected {expected})")
    out.seek(0)


def _psv(data, column, region):
    lines = [line.strip() for line in data.decode("utf-8-sig").splitlines() if line.strip() and not line.startswith("#")]
    if lines:
        columns = [field.split("!", 1)[0] for field in lines[0].split("|")]
        for row in lines[1:]:
            values = dict(zip(columns, (field.strip() for field in row.split("|"))))
            if values.get(column) == region:
                return values
    raise InstallError(f"No {region} row in Blizzard's {column} table")


def _tags(region):
    tag = f"Windows arm64 {region.upper()}? enUS"
    return f"{tag} speech?:{tag} text?"


@dataclass(frozen=True)
class _Build:
    region: str
    version: str
    build_key: str
    cdn_key: str
    keyring: str
    path: str
    hosts: str
    servers: str
    mirrors: tuple[str, ...]

    def record(self, install_key, size):
        row = (self.region, "1", self.build_key, self.cdn_key, install_key, str(size), self.path,
               self.hosts, self.servers, _tags(self.region), "", "", self.version, self.keyring, "wowf")
        return f"{_HEADER}\n{'|'.join(row)}\n".encode()


def _target(opener, region):
    failures = []
    for base in _PATCH:
        try:
            tables = []
            for table, column in (("versions", "Region"), ("cdns", "Name")):
                out = io.BytesIO()
                _get(opener, f"{base}/{table}", out, 1 << 20)
                tables.append(_psv(out.getvalue(), column, region))
            version, cdn = tables
            name = version.get("VersionsName") or version.get("VersionName", "")
            if not _VERSION.fullmatch(name):
                raise InstallError("Invalid wowf version")
            build_key = _key(version.get("BuildConfig", ""), "build config key")
            cdn_key = _key(version.get("CDNConfig", ""), "CDN config key")
            keyring = version.get("KeyRing", "")
            if keyring:
                keyring = _key(keyring, "keyring")
            path = cdn.get("Path", "").strip("/")
            if not path or any(not re.fullmatch(r"[A-Za-z0-9_-]+", part) for part in path.split("/")):
                raise InstallError("Invalid CDN path")
            hosts = cdn.get("Hosts", "").split()
            servers = cdn.get("Servers", "").split()
            listed = [urlsplit(server) for server in servers]
            https = [url.netloc for url in listed if url.scheme == "https"]
            mirrors = tuple(dict.fromkeys("level3.ssl.blizzard.com" if h.lower() == "level3.blizzard.com" else h.lower()
                                          for h in (*https, *hosts)))
            if not mirrors or any(not re.fullmatch(r"[a-z0-9.-]+", host) for host in mirrors):
                raise InstallError("Invalid or missing HTTPS CDN hosts")
            if not servers:
                servers = [f"https://{host}/?maxhosts=4" for host in mirrors]
            return _Build(region, name, build_key, cdn_key, keyring, path, " ".join(hosts or mirrors),
                          " ".join(servers), mirrors)
        except HTTPError as exc:
            exc.close()
            failures.append(f"{base}: HTTP {exc.code}")
        except (OSError, HTTPException, ValueError, InstallError) as exc:
            failures.append(f"{base}: {exc}")
    raise InstallError(f"Could not get the Blizzard wowf build for {region}: {'; '.join(failures)}")


class _Cdn:
    def __init__(self, opener, build, cancelled=None):
        self.opener = opener
        self.bases = [f"https://{host}/{build.path}" for host in build.mirrors]
        self.untrusted = {}
        self.cancelled = cancelled
        self.aborted = Event()

    def check_cancelled(self):
        if self.aborted.is_set() or (self.cancelled is not None and self.cancelled.is_set()):
            raise InterruptedError("Setup cancelled.")

    def fetch(self, kind, key, out, limit, *, span=None, verify=None, optional=False):
        errors = []
        tls_errors = []
        missing = False
        for base in self.bases:
            self.check_cancelled()
            if failure := self.untrusted.get(base):
                tls_errors.append(failure)
                continue
            out.seek(0)
            out.truncate()
            try:
                _get(self.opener, f"{base}/{kind}/{key[:2]}/{key[2:4]}/{key}", out, limit, span, self.check_cancelled)
                self.check_cancelled()
                if verify is not None:
                    verify(out)
                    out.seek(0)
                return True
            except HTTPError as exc:
                exc.close()
                if exc.code in (403, 404):
                    missing = True
                else:
                    errors.append(f"{base}: HTTP {exc.code}")
            except URLError as exc:
                failure = f"{base}: {exc.reason}"
                if isinstance(exc.reason, ssl.SSLCertVerificationError):
                    tls_errors.append(self.untrusted.setdefault(base, failure))
                else:
                    errors.append(failure)
            except InterruptedError:
                raise
            except (OSError, HTTPException, InstallError) as exc:
                errors.append(f"{base}: {exc}")
        if errors or not missing:
            raise InstallError(f"Could not download {kind}/{key}: {'; '.join(errors + tls_errors)}")
        if optional:
            return False
        raise InstallError(f"Blizzard CDN is missing {kind}/{key} (HTTP 403/404)")

    def bytes(self, kind, key, *, span=None, verify=None):
        out = io.BytesIO()
        self.fetch(kind, key, out, _SMALL, span=span, verify=verify)
        return out.getvalue()


def _config(data):
    result = {}
    for line in data.decode("utf-8-sig").splitlines():
        field, sep, values = line.partition("=")
        if sep and not field.lstrip().startswith("#"):
            result[field.strip()] = values.split()
    return result


def _config_keys(config, field):
    values = config.get(field, [])
    if len(values) != 2:
        raise InstallError(f"Build config has no {field} key pair")
    return tuple(_key(value, field) for value in values)


def _exact(stream, size):
    data = stream.read(size)
    if len(data) != size:
        raise InstallError("Truncated TACT data")
    return data


@dataclass(frozen=True)
class _Chunk:
    offset: int
    encoded: int
    start: int
    decoded: int
    checksum: bytes


def _header_size(head):
    if head[:4] != b"BLTE":
        raise InstallError("Not a BLTE object")
    size = int.from_bytes(head[4:8], "big")
    if size and not 12 <= size <= _SMALL:
        raise InstallError("Invalid BLTE header size")
    return size


def _chunks(header, key):
    if _md5(header).hexdigest() != key:
        raise InstallError("BLTE header encoding checksum mismatch")
    count = int.from_bytes(header[9:12], "big")
    if header[8:9] != b"\x0f" or not count or len(header) != 12 + count * 24:
        raise InstallError("Invalid BLTE chunk table")
    offset, start = len(header), 0
    for encoded, decoded, checksum in struct.iter_unpack(">II16s", memoryview(header)[12:]):
        if not encoded:
            raise InstallError("Empty BLTE chunk")
        yield _Chunk(offset, encoded, start, decoded, checksum)
        offset += encoded
        start += decoded


def _decode_chunk(src, length, limit, write, checksum, prefix=b""):
    if length < 1:
        raise InstallError("Empty BLTE chunk")
    mode = _exact(src, 1)
    digest = _md5(prefix + mode)
    if mode not in (b"N", b"Z"):
        raise InstallError(f"Unsupported BLTE mode {mode.decode('ascii', 'replace')}; only N and Z are supported")
    inflate = zlib.decompressobj() if mode == b"Z" else None
    length -= 1
    count = 0
    while length:
        block = _exact(src, min(length, _BUFFER))
        digest.update(block)
        length -= len(block)
        while block:
            if inflate is not None:
                try:
                    decoded = inflate.decompress(block, min(_BUFFER, limit - count + 1))
                except zlib.error as exc:
                    raise InstallError(f"Invalid BLTE zlib stream: {exc}") from exc
                if inflate.unused_data:
                    raise InstallError("Trailing bytes in BLTE zlib stream")
                block = inflate.unconsumed_tail
            else:
                decoded, block = block, b""
            count += len(decoded)
            if count > limit:
                raise InstallError("BLTE decoded size exceeds its limit")
            write(decoded)
    if inflate is not None and not inflate.eof:
        raise InstallError("Truncated BLTE zlib stream")
    if checksum != bytes(16) and digest.digest() != checksum:
        raise InstallError("BLTE encoding checksum mismatch")
    return count


def _decode(src, out, ckey, ekey, limit, expected=None):
    out.seek(0)
    out.truncate()
    digest = _md5()

    def write(block):
        digest.update(block)
        out.write(block)

    head = _exact(src, 8)
    size = _header_size(head)
    if size:
        count = 0
        for chunk in _chunks(head + _exact(src, size - 8), ekey):
            if chunk.decoded > limit - count:
                raise InstallError("BLTE decoded size exceeds its limit")
            if _decode_chunk(src, chunk.encoded, chunk.decoded, write, chunk.checksum) != chunk.decoded:
                raise InstallError("BLTE chunk decoded size mismatch")
            count += chunk.decoded
        if src.read(1):
            raise InstallError("Trailing bytes after BLTE chunks")
    else:
        length = src.seek(0, os.SEEK_END) - 8
        src.seek(8)
        count = _decode_chunk(src, length, limit, write, bytes.fromhex(ekey), head)
    if (expected is not None and count != expected) or digest.hexdigest() != ckey:
        raise InstallError(f"Decoded file size or content checksum mismatch for {ckey}")


def _encoding_keys(cdn, key, wanted):
    def read_raw(offset, length):
        if not 0 < length <= _SMALL:
            raise InstallError("Oversized read of the TACT encoding table")
        return cdn.bytes("data", key, span=(offset, length))

    size = _header_size(read_raw(0, 8))
    if not size:
        raise InstallError("The TACT encoding table is not a ranged BLTE object")
    chunks = list(_chunks(read_raw(0, size), key))
    modes = {}
    cached = (None, b"")

    def read(start, length):
        nonlocal cached
        result = bytearray()
        for chunk in chunks:
            lo = max(start, chunk.start) - chunk.start
            hi = min(start + length, chunk.start + chunk.decoded) - chunk.start
            if hi <= lo:
                continue
            if chunk.offset not in modes:
                modes[chunk.offset] = read_raw(chunk.offset, 1)
            if modes[chunk.offset] == b"N":
                if chunk.decoded != chunk.encoded - 1:
                    raise InstallError("Wrong size for a plain encoding-table chunk")
                result.extend(read_raw(chunk.offset + 1 + lo, hi - lo))
            else:
                if cached[0] != chunk.offset:
                    if chunk.decoded > _SMALL:
                        raise InstallError("Oversized encoding-table chunk")
                    data = io.BytesIO()
                    raw = io.BytesIO(read_raw(chunk.offset, chunk.encoded))
                    if _decode_chunk(raw, chunk.encoded, chunk.decoded, data.write, chunk.checksum) != chunk.decoded:
                        raise InstallError("Encoding-table chunk decoded size mismatch")
                    cached = chunk.offset, data.getvalue()
                result.extend(cached[1][lo:hi])
        if len(result) != length:
            raise InstallError("Read past the end of the TACT encoding table")
        return result

    head = read(0, 22)
    if head[:5] != b"EN\x01\x10\x10":
        raise InstallError("Unsupported TACT encoding table")
    size = int.from_bytes(head[5:7], "big") * 1024
    count = int.from_bytes(head[9:13], "big")
    start = 22 + int.from_bytes(head[18:22], "big")
    if not size or not count or count * 32 > _SMALL:
        raise InstallError("Invalid TACT encoding page layout")
    index = list(struct.iter_unpack("16s16s", read(start, count * 32)))
    first_keys = [first for first, _ in index]
    if any(a >= b for a, b in zip(first_keys, first_keys[1:])):
        raise InstallError("Unsorted TACT encoding page index")
    pages = {bisect_right(first_keys, bytes.fromhex(ckey)) - 1 for ckey in wanted} - {-1}
    result = {}
    for page in sorted(pages):
        data = read(start + count * 32 + page * size, size)
        if _md5(data).digest() != index[page][1]:
            raise InstallError("TACT encoding page checksum mismatch")
        pos = 0
        while pos < size and data[pos]:
            end = pos + 22 + 16 * data[pos]
            if end > size:
                raise InstallError("Truncated TACT encoding page entry")
            ckey = data[pos + 6:pos + 22].hex()
            if ckey in wanted:
                result[ckey] = data[pos + 22:pos + 38].hex()
            pos = end
    return result


@dataclass(frozen=True)
class _Entry:
    path: Path
    ckey: str
    size: int


def _client_files(manifest, region):
    source = io.BytesIO(manifest)
    head = _exact(source, 10)
    if head[:4] != b"IN\x01\x10":
        raise InstallError("Unsupported TACT install manifest")
    tag_count, count = struct.unpack_from(">HI", head, 4)
    mask_size = (count + 7) // 8
    if count > len(manifest) // 21:
        raise InstallError("Invalid TACT install manifest entry count")

    def string():
        end = manifest.find(b"\0", source.tell())
        if end < 0:
            raise InstallError("Unterminated string in the TACT install manifest")
        value = _exact(source, end - source.tell()).decode("utf-8")
        source.seek(1, os.SEEK_CUR)
        return value

    wanted = {"Windows", "arm64", region.upper(), "enUS", "speech", "text"}
    by_type = {}
    seen = set()
    for _ in range(tag_count):
        tag = string()
        kind = int.from_bytes(_exact(source, 2), "big")
        mask = _exact(source, mask_size)
        if tag in wanted:
            seen.add(tag)
            by_type.setdefault(kind, []).append(mask)
    if seen != wanted:
        raise InstallError(f"Install manifest lacks Windows ARM64 selection tags: {', '.join(sorted(wanted - seen))}")
    files = {}
    directories = {}
    for entry in range(count):
        name = string().replace("\\", "/")
        checksum, size = struct.unpack(">16sI", _exact(source, 20))
        if not all(any(mask[entry // 8] & (0x80 >> (entry % 8)) for mask in masks) for masks in by_type.values()):
            continue
        parts = name.split("/")
        if any(not p or p in (".", "..") or re.search(r"[\x00-\x1f:<>\"|?*]", p) for p in parts):
            raise InstallError(f"Unsafe install manifest path {name!r}")
        key = tuple(part.casefold() for part in parts)
        if key in files:
            raise InstallError(f"Duplicate Windows install path {name!r}")
        for i in range(len(parts) - 1):
            parts[i] = directories.setdefault(key[:i + 1], parts[i])
        files[key] = _Entry(Path(*parts), checksum.hex(), size)
    if ("wow-arm64.exe",) not in files or source.read(1):
        raise InstallError(f"Invalid Windows ARM64 install manifest for {region}: missing Wow-arm64.exe or trailing data")
    return sorted(files.values(), key=lambda entry: entry.path.name.casefold() == "wow-arm64.exe")


def _index_layout(source, key):
    length = source.seek(0, os.SEEK_END)
    if length < 28:
        raise InstallError("Truncated CDN index")
    source.seek(-28, os.SEEK_END)
    footer = _exact(source, 28)
    block_kib, offsets, sizes, keys, checksums = footer[11:16]
    if not block_kib or offsets > 8 or not 1 <= sizes <= 8 or keys != 16 or checksums != 8 or _md5(footer).hexdigest() != key:
        raise InstallError("CDN index footer format or checksum mismatch")
    block_size = block_kib * 1024
    blocks, extra = divmod(length - 28, block_size + keys + checksums)
    if extra:
        raise InstallError("CDN index has an incomplete block or TOC")
    return blocks, block_size, sizes, offsets, footer[:8]


def _verify_index(source, key):
    blocks, block_size, _, _, toc_sum = _index_layout(source, key)
    source.seek(blocks * block_size)
    toc = _exact(source, blocks * 24)
    if _md5(toc).digest()[:8] != toc_sum:
        raise InstallError("CDN index TOC checksum mismatch")
    source.seek(0)
    for number in range(blocks):
        start = blocks * 16 + number * 8
        if _md5(_exact(source, block_size)).digest()[:8] != toc[start:start + 8]:
            raise InstallError("CDN index block checksum mismatch")


def _archive_locations(indices, archives, wanted):
    left = {bytes.fromhex(key) for key in wanted}
    result = {}
    for archive in archives:
        if not left:
            break
        with (indices / f"{archive}.index").open("rb") as source:
            blocks, block_size, sizes, offsets, _ = _index_layout(source, archive)
            if not offsets:
                raise InstallError(f"Archive index {archive} has no offsets")
            step = 16 + sizes + offsets
            source.seek(0)
            for _ in range(blocks):
                block = _exact(source, block_size)
                for pos in range(0, block_size - step + 1, step):
                    key = block[pos:pos + 16]
                    if key in left:
                        size = int.from_bytes(block[pos + 16:pos + 16 + sizes], "big")
                        offset = int.from_bytes(block[pos + 16 + sizes:pos + step], "big")
                        result[key.hex()] = (archive, offset, size)
                        left.remove(key)
                if not left:
                    break
    return result


def _path(root, relative, *, directory=False, create=True):
    path = root
    for number, part in enumerate(relative.parts, 1):
        path /= part
        if path.is_symlink():
            raise InstallError(f"Refusing symlink in install folder: {path}")
        if number < len(relative.parts) or directory:
            if create:
                path.mkdir(exist_ok=True)
            elif path.exists() and not path.is_dir():
                raise InstallError(f"Expected a directory at {path}")
        elif path.exists() and not path.is_file():
            raise InstallError(f"Expected a regular file at {path}")
    return path


def _put(path, write):
    with tempfile.NamedTemporaryFile(dir=path.parent, delete=False) as out:
        temp = Path(out.name)
        try:
            if not write(out):
                return False
            out.flush()
            os.fsync(out.fileno())
            out.close()
            temp.replace(path)
            return True
        finally:
            temp.unlink(missing_ok=True)


def _config_path(key):
    return Path("Data/config", key[:2], key[2:4], key)


def _local_config(root, cdn, key):
    path = _path(root, _config_path(key))

    def verify(source):
        data = source.read(_SMALL + 1)
        if len(data) > _SMALL or _md5(data).hexdigest() != key:
            raise InstallError("CDN config checksum mismatch")
        return data

    if path.is_file():
        try:
            with path.open("rb") as source:
                return _config(verify(source))
        except InstallError:
            pass
    _put(path, lambda out: cdn.fetch("config", key, out, _SMALL, verify=verify))
    return _config(path.read_bytes())


def _download_results(cdn, pool, fetch, items, workers):
    cdn.check_cancelled()
    remaining = iter(items)
    pending = {pool.submit(fetch, item): item for item in islice(remaining, workers)}
    while pending:
        cdn.check_cancelled()
        done, _ = wait(pending, timeout=.1, return_when=FIRST_COMPLETED)
        completed = [(pending.pop(future), future.result()) for future in done]
        for item, result in completed:
            cdn.check_cancelled()
            yield item, result
            if (next_item := next(remaining, None)) is not None:
                pending[pool.submit(fetch, next_item)] = next_item


@contextmanager
def _downloads(cdn, fetch, items, workers):
    with ThreadPoolExecutor(max_workers=workers) as pool:
        try:
            yield _download_results(cdn, pool, fetch, items, workers)
        except BaseException:
            cdn.aborted.set()
            raise


def _indices(root, cdn, config, progress):
    by_key = {}
    for kind, prefix in (("data", ""), ("patch", "patch-")):
        for field in ("archives", "file-index", "archive-group"):
            optional = field == "archive-group"
            for value in config.get(prefix + field, []):
                key = _key(value, prefix + field)
                if not optional or key not in by_key:
                    by_key[key] = kind, key, optional
    dir_path = _path(root, Path("Data/indices"), directory=True)
    archives = tuple(_key(key, "archives") for key in config.get("archives", []))

    def sync(spec):
        kind, key, optional = spec
        path = _path(dir_path, Path(f"{key}.index"))
        if path.is_file():
            try:
                with path.open("rb") as source:
                    _verify_index(source, key)
                return True
            except InstallError:
                pass
        try:
            return _put(path, lambda out: cdn.fetch(kind, path.name, out, _INDEX_MAX,
                                                    verify=lambda src: _verify_index(src, key), optional=optional))
        except InstallError:
            if not optional:
                raise
            return False

    specs = list(by_key.values())
    if specs:
        progress(f"Checking {len(specs)} CDN indexes...")
        with _downloads(cdn, sync, specs, 8) as results:
            for number, ((_, key, _), available) in enumerate(results, 1):
                if not available:
                    progress(f"Group index {key} is unavailable; using individual indexes.")
                if number == len(specs) or number % 50 == 0:
                    progress(f"Checked CDN indexes ({number}/{len(specs)})...")
    return dir_path, archives


def _matches(path, entry):
    if not path.is_file() or path.stat().st_size != entry.size:
        return False
    digest = _md5()
    with path.open("rb") as source:
        while block := source.read(_BUFFER):
            digest.update(block)
    return digest.hexdigest() == entry.ckey


def _client_file(cdn, entry, ekey, out, archive=None):
    with tempfile.TemporaryFile(dir=Path(out.name).parent) as encoded:
        def verify(source):
            _decode(source, out, entry.ckey, ekey, entry.size, expected=entry.size)

        try:
            if archive is None:
                return cdn.fetch("data", ekey, encoded, entry.size * 2 + (1 << 20), verify=verify, optional=True)
            key, offset, size = archive
            if not 0 < size <= entry.size * 2 + (1 << 20):
                raise InstallError("Invalid client file size in archive index")
            return cdn.fetch("data", key, encoded, size, span=(offset, size), verify=verify)
        except InstallError as exc:
            raise InstallError(f"{entry.path}: {exc}") from exc


def _stage_client_files(cdn, staged, keys, progress, locations=None):
    def fetch(entry):
        key = keys.get(entry.ckey)
        if key is None:
            raise InstallError(f"{entry.path} is missing from the TACT encoding table")
        archive = None
        if locations is not None:
            archive = locations.get(key)
            if archive is None:
                raise InstallError(f"{entry.path} is missing from the CDN and its archives")
        with staged[entry].open("w+b") as out:
            return _client_file(cdn, entry, key, out, archive)

    entries = list(staged)
    missing = {}
    label = "client files" if locations is None else "client files from archives"
    progress(f"Downloading {len(entries)} {label}...")
    with _downloads(cdn, fetch, entries, 4) as results:
        for number, (entry, available) in enumerate(results, 1):
            if not available:
                missing[entry] = staged[entry]
            progress(f"Checked {label} ({number}/{len(entries)}): {entry.path}")
    return missing


@dataclass(frozen=True)
class _Installed:
    region: str
    version: str
    build_key: str
    cdn_key: str
    install_key: str
    record: bytes


def _read_file(path, limit=_METADATA_MAX):
    if not stat.S_ISREG(path.lstat().st_mode):
        raise InstallError(f"Expected a regular file at {path}")
    with path.open("rb") as source:
        data = source.read(limit + 1)
    if len(data) > limit:
        raise InstallError(f"Oversized installer metadata at {path}")
    return data


def _installed(root, region):
    streamed = root / ".ds-streamed"
    if streamed.is_symlink() or not streamed.is_file() or streamed.stat().st_size:
        raise InstallError(f"{root} is not a DS-managed streaming install")
    if not _path(root, _FLAVOR, directory=True, create=False).is_dir():
        raise InstallError("The managed install is missing its _forever_ directory")
    record = _read_file(root / ".build.info")
    lines = record.decode("utf-8").split("\n")
    fields = lines[1].split("|") if len(lines) == 3 and not lines[2] and lines[0] == _HEADER else []
    if len(fields) != 15:
        raise InstallError("Expected one DS-managed wowf row in .build.info")
    branch, active, build, cdn, manifest, size, _, _, _, tags, _, _, version, _, product = fields
    if (branch not in _REGIONS or active != "1" or product != "wowf" or tags != _tags(branch)
            or not _VERSION.fullmatch(version) or not re.fullmatch(r"[0-9]{1,8}", size)):
        raise InstallError("Expected an active DS-managed WoW Forever ARM64 build in .build.info")
    if region is not None and region.strip().lower() != branch:
        raise InstallError(f"This WoW Forever install is managed for {branch.upper()}; updates cannot switch regions")
    return _Installed(branch, version, _key(build, "installed build key"), _key(cdn, "installed CDN key"),
                      _key(manifest, "installed manifest key"), record)


def _compare(local, target):
    local_version = tuple(map(int, local.version.split(".")))
    remote_version = tuple(map(int, target.version.split(".")))
    changed = (local.version, local.build_key, local.cdn_key) != (target.version, target.build_key, target.cdn_key)
    return VersionCheck(local.region, local.version, target.version, changed and remote_version >= local_version)


def _require_settled(root):
    journal = root / _UPDATE
    if journal.is_symlink() or journal.exists():
        raise UpdateInterrupted("A WoW Forever update was interrupted. Retry the update before launching the game.")


def _update_key(path):
    names = tuple(part.casefold() for part in path.parts)
    if not names or any(name in _PROTECTED or name in (".", "..") or name.endswith((".", " "))
                        or re.search(r'[\x00-\x1f\\/:<>"|?*]', name) for name in names):
        raise InstallError(f"Refusing to update unsafe or protected client path {path}")
    return names


def _update_path(root, relative):
    path = root
    for index, part in enumerate(relative.parts):
        matches = [child for child in path.iterdir() if child.name.casefold() == part.casefold()] if path.is_dir() else []
        if len(matches) > 1:
            raise InstallError(f"Ambiguous Windows path at {path / part}")
        path = matches[0] if matches else path / part
        check = path.is_file if index == len(relative.parts) - 1 else path.is_dir
        if path.is_symlink() or (path.exists() and not check()):
            raise InstallError(f"Refusing unexpected file type at {path}")
    return path


def _update_pending(root, cdn, local, files, ekey):
    new = {_update_key(entry.path): entry for entry in files}
    if any(key[:n] in new for key in new for n in range(1, len(key))):
        raise InstallError("Conflicting file and directory paths in the update manifest")
    pending = {}
    for key, entry in new.items():
        path = _update_path(root / _FLAVOR, entry.path)
        if not _matches(path, entry):
            pending[key] = (entry, path)
    overwrites = {key: path for key, (_, path) in pending.items() if path.exists()}
    if overwrites and local.install_key != ekey:
        path = _path(root, _config_path(local.build_key), create=False)
        config = _read_file(path, _SMALL)
        if _md5(config).hexdigest() != local.build_key:
            raise InstallError("Installed build config checksum mismatch")
        config = _config(config)
        if _config_keys(config, "install")[1] != local.install_key:
            raise InstallError("Installed manifest key does not match the installed build config")
        old_files, _, _ = _manifest(cdn, config, local.region)
        old = {tuple(part.casefold() for part in entry.path.parts): entry for entry in old_files}
        for key, path in overwrites.items():
            if key not in old or not _matches(path, old[key]):
                raise InstallError(f"Refusing to overwrite an unowned or locally modified client file: {path}")
    elif overwrites:
        raise InstallError(f"Refusing to overwrite locally modified client file: {next(iter(overwrites.values()))}")
    return dict(pending.values())


def _sync_dirs(root, paths):
    directories = {root}
    for path in paths:
        while path != root:
            directories.add(path)
            path = path.parent
    for directory in sorted(directories, key=lambda path: -len(path.parts)):
        fd = os.open(directory, os.O_RDONLY | os.O_DIRECTORY)
        try:
            os.fsync(fd)
        finally:
            os.close(fd)


def _replace_link(source, dest, scratch):
    temp = scratch / "swap"
    temp.unlink(missing_ok=True)
    temp.hardlink_to(source)
    temp.replace(dest)


def _recover_update(root):
    journal = root / _UPDATE
    if not journal.is_symlink() and not journal.exists():
        return
    try:
        _path(root, Path(_UPDATE), directory=True, create=False)
        marker = _read_file(root / ".build.info")
        before = _read_file(journal / "before")
        after = _read_file(journal / "after")
        if marker != after:
            if marker != before:
                raise InstallError(".build.info changed during the update")
            moves = json.loads(_read_file(journal / "paths"))
            if not isinstance(moves, dict):
                raise InstallError("Invalid update file list")
            restore = {}
            directories = set()
            for number, (name, existed) in enumerate(moves.items()):
                relative = Path(name)
                _update_key(relative)
                if relative.as_posix() != name or not isinstance(existed, bool):
                    raise InstallError("Invalid update file entry")
                path = _update_path(root / _FLAVOR, relative)
                directories.add(path.parent)
                staged = _path(journal, Path(f"new-{number}"), create=False)
                backup = _path(journal, Path(f"old-{number}"), create=False) if existed else None
                if not staged.is_file() or (backup is not None and not backup.is_file()):
                    raise InstallError("An update recovery file is missing")
                if path.exists():
                    if backup is not None and path.samefile(backup):
                        continue
                    if not path.samefile(staged):
                        raise InstallError(f"A client file changed during the update: {path}")
                elif backup is None:
                    continue
                restore[path] = backup
            for path, backup in restore.items():
                if backup is None:
                    path.unlink()
                else:
                    _replace_link(backup, path, journal)
            # Flush every destination directory, including files already restored by a prior attempt.
            _sync_dirs(root, directories)
        _sync_dirs(root, [])
        finished = Path(tempfile.mkdtemp(prefix=".dsf-install-", dir=root))
        journal.replace(finished)
        _sync_dirs(root, [])
        shutil.rmtree(finished, ignore_errors=True)
    except (OSError, ValueError, InstallError) as exc:
        raise UpdateInterrupted(f"Could not recover the WoW Forever update: {exc}. Retry before launching.") from exc


def _commit_update(root, scratch, paths, before, after):
    marker = root / ".build.info"
    if _read_file(marker) != before:
        raise InstallError(".build.info changed during the update")
    moves = {}
    for number, path in enumerate(paths):
        path.parent.mkdir(parents=True, exist_ok=True)
        existed = path.exists()
        if existed:
            (scratch / f"old-{number}").hardlink_to(path)
        moves[path.relative_to(root / _FLAVOR).as_posix()] = existed
    metadata = json.dumps(moves).encode()
    if len(metadata) > _METADATA_MAX:
        raise InstallError("Oversized update file list")
    for name, data in (("before", before), ("after", after), ("paths", metadata)):
        _put(scratch / name, lambda out: out.write(data))
    _sync_dirs(root, [scratch, *(path.parent for path in paths)])
    journal = root / _UPDATE
    scratch.rename(journal)
    try:
        _sync_dirs(root, [])
        for number, path in enumerate(paths):
            _replace_link(journal / f"new-{number}", path, journal)
        _sync_dirs(root, [path.parent for path in paths])
        # The build record is the commit point. Until it changes, restore the old client on retry.
        _put(marker, lambda out: out.write(after))
    finally:
        _recover_update(root)


def _manifest(cdn, config, region):
    ckey, ekey = _config_keys(config, "install")
    manifest = io.BytesIO()
    encoded = cdn.bytes("data", ekey, verify=lambda src: _decode(src, manifest, ckey, ekey, _SMALL))
    return _client_files(manifest.getvalue(), region), ekey, len(encoded)


def _install(root, region, progress, local=None, *, cancelled=None):
    marker = _path(root, Path(".build.info"))
    opener = build_opener(_HttpsOnly())
    progress(f"Checking Blizzard's WoW Forever build for {region.upper()}...")
    build = _target(opener, region)
    existing = None
    conflict = f"{root} already has a different .build.info. Choose that folder to play, or use an empty install folder."
    if local is not None:
        if not _compare(local, build).update_available:
            return
    elif marker.is_file():
        with marker.open("rb") as source:
            existing = source.read(_METADATA_MAX)
        prefix = f"{_HEADER}\n{region}|1|{build.build_key}|{build.cdn_key}|".encode()
        if not existing.startswith(prefix):
            raise InstallError(conflict)
    cdn = _Cdn(opener, build, cancelled)
    progress(f"Fetching the Windows ARM64 manifest for {build.version}...")
    bc = _local_config(root, cdn, build.build_key)
    cc = _local_config(root, cdn, build.cdn_key)
    files, ekey, size = _manifest(cdn, bc, region)
    record = build.record(ekey, size)
    if local is None:
        if existing is not None and existing != record:
            raise InstallError(conflict)
        _path(root, Path("Data/data"), directory=True)
        paths = {entry: _path(root, _FLAVOR / entry.path) for entry in files}
        pending = {entry: path for entry, path in paths.items() if not _matches(path, entry)}
    else:
        pending = _update_pending(root, cdn, local, files, ekey)
    with tempfile.TemporaryDirectory(prefix=".dsf-install-", dir=root) as directory:
        scratch = Path(directory)
        staged = {entry: scratch / f"new-{number}" for number, entry in enumerate(pending)}
        missing = {}
        keys = {}
        if pending:
            progress("Looking up Windows client files...")
            _, encoding = _config_keys(bc, "encoding")
            keys = _encoding_keys(cdn, encoding, {entry.ckey for entry in pending})
            missing = _stage_client_files(cdn, staged, keys, progress)
        indices, archives = _indices(root, cdn, cc, progress)
        if missing:
            progress("Looking up files stored in CDN archives...")
            locations = _archive_locations(indices, archives, {keys[entry.ckey] for entry in missing})
            _stage_client_files(cdn, missing, keys, progress, locations)
        progress("Saving the WoW Forever client...")
        for source in staged.values():
            with source.open("rb") as out:
                os.fsync(out.fileno())
        if local is not None:
            _sync_dirs(root, [indices, *(root / _config_path(key).parent for key in (build.build_key, build.cdn_key))])
        cdn.check_cancelled()
        if local is not None:
            _commit_update(root, scratch, pending.values(), local.record, record)
        else:
            for entry, path in pending.items():
                staged[entry].replace(path)
    if local is None:
        streamed = _path(root, Path(".ds-streamed"))
        if not streamed.exists():
            _put(streamed, lambda out: True)
        if not marker.exists():
            _put(marker, lambda out: out.write(record))
    progress(f"WoW Forever {build.version} is ready. The game downloads world data as you play.")


def check_version(root: Path, region: str | None = None) -> VersionCheck:
    """Check Blizzard's version tables without writing files or downloading client data.

    Uses the installed region. A supplied region must match it. A different build
    or CDN key at the same version counts as an update, but an older version does not.
    Raises InstallError if the install or remote metadata cannot be checked, or
    UpdateInterrupted if an unfinished update must be retried before play.
    """
    try:
        root = root.resolve()
        _require_settled(root)
        local = _installed(root, region)
        if not _update_path(root / _FLAVOR, Path("Wow-arm64.exe")).is_file():
            raise InstallError("The managed install is missing its ARM64 client")
        return _compare(local, _target(build_opener(_HttpsOnly()), local.region))
    except (OSError, UnicodeError) as exc:
        raise InstallError(f"Could not check the game version at {root}: {exc}") from exc


def update(root: Path, region: str, progress: Callable[[str], None], *, cancelled: Event | None = None) -> None:
    """Explicitly update a single DS-managed wowf ARM64 install in its installed region.

    The caller must keep the game closed and serialize game launches and installer
    calls. A retry recovers an interrupted update before fetching the next target.
    Replacing files requires hard links and directory fsync on the game filesystem.
    A current install is left alone. World data and user files are not touched.
    """
    try:
        root = root.resolve()
        local = _installed(root, region)
        _recover_update(root)
        _install(root, local.region, progress, local, cancelled=cancelled)
    except (OSError, UnicodeError) as exc:
        raise InstallError(f"Could not update the game folder {root}: {exc}") from exc


def install(root: Path, region: str, progress: Callable[[str], None], *, cancelled: Event | None = None) -> None:
    """Install into a dedicated game root, or retry an interrupted first run.

    This does not update an existing install of another build or manage login.
    The caller must serialize installs and keep the game closed during install.
    """
    region = region.strip().lower()
    if region not in _REGIONS:
        raise InstallError(f"Unsupported WoW region {region!r}; use us, eu, kr, tw, or cn")
    try:
        root = root.resolve()
        root.mkdir(parents=True, exist_ok=True)
        _require_settled(root)
        _install(root, region, progress, cancelled=cancelled)
    except OSError as exc:
        raise InstallError(f"Could not prepare the game folder {root}: {exc}") from exc
    except UnicodeError as exc:
        raise InstallError(f"Blizzard metadata is not valid UTF-8: {exc}") from exc
