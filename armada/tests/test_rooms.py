import json
import os
import unittest

from armada.companion import WcbAssembler
from armada.rooms import RoomStore, open_room


class RoomTests(unittest.TestCase):
    def setUp(self):
        self.store = RoomStore()

    def room(self, key):
        return self.store.snapshot()[key]

    def sections(self, key):
        return {section.key: section for section in self.room(key).sections}

    def titles(self, key, section):
        return [row.title for row in self.sections(key)[section].rows]

    def test_fragmented_spellbook_keeps_visible_skill_lines_in_game_order(self):
        doc = {"type": "spells", "v": "s18", "s": {
            "lvl": 12, "pas": True, "ranks": False,
            "lines": [{"k": 1, "n": "General"}, {"k": 2, "n": "Hidden", "hide": True},
                      {"k": 3, "n": "Arcane", "i": 135932}, {"k": 100, "n": "Professions", "prof": True}],
            "items": [{"n": "Arcane Shot", "ln": 3, "t": 1, "i": 134400, "sub": "Rank 2",
                       "d": "|cffffffffDeal damage.|r"},
                      {"n": "Arcane Shot", "ln": 3, "t": 1, "low": True},
                      {"n": "Aspect of the Hawk", "ln": 3, "t": 1, "fm": True},
                      {"n": "Aspects", "ln": 3, "t": 4},
                      {"n": "Training", "ln": 3, "t": 2, "lvl": 12},
                      {"n": "Later spell", "ln": 3, "t": 2, "lvl": 14},
                      {"n": "Passive", "ln": 1, "t": 1, "pas": True},
                      {"n": "Smelting", "ln": 100, "t": 1, "pf": "Mining"}],
            "pet": {"book": True, "n": "Pet", "items": [{"n": "Bite", "t": 1},
                                                         {"n": "Follow", "t": 3, "cmd": True}]},
        }}
        payload = json.dumps(doc, ensure_ascii=False).encode()
        parts = (payload[:79], payload[79:])
        assembler = WcbAssembler()
        for index, part in enumerate(parts, 1):
            for decoded in assembler.feed(f"[N][Lua] WCB1|{index}|{index}/2|".encode() + part + b"\n"):
                self.store.accept(decoded)
        sections = self.sections("spellbook")
        self.assertEqual(list(sections), ["line:1", "line:3", "line:100", "pet"])
        self.assertFalse(sections["line:1"].rows)
        self.assertEqual(sections["line:3"].icon, 135932)
        self.assertEqual(self.titles("spellbook", "line:3"),
                         ["Arcane Shot", "Aspect of the Hawk", "Training", "Later spell"])
        shot, _, training, later = sections["line:3"].rows
        self.assertEqual((shot.subtitle, shot.detail, shot.icon), ("Rank 2", "Deal damage.", 134400))
        self.assertEqual(training.subtitle, "See your trainer")
        self.assertEqual(later.subtitle, "Available at level 14")
        self.assertEqual(self.titles("spellbook", "line:100"), ["Smelting"])
        self.assertEqual(self.titles("spellbook", "pet"), ["Bite", "Follow"])
        doc["s"]["pet"]["book"] = False
        self.store.accept(doc)
        self.assertNotIn("pet", self.sections("spellbook"))

    def test_talent_detail_is_joined_by_node_and_school_then_cleared(self):
        tree = {"kind": "class", "use": True, "cfg": 70, "tree": 1, "g": 1,
                "groups": [{"id": 1310, "n": "Holy"}, {"id": 1320, "n": "Protection"}],
                "pool": {"have": 0, "spent": 3},
                "nodes": [{"id": 100, "g": 2, "c": 0, "r": 1, "n": "Shield", "st": "locked", "rk": 0, "max": 3},
                          {"id": 99, "g": 2, "c": 2, "r": 0, "n": "Toughness", "pend": "+", "rk": 1, "max": 3,
                           "to": [100, False, "not a node"]}]}
        self.store.accept({"type": "talents", "t": tree})
        self.assertEqual(self.titles("talents", "school:2"), ["Toughness", "Shield"])
        self.assertIn("Unspent points: 0", self.room("talents").message)
        self.assertEqual(self.sections("talents")["school:1"].message, "No talents in this school.")
        self.assertFalse(self.sections("talents")["school:2"].message)
        toughness, shield = self.sections("talents")["school:2"].rows
        self.assertEqual((toughness.position, toughness.links, shield.position), ((0, 2), ("100",), (1, 0)))
        detail = {"id": 100, "d": "Current rank", "dn": "Next", "req": [{"t": "Requires level 20"}]}
        self.store.accept({"type": "talentsel", "sch": 1, "sel": detail})
        self.assertFalse(self.sections("talents")["school:2"].rows[1].highlighted)
        self.store.accept({"type": "talentsel", "sch": 2, "sel": detail})
        shield = self.sections("talents")["school:2"].rows[1]
        self.assertTrue(shield.highlighted)
        self.assertEqual(shield.detail, "Current rank\nNext rank: Next\nRequires level 20 (unmet)")
        self.store.accept({"type": "talentsel", "sch": 2, "sel": {"none": True}})
        self.assertFalse(self.sections("talents")["school:2"].rows[1].detail)
        self.store.accept({"type": "talentsel", "sch": 2, "sel": detail})
        self.store.accept({"type": "talents", "t": {**tree, "cfg": 71}})
        self.assertFalse(self.sections("talents")["school:2"].rows[1].detail)
        self.store.accept({"type": "talents", "t": {"kind": "class", "use": False, "unlock": 9}})
        self.assertEqual(self.room("talents").message, "Talents unlock at level 9.")
        self.assertTrue(self.room("talents").locked)
        self.assertFalse(self.room("talents").sections)

    def test_professions_join_recipe_first_only_to_matching_open_book(self):
        overview = {"who": "Jules-Realm", "list": [{"id": 164, "name": "Blacksmithing", "rank": 85, "max": 150, "pos": 2}],
                    "open": 164, "sel": 9}
        book = {"who": "Jules-Realm", "id": 164, "name": "Blacksmithing", "cats": [{"id": 1, "name": "Armor"}],
                "r": [{"id": 9, "cat": 1, "name": "Copper Bracers", "n": 0,
                       "reag": [{"item": 2840, "name": "Copper Bar", "need": 2}, {"cur": 5, "need": 1}]}]}
        self.store.accept({"type": "profrec", "p": book})
        self.assertFalse(self.room("professions").sections)
        self.store.accept({"type": "prof", "p": overview})
        self.assertEqual(self.sections("professions")["overview"].rows[0].slot, 2)
        row = self.sections("professions")["recipes"].rows[0]
        self.assertEqual(row.title, "Copper Bracers")
        self.assertEqual(row.subtitle, "Armor · Craftable: 0")
        self.assertEqual(row.detail, "Reagents: 2 × Copper Bar, 1 × Currency 5")
        self.assertTrue(row.highlighted)
        self.store.accept({"type": "prof", "p": {**overview, "who": "Different-Realm"}})
        self.assertNotIn("recipes", self.sections("professions"))
        self.store.accept({"type": "profrec", "p": {**book, "foreign": True}})
        self.store.accept({"type": "prof", "p": {**overview, "foreign": True}})
        self.assertIn("Foreign recipe book", self.sections("professions")["recipes"].message)
        self.store.accept({"type": "prof", "p": {**overview, "open": None, "foreign": False}})
        self.store.accept({"type": "prof", "p": {**overview, "foreign": True}})
        self.assertNotIn("recipes", self.sections("professions"))

    def test_group_finder_names_results_when_catalogue_arrives_later(self):
        self.store.accept({"type": "gf", "g": {
            "on": True, "me": {"on": True, "acts": [22]}, "draft": {"acts": [23]},
            "search": {"st": "done", "total": 51, "res": [{"id": 7, "n": 2, "note": True,
                                                           "acts": [22], "mem": [{"n": "Val"}]}]},
            "who": {"total": 1, "list": [{"n": "Tän", "lvl": 12, "cn": "Druid"}]},
        }})
        browse = self.sections("groupfinder")["browse"]
        self.assertEqual(browse.message, "Showing 1 of 51 results.")
        self.assertEqual(browse.rows[0].detail, "Activity 22\nVal")
        self.store.accept({"type": "gfcat", "c": {"cats": [{"id": 3, "n": "Dungeons", "acts": [
            {"id": 22, "n": "Ragefire Chasm"}, {"id": 23, "n": "Wailing Caverns", "sv": True}]}]}})
        sections = self.sections("groupfinder")
        self.assertEqual(sections["browse"].rows[0].detail, "Ragefire Chasm\nVal")
        self.assertIn("Draft: Wailing Caverns", sections["listing"].message)
        self.assertEqual(sections["who"].rows[0].title, "Tän")
        self.store.accept({"type": "gf", "g": {"on": False, "search": {"res": []}, "who": {"none": True}}})
        self.assertFalse(self.sections("groupfinder")["browse"].rows)
        self.assertIn("disabled", self.room("groupfinder").message)
        self.assertTrue(self.sections("groupfinder")["browse"].locked)
        self.assertTrue(self.sections("groupfinder")["listing"].locked)
        self.assertFalse(self.sections("groupfinder")["who"].locked)

    def test_waiting_and_no_data_are_distinct_from_game_locks(self):
        self.store.accept({"type": "gfcat", "c": {"cats": []}})
        self.assertFalse(self.sections("groupfinder")["listing"].locked)
        self.assertFalse(self.room("talents").locked)
        self.assertFalse(self.room("macros").locked)
        self.store.accept({"type": "gf", "g": {"can": False, "cannot": "LEVEL_TOO_LOW"}})
        self.assertTrue(self.sections("groupfinder")["listing"].locked)
        self.store.accept({"type": "gf", "g": {"on": True}})
        self.assertFalse(self.sections("groupfinder")["listing"].locked)
        self.assertEqual(self.sections("groupfinder")["who"].message, "WoW has not sent the Who list.")
        self.store.accept({"type": "macros", "m": {"ready": False}})
        self.assertFalse(self.room("macros").locked)
        self.store.accept({"type": "macros", "m": {"off": True}})
        self.assertTrue(self.room("macros").locked)

    def test_social_refreshes_parts_independently_and_clears_hidden_roster(self):
        self.store.accept({"type": "social", "k": "friends", "s": {
            "bn": [{"tag": "Sora#1234", "on": True, "char": "Sora", "realm": "Realm"}],
            "list": [{"n": "Tess", "on": False}],
        }})
        self.store.accept({"type": "social", "k": "guild", "s": {
            "inGuild": True, "list": [{"n": "Val", "rank": "Officer"}], "motd": "Welcome",
        }})
        self.store.accept({"type": "social", "k": "group", "s": {"kind": "none"}})
        self.assertEqual(self.titles("social", "friends"), ["Sora#1234", "Tess"])
        offline = self.sections("social")["friends"].rows[1]
        self.assertEqual((offline.subtitle, offline.status), ("Offline", "Offline"))
        self.assertEqual(self.titles("social", "guild"), ["Val"])
        self.store.accept({"type": "social", "k": "guild", "s": {"inGuild": True, "hidden": True}})
        self.assertFalse(self.sections("social")["guild"].rows)
        self.assertIn("hiding", self.sections("social")["guild"].message)
        self.assertIn("not in a party", self.sections("social")["group"].message)
        self.assertEqual(self.titles("social", "friends"), ["Sora#1234", "Tess"])
        self.store.accept({"type": "social", "k": "friends", "s": {"list": [], "bn": []}})
        self.assertFalse(self.sections("social")["friends"].rows)

    def test_macros_only_show_sent_tab_page_and_selected_body(self):
        self.store.accept({"type": "macros", "m": {
            "ready": True, "tab": "c", "me": "Chloé", "page": 2, "pages": 3, "cur": 1,
            "cnt": {"c": {"n": 50, "max": 60}, "g": {"n": 3, "max": 120}},
            "cells": [{"n": "Duplicate"}, {"n": "Duplicate", "lk": True}, {"plus": True}],
            "mac": {"n": "Duplicate", "lk": True, "lines": ["#showtooltip", "", "  /say |rHello"]},
        }})
        sections = self.sections("macros")
        self.assertFalse(sections["g"].rows)
        self.assertIn("has not sent", sections["g"].message)
        self.assertEqual(sections["c"].title, "Chloé")
        self.assertIn("WoW page 2 of 3", sections["c"].message)
        self.assertEqual((sections["g"].new_slot, sections["c"].new_slot, sections["c"].page), (None, 2, 2))
        first, second = sections["c"].rows
        self.assertEqual((first.slot, second.slot), (0, 1))
        self.assertFalse(first.detail)
        self.assertTrue(second.highlighted)
        self.assertEqual(second.subtitle, "Locked")
        self.assertEqual(second.detail, "#showtooltip\n\n  /say |rHello")
        self.store.accept({"type": "macros", "m": {"tab": "c", "off": True}})
        self.assertFalse(self.room("macros").sections)
        self.assertIn("disabled", self.room("macros").message)

    def test_malformed_documents_do_not_poison_state_and_snapshots_do_not_mutate(self):
        good = {"type": "spells", "s": {"lines": [{"k": 1, "n": "General"}], "items": [
            {"ln": 1, "n": "Ready\x00\ud800", "t": 1, "i": False}, None,
            {"ln": 1, "n": "\x01", "t": 1}, {"ln": [], "n": "Bad line"},
        ]}}
        self.store.accept(good)
        previous = self.store.snapshot()
        for garbage in (None, [], {"type": []}, {"type": "spells", "s": "\x03"},
                        {"type": "spells", "s": {"lines": "bad"}},
                        {"type": "gfcat", "c": {"cats": {"a": 1}}}):
            self.assertIsNone(self.store.accept(garbage))
        good["s"]["items"][0]["n"] = "Changed in place"
        self.assertEqual(self.titles("spellbook", "line:1"), ["Ready"])
        self.assertIsNone(self.sections("spellbook")["line:1"].rows[0].icon)
        self.assertEqual(previous, self.store.snapshot())
        with self.assertRaises(TypeError):
            previous["spellbook"] = None
        self.store.accept({"type": "bye"})
        self.store.accept(good)
        self.assertFalse(self.room("spellbook").sections)
        self.store.accept({"type": "hello"})
        self.store.accept(good)
        self.assertEqual(self.titles("spellbook", "line:1"), ["Changed in place"])
        self.store.clear()
        self.assertFalse(self.room("spellbook").sections)
        self.assertEqual(previous["spellbook"].sections[0].rows[0].title, "Ready")


