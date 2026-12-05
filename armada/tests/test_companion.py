import json
import os
from pathlib import Path
from tempfile import TemporaryDirectory
from types import SimpleNamespace
import unittest

from armada.companion import (
    BACKLOG_BYTES, MAX_DOCUMENT_BYTES, MAX_LINE_BYTES, MAX_PENDING, READ_BYTES,
    Companion, WcbAssembler, create_application, monitor_index,
)


PREFIX = b"10/21 20:00:55.592  [N][Lua] "
PLAYER = {"type": "full", "player": {"name": "Élodie", "level": 22, "class": "Priest", "zone": "Duskwood"}}
PARTY = {"type": "party", "p": {"on": False, "grp": True, "m": [
    {"u": "player", "n": "Élodie", "c": "PRIEST", "lv": 22, "role": "HEALER"},
    {"u": "party1", "n": "Alyssa", "c": "WARRIOR", "lv": 23, "role": "TANK", "off": True},
]}}
QUESTS = {"type": "quests", "q": {"list": [
    {"id": 101, "title": "The Night Watch", "lv": 22, "zone": "Duskwood", "watch": 0,
     "obj": [{"t": "Skeletal Warriors", "have": 4, "need": 8, "f": False}]},
    {"id": 102, "title": "Deliver the Letter", "ready": True, "focus": True, "obj": []},
]}}


def frame(seq, payload, i=1, n=1):
    return PREFIX + f"WCB1|{seq}|{i}/{n}|".encode() + payload + b"\r\n"


def document(seq, value):
    return frame(seq, json.dumps(value, ensure_ascii=False).encode())


