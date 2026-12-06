import json
import os
from dataclasses import replace
from datetime import datetime
from pathlib import Path
from tempfile import TemporaryDirectory
from types import SimpleNamespace
import unittest
from unittest.mock import patch

from armada.companion import (
    BACKLOG_BYTES, MAX_DOCUMENT_BYTES, MAX_LINE_BYTES, MAX_PENDING, READ_BYTES,
    Cast, Companion, HomeFrame, MapState, WcbAssembler, create_application, monitor_index,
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


class HomeFeedTests(unittest.TestCase):
    def setUp(self):
        tmp = TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.log = Path(tmp.name) / "_forever_" / "Logs" / "General.log"
        self.log.parent.mkdir(parents=True)
        self.companion = Companion(self.log)

    def append(self, data):
        with self.log.open("ab") as stream:
            stream.write(data)

    def test_room_snapshots_follow_world_session(self):
        spells = {"type": "spells", "s": {"lines": [{"k": 1, "n": "General"}],
                  "items": [{"n": "Attack", "ln": 1, "t": 1}]}}
        self.append(document(1, PLAYER) + document(2, spells))
        _, world = self.companion.poll()
        spellbook = dict(world.rooms)["spellbook"]
        self.assertEqual(spellbook.sections[0].rows[0].title, "Attack")
        self.append(document(3, {"type": "bye"}))
        _, logout = self.companion.poll()
        self.assertFalse(dict(logout.rooms)["spellbook"].sections)

    def test_cast_belt_uses_live_layers_and_clears_at_logout(self):
        belt = {"type": "castbar", "show": 1, "ps": 1,
                "e": [{"s": 1, "k": "spell", "id": 133, "n": "Fireball", "i": 135812},
                      {"s": 8, "k": "item", "id": 4536, "n": "Shiny Red Apple", "ct": 4},
                      {"s": 9, "k": "spell", "id": 134, "n": "Outside the belt"}],
                "f": [{"s": 1, "k": "macro", "n": "Combat macro", "miss": 1},
                      {"s": 2, "k": "spell", "id": 116, "n": "Frostbolt"}],
                "p": [{"s": 1, "k": "command", "key": "inspect", "n": "Inspect"}]}
        self.append(document(1, PLAYER) + document(2, belt))
        slots = self.companion.poll()[1].cast_slots
        self.assertEqual(len(slots), 8)
        self.assertEqual((slots[0].name, slots[0].icon, slots[7].count), ("Fireball", 135812, 4))
        self.assertEqual(slots[1:7], (None,) * 6)

        self.append(document(3, {"type": "full", "actionbar": {"hudS": {"c": True, "aa": True}}}))
        slots = self.companion.poll()[1].cast_slots
        self.assertEqual((slots[0].name, slots[0].dimmed, slots[7].name), ("Combat macro", True, "Shiny Red Apple"))

        self.append(document(4, {**belt, "show": 0}))
        frame = self.companion.poll()[1]
        self.assertEqual(frame.cast_slots, ())
        self.assertEqual(frame.cast_belt.combat[0].name, "Combat macro")

        self.append(document(5, {"type": "party", "p": {"on": True, "m": []}}))
        slots = self.companion.poll()[1].cast_slots
        self.assertEqual((slots[0].name, slots[1], slots[7].name), ("Inspect", None, "Shiny Red Apple"))

        self.append(document(6, belt))
        frame = self.companion.poll()[1]
        slots = frame.cast_slots
        self.assertEqual((slots[0].name, slots[1].name if slots[1] else None, slots[7].name),
                         ("Inspect", "Frostbolt", "Shiny Red Apple"))
        self.assertFalse(frame.controller_band(0).fight)

        self.append(document(7, {"type": "bye"}))
        self.assertEqual(self.companion.poll()[1].cast_slots, (None,) * 8)

    def test_live_party_quests_character_and_deltas(self):
        self.assertIn("Waiting for WoW to create", self.companion.poll()[0])
        self.append(PREFIX + b"[engine chatter]\r\n")
        self.assertIn("Enter the world", self.companion.poll()[0])
        quests = json.dumps(QUESTS).encode()
        first = document(1, PLAYER) + document(2, PARTY) + frame(3, quests[:200], 1, 2)
        self.append(first)
        status, first = self.companion.poll()
        character, party, pending_quests = first.character, first.party, first.quests
        self.assertTrue(first.in_world)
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
        status, settled = self.companion.poll()
        character, party, quests = settled.character, settled.party, settled.quests
        self.assertEqual(character, (("Élodie", "Level 22 Human Priest"), ("Experience", "600 / 3000"),
                                     ("Location", "Duskwood · Raven Hill · 22.0%, 63.0%")))
        self.assertEqual(quests, (("The Night Watch", "Level 22 · Duskwood · Tracked\nSkeletal Warriors · 4/8"),
                                  ("Deliver the Letter", "Focused · Ready to turn in")))
        self.assertEqual(len(party), 2)
        self.assertEqual(self.companion.poll(), (status, settled))

        self.append(document(10, {"type": "quests", "q": {"list": []}})
                    + document(11, {"type": "party", "p": {"m": []}})
                    + document(12, {"type": "character", "c": {"xp": {"show": False}}}))
        status, settled = self.companion.poll()
        character, party, quests = settled.character, settled.party, settled.quests
        self.assertIn("Sequence gaps: 1", status)
        self.assertNotIn("Experience", dict(character))
        self.assertEqual(party, (("No party members", ""),))
        self.assertEqual(quests, (("No quests in the quest log", ""),))

    def test_logout_and_new_session_clear_old_panes(self):
        self.append(document(1, PLAYER) + document(2, PARTY) + document(3, QUESTS))
        self.assertIn("Élodie", dict(self.companion.poll()[1].character))
        self.append(document(4, {"type": "bye"}) + document(5, {"type": "cap"}))
        status, frame = self.companion.poll()
        self.assertIn("Logged out", status)
        self.assertFalse(frame.in_world)
        self.assertEqual(frame.character, (("Waiting for game data", ""),))
        self.assertIsNone(frame.focused_quest)
        self.assertFalse(frame.party_visible)
        self.append(document(1, {"type": "hello"}) + document(2, PLAYER))
        self.assertIn("Élodie", dict(self.companion.poll()[1].character))

    def test_truncate_regrow_replace_and_missing_log_reset_state(self):
        self.append(document(1, PARTY) + frame(2, b'{"old":', 1, 2))
        self.assertIn("Alyssa", dict(self.companion.poll()[1].party))

        self.log.write_bytes(b"new game\n" * 100 + document(1, PLAYER))
        _, snapshot = self.companion.poll()
        self.assertIn("Élodie", dict(snapshot.character))
        self.assertNotIn("Alyssa", dict(snapshot.party))

        replacement = self.log.with_suffix(".next")
        replacement.write_bytes(document(1, QUESTS))
        replacement.replace(self.log)
        _, snapshot = self.companion.poll()
        self.assertIn("The Night Watch", dict(snapshot.quests))
        self.assertNotIn("Élodie", dict(snapshot.character))
        self.log.unlink()
        self.assertIn("Waiting for WoW to create", self.companion.poll()[0])
        self.assertNotIn("The Night Watch", dict(self.companion.poll()[1].quests))

    def test_idle_poll_skips_reopen_but_reads_append_and_same_size_rewrite(self):
        first = document(1, PLAYER)
        self.log.write_bytes(first)
        initial = self.companion.poll()
        with patch("armada.companion.os.open", wraps=os.open) as open_log:
            self.assertEqual(self.companion.poll(), initial)
            open_log.assert_not_called()

        replacement = first.replace("Élodie".encode(), "Andréa".encode())
        self.assertEqual(len(first), len(replacement))
        timestamps = self.log.stat()
        self.log.write_bytes(replacement)
        os.utime(self.log, ns=(timestamps.st_atime_ns, timestamps.st_mtime_ns))
        self.assertIn("Andréa", dict(self.companion.poll()[1].character))
        self.append(document(2, QUESTS))
        self.assertIn("The Night Watch", dict(self.companion.poll()[1].quests))

    def test_idle_anchor_is_rechecked_when_filesystem_timestamps_do_not_change(self):
        first = document(1, PLAYER)
        self.log.write_bytes(first)
        with patch("armada.companion.monotonic", return_value=10.) as clock:
            initial = self.companion.poll()
            before = self.log.stat()
            self.log.write_bytes(first.replace("Élodie".encode(), "Andréa".encode()))
            with patch("armada.companion.os.stat", return_value=before):
                self.assertEqual(self.companion.poll(), initial)
                clock.return_value = 12.
                self.assertIn("Andréa", dict(self.companion.poll()[1].character))

    def test_backlog_starts_at_line_boundary_and_read_work_is_bounded(self):
        with self.log.open("wb") as stream:
            stream.write(document(1, PARTY))
            stream.seek(512)
            stream.write(b"engine prefix" + document(2, PARTY))
            stream.write(document(3, PLAYER))
            stream.seek(530 + READ_BYTES)
            stream.write(b"\n" + document(4, QUESTS))
            stream.truncate(530 + BACKLOG_BYTES)
        _, frame = self.companion.poll()
        self.assertIn("Élodie", dict(frame.character))
        self.assertNotIn("Alyssa", dict(frame.party))
        self.assertNotIn("The Night Watch", dict(frame.quests))
        self.assertIn("The Night Watch", dict(self.companion.poll()[1].quests))

    def test_home_updates_from_layout_state_and_chat_deltas(self):
        docs = [PLAYER, PARTY, QUESTS,
                {"type": "chat", "chat": {"s": 1, "lines": [{"i": 4, "ch": "party", "text": "Meet at the inn"}]}},
                {"type": "full", "map": {"mapID": 47, "x": .2, "y": .6, "zone": "Duskwood", "facing": .5,
                                            "cont": 0, "wx": -103, "wy": 205,
                                            "rect": {"c": 0, "t": 300, "b": 100, "l": 400, "r": 200},
                                            "pois": [{"x": .21, "y": .63}]},
                 "bags": {"money": 13421, "free": 10, "total": 26, "items": [{"name": "Linen Cloth", "count": 7}]},
                 "actionbar": {"hud": {"ok": True, "L": {"n": [{"p": 5, "k": "fixed", "fx": "interact", "i": 111}],
                                                          "lt": [{"p": 2, "k": "spell", "n": "Heal", "i": 222}]}}}},
                {"type": "full", "actionbar": {"hudS": {"c": True, "aa": False, "g": 100,
                                                          "L": {"lt": [{"p": 2, "r": 0}]}, "F": {"n5": {"i": 333, "e": 1}},
                                                          "cs": {"s": 99, "e": 102, "nm": "Heal", "k": "c"}}}},
                {"type": "character", "c": {"xp": {"show": True, "cur": 20, "max": 100, "rest": 15},
                                             "watch": {"r": 5, "bar": {"p": True, "cur": 40, "max": 80}}}},
                {"type": "padmap", "m": {"dpad": {"on": True, "d": {"1": "map", "2": "radial", "3": "chat", "4": "home"}}}}]
        self.append(b"".join(document(i, doc) for i, doc in enumerate(docs, 1)))
        _, frame = self.companion.poll()
        self.assertTrue(frame.hud_live)
        self.assertTrue(frame.party_visible)
        self.assertEqual(frame.chat, (("party", "Meet at the inn"),))
        self.assertEqual(frame.focused_quest[0], "Deliver the Letter")
        self.assertEqual(frame.place.markers, (("pois", .21, .63),))
        self.assertEqual(frame.place.position, (.2, .6))
        self.assertEqual(frame.place.world, (0, -103, 205))
        self.assertEqual(frame.toolbar, ("map", "radial", "chat", "home"))
        self.assertEqual(frame.copper, 13421)
        self.assertEqual(frame.bag_space, (16, 26))
        self.assertEqual(frame.bags, (("Linen Cloth", "7"),))
        self.assertEqual([(track.kind, track.fill, track.rested) for track in frame.tracks],
                         [("green", .5, 0.), ("xp", .2, .35)])
        actions = dict(frame.layers)
        self.assertEqual(actions["n"][0].icon, 333)
        self.assertEqual(actions["lt"][0].appearance, "range")
        self.assertEqual(frame.cast.name, "Heal")
        self.assertFalse(frame.fight)
        self.append(document(9, {"type": "full", "actionbar": {"hudS": {"c": True, "aa": True}}})
                    + document(10, {"type": "pos", "map": {"mapID": 47, "x": .25, "y": .75}})
                    + document(11, docs[3]))
        _, frame = self.companion.poll()
        self.assertTrue(frame.fight)
        self.assertIsNone(frame.cast)
        self.assertEqual(frame.place.position, (.25, .75))
        self.assertEqual(frame.place.world, (0, 150, 350))
        self.assertEqual(frame.place.markers, (("pois", .21, .63),))
        self.assertEqual(len(frame.chat), 1)
        self.append(document(12, {"type": "chat", "chat": {"s": 2, "lines": []}})
                    + document(13, {"type": "pos", "map": {"mapID": 49, "zone": "Redridge Mountains"}}))
        _, frame = self.companion.poll()
        self.assertFalse(frame.chat)
        self.assertFalse(frame.place.markers)
        self.assertIsNone(frame.place.position)
        self.assertIsNone(frame.place.world)

    def test_live_hotbar_follows_trigger_changes_without_a_new_layout(self):
        layout = {layer: [{"p": 5, "k": "spell", "n": name}]
                  for layer, name in (("n", "Smite"), ("lt", "Heal"), ("rt", "Renew"), ("lr", "Fade"))}
        bar = {"hud": {"ok": True, "L": layout}, "hudS": {"c": True, "aa": True}}
        self.append(document(1, {"type": "full", "actionbar": bar}))
        _, frame = self.companion.poll()
        self.assertEqual(frame.controller_band(0).actions[0].name, "Smite")

        changes = (("lt", "Heal"), ("lr", "Fade"), ("rt", "Renew"), ("n", "Smite"),
                   ("lt", "Heal"), ([], "Heal"))
        for seq, (layer, expected) in enumerate(changes, 2):
            self.append(document(seq, {"type": "full", "actionbar": {"activeLayer": layer}}))
            _, frame = self.companion.poll()
            with self.subTest(layer=layer):
                band = frame.controller_band(0)
                self.assertEqual(band.actions[0].name, expected)
                self.assertTrue(band.fight)

        self.append(document(8, {"type": "hello"}) + document(9, {"type": "full", "actionbar": bar}))
        _, frame = self.companion.poll()
        self.assertEqual(frame.controller_band(0).actions[0].name, "Smite")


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
    def test_only_visible_hud_changes_invalidate_the_controller_band(self):
        import gi

        gi.require_version("Gtk", "4.0")
        from gi.repository import Gtk
        from armada.companion_home import HomeView

        initial = HomeFrame(in_world=True, hud_live=True)
        view = HomeView(initial, Gtk.DropDown(), Path("/game/_forever_/Logs/General.log"))
        with (patch("armada.companion_home.datetime") as clock,
              patch("armada.companion_home.monotonic", return_value=1.) as now,
              patch.object(view.band_controls, "queue_draw") as redraw_controls,
              patch.object(view.cast, "queue_draw") as redraw_cast):
            clock.now.return_value = datetime(2026, 12, 5, 12, 0)
            view.refresh("Playing", initial)
            redraw_controls.reset_mock()
            redraw_cast.reset_mock()

            walking = replace(initial, place=MapState(zone="Duskwood"), chat=(("guild", "Hello"),))
            view.refresh("Playing", walking)
            self.assertEqual(view.zone.get_label(), "Duskwood")
            self.assertEqual(view.chat.get_first_child().get_text(), "Hello")
            redraw_controls.assert_not_called()
            redraw_cast.assert_not_called()

            casting = replace(walking, cast=Cast("Heal", False, 2., 3.))
            view.refresh("Playing", casting)
            view.refresh("Playing", casting)
            redraw_cast.assert_called_once_with()
            redraw_controls.assert_not_called()
            now.return_value = 4.
            view.refresh("Playing", casting)
            view.refresh("Playing", casting)
            self.assertEqual(redraw_cast.call_count, 2)
            redraw_controls.assert_not_called()

            view.refresh("Playing", replace(walking, toolbar=("map",)))
            redraw_controls.assert_called_once_with()
            self.assertEqual(redraw_cast.call_count, 2)

    def test_real_window_refresh_and_display_choice(self):
        with TemporaryDirectory() as tmp:
            log = Path(tmp) / "General.log"
            app = create_application(log, "lower")
            from gi.repository import GLib, Gtk

            monitor_count = int(os.environ["ARMADA_GTK_SMOKE"])
            watch, letter = QUESTS["q"]["list"]
            focused = {**letter, "obj": [{"t": "Letter delivered 1/1", "have": 1, "need": 1, "f": True}]}
            quests = {"type": "quests", "q": {"list": [watch, focused]}}
            game_log = document(1, PLAYER) + document(2, PARTY) + document(3, quests)
            game_log += document(4, {"type": "chat", "chat": {"s": 1, "lines": [{"i": 1, "ch": "guild", "text": "Hello <guild>"}]}})
            expected_displays = ["lower", "upper", "windowed"] if monitor_count == 2 else ["windowed"]
            confirmed = []
            actual = []
            workflow = []

            def descendants(widget):
                yield widget
                child = widget.get_first_child()
                while child is not None:
                    yield from descendants(child)
                    child = child.get_next_sibling()

            def inspect():
                window = app.get_active_window()
                widgets = list(descendants(window))
                visible_labels = {w.get_text() for w in widgets if isinstance(w, Gtk.Label) and w.get_mapped()}
                buttons = {w.get_tooltip_text(): w for w in widgets if isinstance(w, Gtk.Button)}
                gdk = window.get_display()
                model = gdk.get_monitors()
                monitors = [model.get_item(i) for i in range(model.get_n_items())]
                selected = gdk.get_monitor_at_surface(window.get_surface())
                index = next((i for i, monitor in enumerate(monitors) if monitor == selected), None)
                display = expected_displays[len(confirmed)]
                target = monitor_index([m.get_geometry() for m in monitors], display)
                fullscreen = window.is_fullscreen()
                actual[:] = [fullscreen, len(monitors), index, visible_labels]
                if not workflow and "Waiting for the world." in visible_labels:
                    workflow.append(("waiting", buttons["Open the DS Forever keyboard"].get_sensitive()))
                    buttons["Menu"].emit("clicked")
                    return GLib.SOURCE_CONTINUE
                if (len(monitors) != monitor_count or "Settings" not in visible_labels
                        or fullscreen != (display != "windowed") or (target is not None and index != target)):
                    return GLib.SOURCE_CONTINUE
                confirmed.append(display)
                if len(confirmed) == len(expected_displays):
                    buttons["Back to Home"].emit("clicked")
                    log.write_bytes(game_log)
                    return GLib.SOURCE_REMOVE
                selector = next(w for w in widgets if isinstance(w, Gtk.DropDown))
                selector.set_selected(0 if display == "lower" else 2)
                return GLib.SOURCE_CONTINUE

            def inspect_world():
                if len(confirmed) != len(expected_displays):
                    return GLib.SOURCE_CONTINUE
                window = app.get_active_window()
                widgets = list(descendants(window))
                labels = {w.get_text() for w in widgets if isinstance(w, Gtk.Label) and w.get_mapped()}
                controls = {w.get_tooltip_text(): w for w in widgets if isinstance(w, Gtk.Button) and w.get_mapped()}
                stage = len(workflow)
                if stage == 1 and {"Élodie", "Alyssa", "Hello <guild>", "!   Deliver the Letter", "Duskwood"} <= labels:
                    disc = controls["Home"]
                    fits = abs(disc.get_width() - disc.get_height()) <= 4 and disc.get_width() < window.get_width() / 4
                    spellbook = controls["Spellbook"].get_sensitive()
                    quest_status = "Ready to turn in\n•  Letter delivered 1/1" in labels
                    workflow.append(("home", fits and spellbook and quest_status))
                    controls["Quests"].emit("clicked")
                elif stage == 2 and "The Night Watch" in labels and "Hello <guild>" not in labels:
                    workflow.append(("quests", True))
                    controls["Home"].emit("clicked")
                elif stage == 3 and "Hello <guild>" in labels:
                    workflow.append(("return", True))
                    with log.open("ab") as stream:
                        stream.write(document(5, {"type": "bye"}))
                elif stage == 4 and "Waiting for the world." in labels and "Alyssa" not in labels:
                    workflow.append(("logout", True))
                    window.close()
                    return GLib.SOURCE_REMOVE
                return GLib.SOURCE_CONTINUE

            timeout = GLib.timeout_add(5000, app.quit)
            check = GLib.timeout_add(100, inspect)
            check_world = GLib.timeout_add(100, inspect_world)
            self.assertEqual(app.run([]), 0)
            context = GLib.MainContext.default()
            for source in (timeout, check, check_world):
                if pending := context.find_source_by_id(source):
                    pending.destroy()
            self.assertEqual(confirmed, expected_displays, actual)
            self.assertEqual(workflow, [(stage, True) for stage in ("waiting", "home", "quests", "return", "logout")])
            self.assertIsNone(app.get_active_window())


if __name__ == "__main__":
    unittest.main()
