import io
from pathlib import Path
import os
import re
from urllib.request import build_opener

if __package__ == "maps":
    import client_install as cdn
else:
    from .. import client_install as cdn


LOOSE = re.compile(r"missing loose cache object (data/[a-f0-9]{2}/[a-f0-9]{2}/([a-f0-9]{32}))$")
MAX_OBJECT = 16 << 20


def missing_object(message):
    if match := LOOSE.search(str(message)):
        relative, key = match.groups()
        if relative == f"data/{key[:2]}/{key[2:4]}/{key}":
            return Path(relative), key
    return None


def verify_encoding(source, key):
    header = source.read(12)
    size = cdn._header_size(header)
    source.seek(0)
    digest = cdn._md5()
    if size:
        data = source.read(size)
        if len(data) != size:
            raise cdn.InstallError("Truncated map object header")
        digest.update(data)
    else:
        while data := source.read(1 << 20):
            digest.update(data)
    if digest.hexdigest() != key:
        raise cdn.InstallError("Map object encoding checksum mismatch")


def clear_map_sections(data, key):
    source = io.BytesIO(data)
    size = cdn._header_size(source.read(12))
    if not size:
        raise cdn.InstallError("Expected a sectioned map table")
    source.seek(0)
    header = source.read(size)
    result = io.BytesIO()
    for chunk in cdn._chunks(header, key):
        if chunk.decoded > (8 << 20) - result.tell() or chunk.offset + chunk.encoded > len(data):
            raise cdn.InstallError("Invalid map table chunk bounds")
        source.seek(chunk.offset)
        if data[chunk.offset:chunk.offset + 1] == b"E":
            if cdn._md5(source.read(chunk.encoded)).digest() != chunk.checksum:
                raise cdn.InstallError("Encrypted map table chunk checksum mismatch")
            result.write(bytes(chunk.decoded))
        elif cdn._decode_chunk(source, chunk.encoded, chunk.decoded, result.write, chunk.checksum) != chunk.decoded:
            raise cdn.InstallError("Map table chunk did not decode to its advertised size")
    return result.getvalue()


class LooseCache:
    def __init__(self, install, root):
        self.install = install
        self.root = root
        self.cdn = None
        self.archives = ()
        self.attempted = set()

    def connect(self):
        raw = (self.install / ".build.info").read_text(encoding="utf-8-sig").splitlines()
        columns = [field.split("!", 1)[0] for field in raw[0].split("|")]
        rows = (dict(zip(columns, line.split("|"))) for line in raw[1:])
        row = next((value for value in rows if value.get("Product") == "wowf" and value.get("Active") == "1"), None)
        if not row or row.get("Branch") not in ("us", "eu", "kr", "tw"):
            raise cdn.InstallError("No active WoW Forever branch to fetch map data")
        opener = build_opener(cdn._HttpsOnly())
        build = cdn._target(opener, row["Branch"])
        if build.path != row.get("CDN Path"):
            raise cdn.InstallError("The installed and published content paths differ")
        key = cdn._key(row.get("CDN Key", ""), "installed CDN key")
        config_path = self.install / "Data/config" / key[:2] / key[2:4] / key
        data = config_path.read_bytes()
        if len(data) > 48 << 20 or cdn._md5(data).hexdigest() != key:
            raise cdn.InstallError("Invalid local map CDN catalog")
        self.archives = tuple(cdn._key(item, "archives") for item in cdn._config(data).get("archives", ()))
        self.cdn = cdn._Cdn(opener, build)

    def map_sections(self, message):
        if request := missing_object(message):
            relative, key = request
            try:
                path = cdn._path(self.root, relative, create=False)
                if path.is_file() and path.stat().st_size <= MAX_OBJECT:
                    return clear_map_sections(path.read_bytes(), key)
            except (OSError, cdn.InstallError):
                return None
        return None

    def fetch(self, message):
        if not (request := missing_object(message)):
            return False
        relative, key = request
        if key in self.attempted or len(self.attempted) >= 12:
            return False
        self.attempted.add(key)
        try:
            if self.cdn is None:
                self.connect()
            self.root.mkdir(mode=0o700, parents=True, exist_ok=True)
            path = cdn._path(self.root, relative)
            if path.exists():
                return False

            def verify(source):
                verify_encoding(source, key)

            def transfer(stream):
                if self.cdn.fetch("data", key, stream, MAX_OBJECT, optional=True, verify=verify):
                    return True
                location = cdn._archive_locations(self.install / "Data/indices", self.archives, {key}).get(key)
                if not location:
                    return False
                archive, offset, size = location
                if not 0 < size <= MAX_OBJECT:
                    return False
                return self.cdn.fetch("data", archive, stream, size, span=(offset, size), verify=verify)

            return cdn._put(path, transfer)
        except (OSError, UnicodeError, IndexError, ValueError, cdn.InstallError):
            return False


def map_cache_root():
    fallback = Path.home() / ".cache"
    root = Path(os.environ.get("XDG_CACHE_HOME", str(fallback)))
    return (root if root.is_absolute() else fallback) / "ds-forever-armada/map-objects"
