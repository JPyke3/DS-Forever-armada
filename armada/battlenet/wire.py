"""Bounded socket reads and the protobuf subset used by ForeverGo's BGS client.

Protocol derived from Scuffle (MIT, Copyright 2026 nyrda) via ForeverGo.
"""

from io import BytesIO
from time import monotonic


MAX_MESSAGE = 1 << 20


class Rejected(Exception):
    """The service rejected sign-in or sent an invalid response."""


def receive(sock, count, deadline):
    data = bytearray()
    while len(data) < count:
        remaining = deadline - monotonic()
        if remaining <= 0:
            raise TimeoutError
        sock.settimeout(remaining)
        part = sock.recv(count - len(data))
        if not part:
            raise ConnectionError
        data.extend(part)
    return bytes(data)


def _varint(value):
    if not 0 <= value < 1 << 64:
        raise ValueError
    data = bytearray()
    while value >= 128:
        data.append(128 | (value & 127))
        value >>= 7
    data.append(value)
    return bytes(data)


def integer(number, value):
    return _varint(number << 3) + _varint(value)


def blob(number, value):
    return _varint(number << 3 | 2) + _varint(len(value)) + value


def fixed32(number, value):
    return _varint(number << 3 | 5) + value.to_bytes(4, "little")


class Message:
    def __init__(self, data):
        if len(data) > MAX_MESSAGE:
            raise Rejected
        stream = BytesIO(data)

        def take(size):
            if size > len(data) - stream.tell():
                raise Rejected
            return stream.read(size)

        def varint():
            value = 0
            for shift in range(0, 64, 7):
                byte = take(1)[0]
                if shift == 63 and byte > 1:
                    raise Rejected
                value |= (byte & 127) << shift
                if byte < 128:
                    return value
            raise Rejected

        self.fields = {}
        count = 0
        while stream.tell() < len(data):
            count += 1
            number, wire = divmod(varint(), 8)
            if count > 8192 or not 1 <= number < 1 << 29:
                raise Rejected
            if wire == 0:
                value = varint()
            elif wire == 1:
                value = take(8)
            elif wire == 2:
                value = take(varint())
            elif wire == 5:
                value = int.from_bytes(take(4), "little")
            else:
                raise Rejected
            # Unknown fields may repeat, but fields we consume must be unambiguous.
            self.fields[number] = None if number in self.fields else (wire, value)

    def _single(self, number, wire, default):
        field = self.fields.get(number, (wire, default))
        if field is None or field[0] != wire:
            raise Rejected
        return field[1]

    def integer(self, number):
        return self._single(number, 0, 0)

    def fixed32(self, number):
        return self._single(number, 5, 0)

    def blob(self, number):
        return self._single(number, 2, None)
