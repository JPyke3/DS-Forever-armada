import hashlib
import struct
import unittest

from armada.client_install import InstallError
from armada.maps.loose_cache import clear_map_sections, missing_object


def digest(value):
    return hashlib.md5(value, usedforsecurity=False).digest()


class LooseObjectsTest(unittest.TestCase):
    def test_recognizes_only_content_addressed_data_paths(self):
        key = "82" + "2c" + "0" * 28
        path, actual = missing_object(f"read; missing loose cache object data/82/2c/{key}")
        self.assertEqual(path.as_posix(), f"data/82/2c/{key}")
        self.assertEqual(actual, key)
        for wrong in (f"data/00/2c/{key}", f"../../82/2c/{key}", f"patch/82/2c/{key}"):
            self.assertIsNone(missing_object("missing loose cache object " + wrong))

    def test_partial_map_metadata_returns_clear_sections_and_validates_encoded_chunks(self):
        chunks = [(b"Nopen", 4), (b"Eopaque", 8), (b"Ntail", 4)]
        header = b"BLTE" + struct.pack(">II", 12 + len(chunks) * 24, 0x0f000000 | len(chunks))
        header += b"".join(struct.pack(">II16s", len(raw), size, digest(raw)) for raw, size in chunks)
        key = digest(header).hex()
        data = header + b"".join(raw for raw, _ in chunks)
        self.assertEqual(clear_map_sections(data, key), b"open" + bytes(8) + b"tail")
        with self.assertRaises(InstallError):
            clear_map_sections(data.replace(b"opaque", b"badkey"), key)
        with self.assertRaises(InstallError):
            clear_map_sections(data[:-1], key)


if __name__ == "__main__":
    unittest.main()
