import json
import os
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest

from armada.companion import Companion


DOCUMENTS = (
    {"type": "full", "player": {"name": "Proofrunner", "level": 12, "class": "Priest"},
     "actionbar": {"activeLayer": "lt", "hud": {"ok": True, "L": {
         "n": [{"p": 5, "k": "fixed", "fx": "interact"}],
         "lt": [{"p": 1, "k": "spell", "n": "Shield", "i": 135940}],
         "rt": [{"p": 1, "k": "spell", "n": "Smite", "i": 135924}],
     }}},
     "bags": {"equipped": {"rangedShown": False, "ilvl": 9.25, "slots": [
         {"slot": 1, "name": "Head"},
         {"slot": 16, "name": "Main Hand", "id": 35, "item": "Bent Staff", "quality": 1, "icon": 135145,
          "tip": [{"t": "Two-Hand", "r": "Staff"}], "dur": 98},
     ]}}},
    {"type": "padmap", "m": {"sets": [{"set": 1, "slots": [
        {"pos": 1, "kind": "combat", "c": {"n": "Shadow Word: Pain", "i": 136207},
         "o": {"n": "Renew", "i": 135953}, "hc": {"n": "Fade", "i": 135994}},
        {"pos": 5, "kind": "fixed", "n": "Interact"},
    ]}]}},
    {"type": "partycfg", "c": {"slots": {"a": {"id": 2061, "n": "Flash Heal", "i": 135907, "k": True}}}},
    {"type": "castbar", "e": [{"s": 1, "id": 35, "k": "item", "n": "Healing Potion", "i": 134829}],
     "f": [], "p": [], "fl": 1, "pl": 1},
    {"type": "sradial", "r": {"list": [
        {"u": 1, "items": [{"id": 586, "n": "Fade", "i": 135994}]},
        {"u": 2, "ic": 135953, "items": [{"id": 139, "n": "Renew", "i": 135940}]},
    ]}},
    {"type": "character", "c": {
        "who": {"name": "Proofrunner", "lvl": 12, "clsFile": "PRIEST", "line": "Level 12 Priest", "faction": "Alliance"},
        "xp": {"show": True, "cur": 20, "max": 100},
        "st": [{"h": "General", "r": [{"k": "HEALTH", "l": "Health", "v": "415"},
                                     {"k": "MANA", "l": "Mana", "v": "\u0001"}]}],
        "rep": [{"n": "Stormwind", "bar": {"st": "Friendly", "p": "50 / 6000", "cur": 50, "max": 6000}}],
        "sk": [{"n": "Tailoring", "rank": 23, "max": 75, "bt": "23 / 75"}],
        "cur": [{"n": "Marks of Honor", "q": 2, "icon": 135884}],
        "sx": [{"n": "Combat", "h": True, "d": 0}, {"n": "Creatures killed", "v": "123", "d": 1}],
    }},
    {"type": "pvp", "pvp": {"rank": {"ok": True, "level": 2, "lines": {"rank": "Corporal"}},
                            "honor": {"hkToday": 1}}},
    {"type": "character", "c": {"xp": {"show": True, "cur": 30, "max": 100}}},
)


