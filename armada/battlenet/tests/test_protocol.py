"""Run offline with /usr/bin/python3 -I -B -m unittest discover -s armada/battlenet/tests."""

from io import BytesIO
from pathlib import Path
import ssl
import sys
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

import bgs
import urls
from wire import Message, Rejected, blob, fixed32, integer


class UrlTests(unittest.TestCase):
    def test_challenge_and_navigation(self):
        self.assertEqual(urls.origin("https://EU.battle.net:443/a?q=b", initial=True),
                         "https://eu.battle.net")
        for url in ("https://account.blizzard.com", "https://accounts.google.com/oauth",
                    "https://login.live.com", "https://battle.net/login#fragment"):
            self.assertTrue(urls.origin(url))
            self.assertIsNone(urls.origin(url, initial=True))
        for url in ("https://battle.net.example", "https://evilbattle.net", "http://battle.net",
                    "https://battle.net./", "https://a.accounts.google.com", "https://battle.net:80",
                    "https://user@battle.net", "https://battle.net%00.example",
                    "https://evil.example\\@battle.net", "https://battle.net/\n", "file:///login",
                    "https://battle.net/" + "a" * 16384):
            self.assertIsNone(urls.origin(url))

    def test_ticket_is_unique_and_decoded_once(self):
        prefix = "http://localhost:0/?"
        self.assertEqual(urls.ticket(prefix + "x=1&ST=one%2B%2520&y=2"), b"one+%20")
        for query in ("x=1", "ST=", "ST=1&ST=2", "ST=1&%53T=2", "%53T=1", "ST=1;ST=2",
                      "ST=1#", "ST=%0D", "ST=a+b", "ST=%GG", "ST=%C3%A9", "ST=" + "x" * 2049):
            self.assertIsNone(urls.ticket(prefix + query))
        for url in ("http://localhost:1", "http://127.0.0.1:0", "http://localhost.example:0",
                    "http://user@localhost:0", "https://localhost:0", "http://localhost:0/path"):
            self.assertIsNone(urls.ticket(url + "/?ST=1"))


class WireTests(unittest.TestCase):
    def test_bounded_messages(self):
        for data in (b"\0", b"\x0b", b"\x08\x80", b"\x0a\x02a", b"\x0d123",
                     b"\x08" + b"\xff" * 9 + b"\x02", b"\x08\x00" * 8193,
                     b"\x0a" + b"\xff" * 9 + b"\x01", b"\x0a" * 1048577):
            with self.assertRaises(Rejected):
                Message(data)
        self.assertEqual(Message(b"\x08\x96\x01").integer(1), 150)
        self.assertEqual(Message(b"\x0d\x04\x03\x02\x01").fixed32(1), 0x01020304)
        for data in (b"\x08\x01\x08\x02", b"\x0a\x01a"):
            with self.assertRaises(Rejected):
                Message(data).integer(1)


def packet(header, body=b""):
    header += integer(5, len(body))
    return len(header).to_bytes(2, "big") + header + body


def reply(sequence, body=b"", extra=b""):
    return packet(integer(1, 254) + integer(3, sequence) + extra, body)


def event(method, body=b"", service=0x9DA8116B):
    return packet(integer(2, method) + fixed32(11, service), body)


URL = b"https://eu.battle.net/login"
CHALLENGE = event(4, blob(2, b"web_auth_url") + blob(3, URL))
CONNECTED = reply(1, blob(9, b"client-id"))
LOGON = CONNECTED + CHALLENGE + reply(2)
RECORD = blob(2, integer(1, 42))


class FakeTLS(BytesIO):
    def __init__(self, data):
        super().__init__(data)
        self.requests = []

    def settimeout(self, timeout):
        if not 0 < timeout <= 120:
            raise AssertionError("unbounded wait")

    def recv(self, count):
        return self.read(min(3, count))

    def sendall(self, data):
        size = 2 + int.from_bytes(data[:2], "big")
        header = Message(data[2:size])
        if header.integer(5) != len(data) - size:
            raise AssertionError("incorrect request length")
        self.requests.append((header, Message(data[size:])))


