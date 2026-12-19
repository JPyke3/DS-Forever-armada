"""One WoW Forever sign-in using ForeverGo's Battle.net Game Service flow.

Protocol derived from Scuffle (MIT, Copyright 2026 nyrda) via ForeverGo.
"""

from collections import deque
from contextlib import contextmanager
import re
import socket
import ssl
from time import monotonic

import urls
from wire import MAX_MESSAGE, Message, Rejected, blob, fixed32, integer, receive


CONNECTION = 0x65446991
AUTHENTICATION = 0xC02F8216
AUTH_LISTENER = 0x9DA8116B
RESPONSE = 254
WOW = integer(1, 0x576F57)
VERSION = integer(1, 8) + integer(2, 1) + integer(3, 0) + blob(4, b"8.1.0")
PROTOCOL = integer(1, 3) + integer(2, 18) + integer(3, 2) + blob(4, b"3.18.2-dd0d4dc339")
SDK = blob(1, b"BGS C++ SDK") + blob(2, VERSION) + blob(3, PROTOCOL)


class _Client:
    def __init__(self, sock):
        self.sock = sock
        self.pending = deque()
        self.sequence = 0
        self.client_id = None
        reply = self.call(CONNECTION, 1, integer(3, 1) + blob(5, SDK))
        self.client_id = reply.blob(9)
        if self.client_id and len(self.client_id) > 4096:
            raise Rejected

    def _packet(self, deadline):
        size = int.from_bytes(receive(self.sock, 2, deadline), "big")
        if not 1 <= size <= 8192:
            raise Rejected
        header = Message(receive(self.sock, size, deadline))
        size = header.integer(5)
        if size > MAX_MESSAGE:
            raise Rejected
        return header, Message(receive(self.sock, size, deadline))

    def _next(self, deadline, expected=None):
        for _ in range(64):
            header, body = self._packet(deadline)
            service = header.fixed32(11)
            method = header.integer(2)
            if header.integer(1) == RESPONSE:
                if (not expected or header.integer(3) != self.sequence
                        or service not in (0, expected[0]) or method not in (0, expected[1])
                        or header.integer(6)):
                    raise Rejected
                return body
            if service == CONNECTION and method == 4:
                raise ConnectionError
            if service == AUTH_LISTENER:
                if header.integer(6) or len(self.pending) >= 64:
                    raise Rejected
                if not expected:
                    return method, body
                # Challenge and LogonComplete can precede the reply to their RPC.
                self.pending.append((method, body))
        raise Rejected

    def call(self, service, method, body):
        self.sequence += 1
        header = (integer(1, 0) + integer(2, method) + integer(3, self.sequence)
                  + integer(5, len(body)) + fixed32(11, service))
        if self.client_id is not None:
            header += blob(13, self.client_id)
        self.sock.settimeout(30)
        self.sock.sendall(len(header).to_bytes(2, "big") + header + body)
        return self._next(monotonic() + 30, (service, method))

    def notification(self, expected_method):
        deadline = monotonic() + 30
        for _ in range(4096):
            method, body = self.pending.popleft() if self.pending else self._next(deadline)
            if method in (2, 3):  # Queue update or queue end.
                deadline = monotonic() + 120
            elif method == expected_method:
                return body
            else:
                raise Rejected
        raise Rejected


class Game:
    def __init__(self, region, build, locale):
        portal = {"us": "us", "eu": "eu", "kr": "kr", "tw": "kr"}[region.lower()]
        if not 0 < build <= 0x7fffffff or not re.fullmatch("[a-z]{2}[A-Z]{2}", locale):
            raise ValueError
        self.host = portal + ".actual.battle.net"
        self.logon = WOW + blob(2, b"WinA") + blob(3, locale.encode("ascii")) + integer(4, build)

    @contextmanager
    def _session(self, device):
        context = ssl.create_default_context()
        with socket.create_connection((self.host, 1119), timeout=10) as raw:
            raw.settimeout(15)
            with context.wrap_socket(raw, server_hostname=self.host) as tls:
                client = _Client(tls)
                client.call(AUTHENTICATION, 1, self.logon + blob(10, blob(3, device)))
                challenge = client.notification(4)
                raw_url = challenge.blob(3)
                if (challenge.blob(2) != b"web_auth_url" or not raw_url or len(raw_url) > 8192
                        or not raw_url.isascii()):
                    raise Rejected
                url = raw_url.decode("ascii")
                if not urls.origin(url, initial=True):
                    raise Rejected
                yield client, url

    def challenge(self, device):
        with self._session(device) as (_, url):
            return url

    def verify(self, device, ticket):
        # Reconnect after the browser step so 2FA cannot expire an idle socket.
        with self._session(device) as (client, _):
            if client.pending or not 1 <= len(ticket) <= 2048:
                raise Rejected
            client.call(AUTHENTICATION, 2, blob(1, ticket))
            result = client.notification(1)
            record = result.blob(2)
            if result.integer(1) or not record:
                raise Rejected
            Message(record)
            token = client.call(AUTHENTICATION, 3, WOW).blob(1)
            if not token or not re.fullmatch(rb"[ -~]{1,2048}", token):
                raise Rejected
            return token