class RoomFixtureTest(unittest.TestCase):
    def setUp(self):
        directory = TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.log = Path(directory.name) / "General.log"
        self.write(1, *DOCUMENTS)
        self.companion = Companion(self.log)
        self.frame = self.companion.poll()[1]

    def write(self, start, *docs):
        with self.log.open("a") as stream:
            for seq, doc in enumerate(docs, start):
                stream.write(f"\n[N][Lua] WCB1|{seq}|1/1|{json.dumps(doc)}\n")

    def test_stream_keeps_partial_updates_and_clears_on_logout(self):
        frame = self.frame
        self.assertEqual(frame.active_layer, "lt")
        self.assertEqual(dict(frame.normal_assignments)["n"][0].press.name, "Renew")
        self.assertEqual(dict(frame.combat_assignments)["n"][0].hold.name, "Fade")
        self.assertEqual(dict(frame.party_assignments)["n"][1].press.name, "Flash Heal")
        self.assertEqual(frame.cast_belt.base[0].name, "Healing Potion")
        self.assertEqual(frame.cast_belt.combat, (None,) * 8)
        self.assertEqual(frame.spell_radials[0].spells[0].icon, 135994)
        self.assertEqual(frame.equipment.slots[1].details, ("Durability 98%", "Two-Hand · Staff"))
        self.assertEqual(dict(frame.character_tabs)["st"][2].value, "?")
        self.assertEqual(dict(frame.character_tabs)["rep"][0].value, "Friendly · 50 / 6000")
        self.assertEqual(dict(frame.character)["Experience"], "30 / 100")
        self.write(9, {"type": "character", "c": {"rep": False, "sk": []}},
                   {"type": "full", "actionbar": {"activeLayer": "rt"}})
        update = self.companion.poll()[1]
        self.assertEqual(update.equipment, frame.equipment)
        self.assertIsNone(dict(update.character_tabs)["rep"])
        self.assertEqual(dict(update.character_tabs)["sk"], ())
        self.assertEqual(update.active_layer, "rt")

        self.write(11, {"type": "bye"})
        logged_out = self.companion.poll()[1]
        self.assertFalse(logged_out.in_world)
        self.assertIsNone(logged_out.equipment)
        self.assertIsNone(logged_out.spell_radials)
        self.assertFalse(logged_out.combat_assignments)
        self.assertIsNone(logged_out.cast_belt.base)
        self.assertFalse(logged_out.character_tabs)

    @unittest.skipUnless(os.environ.get("DSF_GTK_SMOKE") == "1", "Needs a GTK compositor")
    def test_gtk_room_inspection_and_tabs(self):
        from time import monotonic, sleep

        from armada.character_view import CharacterView
        from armada.companion_home import texture
        from armada.controller_view import ControllerView
        from armada.rendering import GLib, Gtk, pixels

        window = Gtk.Window(default_width=1280, default_height=840, decorated=False)
        self.addCleanup(window.destroy)
        back = []
        evidence = os.environ.get("DSF_ROOM_EVIDENCE")

        def children(widget):
            yield widget
            child = widget.get_first_child()
            while child is not None:
                yield from children(child)
                child = child.get_next_sibling()

        def visible(widget):
            return (child for child in children(widget) if child.get_mapped())

        def button(widget, name):
            found = next((child for child in visible(widget) if isinstance(child, Gtk.Button)
                          and name in (child.get_label(), child.get_tooltip_text())), None)
            self.assertIsNotNone(found, name)
            return found

        def click(widget, name):
            button(widget, name).emit("clicked")

        def check(widget, label, photo=None):
            ctx = GLib.MainContext.default()
            deadline = monotonic() + 2.
            while monotonic() < deadline:
                while ctx.pending():
                    ctx.iteration(False)
                labels = [child.get_label() for child in visible(widget) if isinstance(child, Gtk.Label)]
                if label in labels:
                    snapshot = Gtk.Snapshot.new()
                    window.snapshot_child(widget, snapshot)
                    if node := snapshot.to_node():
                        if evidence and photo:
                            image = window.get_renderer().render_texture(node, None)
                            self.assertTrue(image.save_to_png(str(Path(evidence) / (photo + ".png"))))
                        return
                sleep(.015)
            self.fail(f"{label!r} missing in mapped labels: {labels}")

        pending_icons = {135953, 135940}

        def icon(fid):
            if fid in pending_icons:
                return None
            tint = (fid % 117 + 65, fid % 105 + 45, fid % 69 + 55, 255)
            return pixels(bytes(tint) * (48 * 48), 48, 48)

        controller = ControllerView(texture, icon, lambda: back.append("controller"))
        controller.update(self.frame)
        window.set_child(controller)
        window.present()
        check(controller, "Shield", "controller-live")
        click(controller, "ZR")
        check(controller, "Smite")
        click(controller, "Out of combat")
        check(controller, "Renew", "controller-normal")
        self.assertTrue(any(child.get_tooltip_text() == "Healing Potion" for child in visible(controller)))
        click(controller, "In combat")
        check(controller, "Hold · Fade", "controller-combat")
        click(controller, "Party mode")
        click(controller, "Flash Heal")
        check(controller, "Flash Heal", "controller-party")
        click(controller, "Spell radial")
        check(controller, "Fade", "controller-radial")
        tab = button(controller, "Radial 2")
        self.assertTrue(tab.grab_focus())
        tab.emit("clicked")
        check(controller, "Renew")
        with self.subTest("selecting a radial preserves tab focus"):
            self.assertEqual(window.get_focus(), tab)
            self.assertTrue(tab.get_active())
            tab.emit("clicked")
            self.assertTrue(tab.get_active())

        spell = button(controller, "Renew")
        self.assertTrue(spell.grab_focus())
        self.assertFalse(any(isinstance(child, Gtk.Image) for child in visible(spell)))
        pending_icons.clear()
        controller.refresh_icons()
        with self.subTest("late spell art appears without moving focus"):
            self.assertTrue(any(isinstance(child, Gtk.Image) and child.get_paintable() for child in visible(spell)))
            self.assertEqual(window.get_focus(), spell)
        click(controller, "Back to Home")

        character = CharacterView(texture, icon, lambda: back.append("character"))
        character.update(self.frame)
        window.set_child(character)
        check(character, "Health", "character")
        click(character, "Main Hand · Bent Staff")
        check(character, "Two-Hand · Staff", "character-item")
        self.assertFalse(any(child.get_tooltip_text() == "Ranged · Equipment data unavailable"
                             for child in visible(character)))
        for tab, label in (("Reputation", "Stormwind"), ("Skills", "Tailoring"), ("PvP", "Corporal"),
                           ("Currency", "Marks of Honor"), ("Statistics", "Creatures killed")):
            click(character, tab)
            check(character, label, "character-" + tab.lower())
        click(character, "Back to Home")
        self.assertEqual(back, ["controller", "character"])