class GameTests(unittest.TestCase):
    def setUp(self):
        self.game = bgs.Game("tw", 12345, "zhTW")
        connect = patch("socket.create_connection")
        self.connect = connect.start()
        self.addCleanup(connect.stop)
        tls = patch("ssl.SSLContext.wrap_socket", autospec=True, side_effect=self.wrap)
        tls.start()
        self.addCleanup(tls.stop)

    def wrap(self, context, raw, server_hostname):
        self.assertTrue(context.check_hostname)
        self.assertEqual(context.verify_mode, ssl.CERT_REQUIRED)
        self.assertEqual(server_hostname, "kr.actual.battle.net")
        return raw

    def test_two_connections_and_one_game_credential(self):
        first = FakeTLS(LOGON)
        second = FakeTLS(CONNECTED + reply(2) + event(2) + CHALLENGE
                         + event(3) + event(1, RECORD) + reply(3) + reply(4, blob(1, b"game")))
        self.connect.side_effect = [first, second]
        self.assertEqual(self.game.challenge(b"device"), URL.decode())
        self.assertTrue(first.closed)
        self.assertEqual(self.game.verify(b"device", b"ticket"), b"game")
        self.assertTrue(second.closed)
        self.assertEqual(self.connect.call_args.args[0], ("kr.actual.battle.net", 1119))
        self.assertEqual([h.integer(2) for h, _ in second.requests], [1, 1, 2, 3])
        self.assertEqual(first.requests[0][0].fixed32(11), 0x65446991)
        header, request = first.requests[1]
        self.assertEqual(header.fixed32(11), 0xC02F8216)
        self.assertEqual(header.blob(13), b"client-id")
        self.assertEqual(request.integer(1), 0x576F57)
        self.assertEqual(request.blob(2), b"WinA")
        self.assertEqual(request.blob(3), b"zhTW")
        self.assertEqual(request.integer(4), 12345)
        self.assertEqual(Message(request.blob(10)).blob(3), b"device")
        self.assertEqual(second.requests[2][1].blob(1), b"ticket")
        self.assertEqual(second.requests[3][1].integer(1), 0x576F57)

    def test_invalid_or_untrusted_messages_fail_closed(self):
        for data in (b"\x20\x01", b"\0\0", reply(8), reply(1, extra=integer(2, 9)),
                     reply(1, extra=fixed32(11, 123)), reply(1, extra=integer(6, 33)),
                     CONNECTED + reply(2) + event(4, blob(2, b"web_auth_url")
                                                   + blob(3, b"https://evil.example"))):
            self.connect.return_value = FakeTLS(data)
            with self.assertRaises(Rejected):
                self.game.challenge(b"device")
            self.assertTrue(self.connect.return_value.closed)

    def test_only_successful_logon_complete_can_issue_a_token(self):
        for data in (CHALLENGE, event(1), event(1, integer(1, 14400) + RECORD),
                     event(1, RECORD, service=123) + CHALLENGE, event(1, blob(2, b"\x80"))):
            self.connect.return_value = FakeTLS(LOGON + reply(3) + data)
            with self.assertRaises(Rejected):
                self.game.verify(b"device", b"ticket")
            self.assertEqual(len(self.connect.return_value.requests), 3)

    def test_rechecks_the_second_challenge_before_sending_the_ticket(self):
        second = CONNECTED + reply(2) + event(4, blob(2, b"web_auth_url") + blob(3, b"http://battle.net"))
        self.connect.return_value = FakeTLS(second)
        with self.assertRaises(Rejected):
            self.game.verify(b"device", b"ticket")
        self.assertEqual(len(self.connect.return_value.requests), 2)

    def test_malformed_game_token_is_never_returned(self):
        for value in (b"", b"x\n", b"x" * 2049):
            self.connect.return_value = FakeTLS(LOGON + reply(3) + event(1, RECORD) + reply(4, blob(1, value)))
            with self.assertRaises(Rejected):
                self.game.verify(b"device", b"ticket")