class WcbTests(unittest.TestCase):
    def test_prefix_crlf_fragments_and_utf8_split(self):
        assembler = WcbAssembler()
        first = frame(80, b'{"type":"party","p":{"m":[{"n":"Gr\xc3\xbc', 1, 2)
        cut = first.index(b"\xc3") + 1
        self.assertEqual(list(assembler.feed(b"engine chatter\n" + first[:cut])), [])
        self.assertEqual(list(assembler.feed(first[cut:] + PREFIX + b"WCB1|pad|xxx\r\n")), [])
        self.assertEqual(list(assembler.feed(PREFIX + b"WCB1|probe900|xxx|END\r\n"
                                            + b"\x00" + frame(81, b'ne|wald"}]}}', 2, 2))),
                         [{"type": "party", "p": {"m": [{"n": "Grüne|wald"}]}}])
        self.assertEqual(assembler.gaps, 0)

    def test_lost_part_does_not_poison_later_documents(self):
        assembler = WcbAssembler()
        captured = frame(30, b'{"missing":', 1, 2) + frame(32, b'broken json')
        captured += frame(33, b'[]') + frame(34, b'{"type":', 1, 9999) + frame(35, b'{}', 0, 1)
        captured += document(36, {"type": "hello"})
        self.assertEqual(list(assembler.feed(captured)), [{"type": "hello"}])
        self.assertGreater(assembler.gaps, 0)

    def test_out_of_order_parts_match_by_first_sequence(self):
        captured = frame(12, b'"one"}', 2, 2) + frame(14, b'"two"}', 2, 2)
        captured += frame(13, b'{"name":', 1, 2) + frame(11, b'{"name":', 1, 2)
        self.assertEqual(list(WcbAssembler().feed(captured)), [{"name": "two"}, {"name": "one"}])

    def test_oversized_line_is_discarded_to_newline(self):
        assembler = WcbAssembler()
        self.assertEqual(list(assembler.feed(b"x" * (MAX_LINE_BYTES + 1))), [])
        self.assertEqual(list(assembler.feed(document(1, {"type": "embedded"}) + document(2, PLAYER))), [PLAYER])

    def test_limits_on_incomplete_and_oversized_documents(self):
        assembler = WcbAssembler()
        for seq in range(1, 2 * MAX_PENDING + 2, 2):
            self.assertEqual(list(assembler.feed(frame(seq, b'{"name":', 1, 2))), [])
        self.assertEqual(list(assembler.feed(frame(2, b'"evicted"}', 2, 2))), [])
        self.assertEqual(list(assembler.feed(frame(2 * MAX_PENDING + 2, b'"kept"}', 2, 2))), [{"name": "kept"}])

        payload = b" " * (MAX_LINE_BYTES // 2)
        n = MAX_DOCUMENT_BYTES // len(payload) + 2
        for part in range(1, n + 1):
            self.assertEqual(list(assembler.feed(frame(100 + part, b"{}" if part == n else payload, part, n))), [])
        self.assertEqual(list(assembler.feed(document(102 + n, PLAYER))), [PLAYER])


class DashboardTests(unittest.TestCase):
    def setUp(self):
        tmp = TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.log = Path(tmp.name) / "_forever_" / "Logs" / "General.log"
        self.log.parent.mkdir(parents=True)
        self.companion = Companion(self.log)

    def append(self, data):
        with self.log.open("ab") as stream:
            stream.write(data)

    def test_live_party_quests_character_and_deltas(self):
        self.assertIn("Waiting for WoW to create", self.companion.poll()[0])
        self.append(PREFIX + b"[engine chatter]\r\n")
        self.assertIn("Enter the world", self.companion.poll()[0])
        quests = json.dumps(QUESTS).encode()
        first = document(1, PLAYER) + document(2, PARTY) + frame(3, quests[:200], 1, 2)
        self.append(first)
        status, (character, party, pending_quests) = self.companion.poll()
        self.assertIn("Receiving WoW Companion data", status)
        self.assertEqual(character, (("Élodie", "Level 22 · Priest"), ("Location", "Duskwood")))
        self.assertEqual(party, (("Élodie", "You · Level 22 · Priest · Healer"),
                                 ("Alyssa", "Level 23 · Warrior · Tank · Offline")))
        self.assertEqual(pending_quests, (("Waiting for game data", ""),))

        self.append(frame(4, quests[200:], 2, 2) + document(5, {"type": "character", "c": {
            "who": {"name": "Élodie", "lvl": 22, "line": "Level 22 Human Priest"},
            "xp": {"show": True, "cur": 400, "max": 3000},
        }}))
        self.append(document(6, {"type": "character", "c": {"xp": {"show": True, "cur": 600, "max": 3000}}}))
        self.append(document(7, {"type": "full", "bags": {}}) + document(8, {"type": "pos", "map": {
            "zone": "Duskwood", "subzone": "Raven Hill", "x": 0.22, "y": 0.63,
        }}))
        status, (character, party, quests) = self.companion.poll()
        self.assertEqual(character, (("Élodie", "Level 22 Human Priest"), ("Experience", "600 / 3000"),
                                     ("Location", "Duskwood · Raven Hill · 22.0%, 63.0%")))
        self.assertEqual(quests, (("The Night Watch", "Level 22 · Duskwood · Tracked\nSkeletal Warriors · 4/8"),
                                  ("Deliver the Letter", "Focused · Ready to turn in")))
        self.assertEqual(len(party), 2)
        self.assertEqual(self.companion.poll(), (status, (character, party, quests)))

        self.append(document(10, {"type": "quests", "q": {"list": []}})
                    + document(11, {"type": "party", "p": {"m": []}})
                    + document(12, {"type": "character", "c": {"xp": {"show": False}}}))
        status, (character, party, quests) = self.companion.poll()
        self.assertIn("Sequence gaps: 1", status)
        self.assertNotIn("Experience", dict(character))
        self.assertEqual(party, (("No party members", ""),))
        self.assertEqual(quests, (("No quests in the quest log", ""),))

    def test_logout_and_new_session_clear_old_panes(self):
        self.append(document(1, PLAYER) + document(2, PARTY) + document(3, QUESTS))
        self.assertIn("Élodie", dict(self.companion.poll()[1][0]))
        self.append(document(4, {"type": "bye"}) + document(5, {"type": "cap"}))
        status, panels = self.companion.poll()
        self.assertIn("Logged out", status)
        self.assertEqual(panels, ((("Waiting for game data", ""),),) * 3)
        self.append(document(1, {"type": "hello"}) + document(2, PLAYER))
        self.assertIn("Élodie", dict(self.companion.poll()[1][0]))

    def test_truncate_regrow_replace_and_missing_log_reset_state(self):
        self.append(document(1, PARTY) + frame(2, b'{"old":', 1, 2))
        self.assertIn("Alyssa", dict(self.companion.poll()[1][1]))

        self.log.write_bytes(b"new game\n" * 100 + document(1, PLAYER))
        _, (character, party, _) = self.companion.poll()
        self.assertIn("Élodie", dict(character))
        self.assertNotIn("Alyssa", dict(party))

        replacement = self.log.with_suffix(".next")
        replacement.write_bytes(document(1, QUESTS))
        replacement.replace(self.log)
        _, (character, _, quests) = self.companion.poll()
        self.assertIn("The Night Watch", dict(quests))
        self.assertNotIn("Élodie", dict(character))
        self.log.unlink()
        self.assertIn("Waiting for WoW to create", self.companion.poll()[0])
        self.assertNotIn("The Night Watch", dict(self.companion.poll()[1][2]))

    def test_backlog_starts_at_line_boundary_and_read_work_is_bounded(self):
        with self.log.open("wb") as stream:
            stream.write(document(1, PARTY))
            stream.seek(512)
            stream.write(b"engine prefix" + document(2, PARTY))
            stream.write(document(3, PLAYER))
            stream.seek(530 + READ_BYTES)
            stream.write(b"\n" + document(4, QUESTS))
            stream.truncate(530 + BACKLOG_BYTES)
        _, (character, party, quests) = self.companion.poll()
        self.assertIn("Élodie", dict(character))
        self.assertNotIn("Alyssa", dict(party))
        self.assertNotIn("The Night Watch", dict(quests))
        self.assertIn("The Night Watch", dict(self.companion.poll()[1][2]))


class DisplayTests(unittest.TestCase):
    def test_monitor_choice_uses_geometry_and_single_monitor_stays_windowed(self):
        lower = SimpleNamespace(x=-303, y=0)
        upper = SimpleNamespace(x=0, y=-720)
        self.assertEqual(monitor_index([lower, upper], "lower"), 0)
        self.assertEqual(monitor_index([lower, upper], "upper"), 1)
        self.assertIsNone(monitor_index([lower, upper], "windowed"))
        self.assertIsNone(monitor_index([upper], "lower"))
        self.assertIsNone(monitor_index([], "upper"))


@unittest.skipUnless(os.environ.get("ARMADA_GTK_SMOKE"), "Needs a compositor with 1 or 2 test monitors")
class GtkSmokeTest(unittest.TestCase):
    def test_real_window_refresh_and_display_choice(self):
        with TemporaryDirectory() as tmp:
            log = Path(tmp) / "General.log"
            app = create_application(log, "lower")
            from gi.repository import GLib, Gtk

            monitor_count = int(os.environ["ARMADA_GTK_SMOKE"])
            source = document(1, PLAYER) + document(2, PARTY) + document(3, QUESTS)
            app.connect("activate", lambda _app: log.write_bytes(source))
            expected_displays = ["lower", "upper", "windowed"] if monitor_count == 2 else ["windowed"]
            confirmed = []
            actual = []

            def descendants(widget):
                yield widget
                child = widget.get_first_child()
                while child is not None:
                    yield from descendants(child)
                    child = child.get_next_sibling()

            def inspect():
                window = app.get_active_window()
                widgets = list(descendants(window))
                labels = {w.get_text() for w in widgets if isinstance(w, Gtk.Label)}
                gdk = window.get_display()
                model = gdk.get_monitors()
                monitors = [model.get_item(i) for i in range(model.get_n_items())]
                selected = gdk.get_monitor_at_surface(window.get_surface())
                index = next((i for i, monitor in enumerate(monitors) if monitor == selected), None)
                display = expected_displays[len(confirmed)]
                target = monitor_index([m.get_geometry() for m in monitors], display)
                has_data = {"Élodie", "Alyssa", "The Night Watch"} <= labels
                fullscreen = window.is_fullscreen()
                actual[:] = [fullscreen, len(monitors), index, has_data]
                if (len(monitors) != monitor_count or not has_data or fullscreen != (display != "windowed")
                        or (target is not None and index != target)):
                    return GLib.SOURCE_CONTINUE
                confirmed.append(display)
                if len(confirmed) == len(expected_displays):
                    window.close()
                    return GLib.SOURCE_REMOVE
                selector = next(w for w in widgets if isinstance(w, Gtk.DropDown))
                selector.set_selected(0 if display == "lower" else 2)
                return GLib.SOURCE_CONTINUE

            timeout = GLib.timeout_add(5000, app.quit)
            check = GLib.timeout_add(100, inspect)
            self.assertEqual(app.run([]), 0)
            context = GLib.MainContext.default()
            for source in (timeout, check):
                if pending := context.find_source_by_id(source):
                    pending.destroy()
            self.assertEqual(confirmed, expected_displays, actual)
            self.assertIsNone(app.get_active_window())


if __name__ == "__main__":
    unittest.main()