@unittest.skipUnless(os.environ.get("ARMADA_ROOM_GTK_SMOKE") == "1", "requires a GTK display")
class GtkRoomTests(unittest.TestCase):
    def test_widgets_show_received_data_and_keep_local_tab_selection(self):
        store = RoomStore()
        for doc in (
            {"type": "spells", "s": {"lines": [{"k": 1, "n": "General"}, {"k": 2, "n": "Arcane"}],
                                      "items": [{"ln": 2, "n": "Blink", "t": 1, "d": "Teleport forward."}]}},
            {"type": "talents", "t": {"kind": "class", "use": False, "unlock": 10}},
            {"type": "prof", "p": {"list": [{"id": 1, "name": "Fishing"}]}},
            {"type": "gfcat", "c": {"cats": [{"id": 1, "n": "Dungeons"}]}},
            {"type": "social", "k": "friends", "s": {"list": [{"n": "Jules"}], "bn": []}},
            {"type": "macros", "m": {"tab": "c", "ready": True, "cnt": {}, "cells": []}},
        ):
            store.accept(doc)
        widgets = {key: open_room(key.title(), key) for key in store.snapshot()}
        from gi.repository import GLib, Gtk

        def descendants(widget):
            yield widget
            child = widget.get_first_child()
            while child is not None:
                yield from descendants(child)
                child = child.get_next_sibling()

        def labels(widget, *, mapped=False):
            return {label.get_text() for label in descendants(widget)
                    if isinstance(label, Gtk.Label) and (not mapped or label.get_mapped())}

        stack = Gtk.Stack()
        window = Gtk.Window(child=stack)
        try:
            for key, widget in widgets.items():
                widget.update(store.snapshot())
                stack.add_named(widget, key)
            window.present()
            for key, expected in {"spellbook": "Blink", "talents": "Talents unlock at level 10.",
                                  "professions": "Fishing", "groupfinder": "Dungeons",
                                  "social": "Jules", "macros": "Character"}.items():
                stack.set_visible_child_name(key)
                self.assertIn(expected, labels(widgets[key]))
            notebook = next(w for w in descendants(widgets["spellbook"]) if isinstance(w, Gtk.Notebook))
            stack.set_visible_child_name("spellbook")
            notebook.set_current_page(1)
            self.assertIn("Teleport forward.", labels(widgets["spellbook"], mapped=True))
            store.accept({"type": "spells", "s": {"lines": [{"k": 1, "n": "General"}, {"k": 2, "n": "Arcane"}],
                                                   "items": [{"ln": 2, "n": "Teleport", "t": 1, "d": "Travel."},
                                                             {"ln": 2, "n": "Conjure Food", "t": 1, "d": "Create food."}]}})
            widgets["spellbook"].update(store.snapshot())
            self.assertEqual(notebook.get_current_page(), 1)
            self.assertNotIn("Blink", labels(widgets["spellbook"]))
            button = next(w for w in descendants(notebook.get_nth_page(1))
                          if isinstance(w, Gtk.Button) and w.get_tooltip_text() == "Conjure Food")
            button.grab_focus()
            button.emit("clicked")
            self.assertTrue(button.get_active())
            self.assertIn("Create food.", labels(widgets["spellbook"], mapped=True))
            store.accept({"type": "spells", "s": {"lines": [{"k": 1, "n": "General"}, {"k": 2, "n": "Arcane"}],
                                                   "items": [{"ln": 2, "n": "Teleport", "t": 1, "d": "Travel."},
                                                             {"ln": 2, "n": "Conjure Food", "t": 1, "d": "New food."}]}})
            widgets["spellbook"].update(store.snapshot())
            self.assertEqual(window.get_focus().get_tooltip_text(), "Conjure Food")
            self.assertIn("New food.", labels(widgets["spellbook"], mapped=True))
            context = GLib.MainContext.default()
            for _ in range(100):
                if not context.iteration(False):
                    break
        finally:
            window.destroy()


if __name__ == "__main__":
    unittest.main()
