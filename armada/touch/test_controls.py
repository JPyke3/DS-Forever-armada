import json
from datetime import datetime
from pathlib import Path
import shutil
import subprocess
from threading import Event, Thread
import unittest
from unittest.mock import patch

from armada.companion import LogRead
from armada.touch import Action, Controls, Refused


START = datetime(2026, 12, 5, 12).timestamp()
ADDON = Path(__file__).resolve().parents[1] / "assets/addons/WowCompanion"
LUA = r'''
C_Log = {LogMessage = function(line) print("12/5 12:00:01.000  [N][Lua] " .. line) end}
dofile("Safety.lua")
dofile("Sink.lua")
local w = WowCompanion
w.send(w.encode({ type = "hub", hub = {
    boot = 12, typing = false, combat = false, padding = string.rep("x", 1000),
    sw = {row = "uisw", cols = {PLAYER_SHOW = 0, PLAYER_HIDE = 1, TARGET_SHOW = 2, TARGET_HIDE = 3}},
    pad = {v = "pad27", x = 360, y = 12, cw = 6, ch = 2, cols = 40, pw = 960, ph = 540,
           popupTop = 94.9, rows = {uisw = 0}, sizes = {uisw = 40}, off = {uisw = 13.1}}
}}))
'''


def hub():
    return {"type": "hub", "hub": {
        "boot": 12, "typing": False, "combat": False,
        "sw": {"row": "uisw", "cols": {"PLAYER_SHOW": 0, "PLAYER_HIDE": 1, "TARGET_SHOW": 2, "TARGET_HIDE": 3}},
        "pad": {"v": "pad27", "x": 360, "y": 12, "cw": 6, "ch": 2, "cols": 40, "pw": 960, "ph": 540,
                "popupTop": 94.9, "rows": {"uisw": 0}, "sizes": {"uisw": 40}},
    }}


def layout_hub(*, hidden=False):
    doc = hub()
    state = doc["hub"]
    state.update(row="ui", pending=False, want=4 | (2 if hidden else 0),
                 hs={"v": "hs2", "ch": hidden},
                 els=[{"bit": 1, "id": "hud", "hidden": hidden},
                      {"bit": 2, "id": "tracker", "hidden": True}])
    state["pad"]["rows"]["ui"] = 1
    state["pad"]["sizes"]["ui"] = 40
    return doc


class InlineThread:
    def __init__(self, target, args, daemon):
        self.target, self.args = target, args

    def start(self):
        self.target(*self.args)


def wire(doc, seq=1, at=START + 1, parts=1):
    payload = json.dumps(doc).encode()
    stamp = datetime.fromtimestamp(at).strftime("%m/%d %H:%M:%S.%f")[:-3]
    size = (len(payload) + parts - 1) // parts
    return b"".join(f"{stamp}  [N][Lua] WCB1|{seq + i}|{i + 1}/{parts}|".encode()
                    + payload[i * size:(i + 1) * size] + b"\r\n" for i in range(parts))


class Recorder:
    def __init__(self):
        self.posts = []

    def post(self, aim, stamp, deadline):
        self.posts.append((aim.width, aim.height, aim.left, aim.top, aim.right, aim.bottom, stamp, deadline))


class TouchTests(unittest.TestCase):
    def setUp(self):
        self.wall = START
        self.steady = 100.0
        self.rec = Recorder()
        self.controls = Controls(self.rec, clock=lambda: self.wall, steady=lambda: self.steady)
        self.wall += 2

    def feed(self, data, **kwargs):
        self.controls.observe(LogRead("", data, **kwargs))

    def refused(self, action=Action.SHOW_PLAYER, count=0):
        with self.assertRaises(Refused):
            self.controls.press(action)
        self.assertEqual(len(self.rec.posts), count)

    def test_fragmented_log_only_posts_on_button(self):
        data = wire(hub(), parts=2)
        split = data.index(b"\r\n") + 3
        self.feed(data[:split])
        self.refused()
        self.feed(data[split:])
        self.assertEqual(self.rec.posts, [])
        self.controls.press(Action.HIDE_TARGET)
        self.assertEqual(self.rec.posts, [(960, 540, 378, 12, 384, 14, START + 1, START + 5)])
        self.refused(Action.SHOW_TARGET, 1)
        self.steady += 1
        self.controls.press(Action.SHOW_TARGET)
        self.assertEqual(self.rec.posts[-1][2:6], (372, 12, 378, 14))

    @unittest.skipUnless(shutil.which("luajit"), "luajit not installed")
    def test_real_addon_encoder_and_sink_publish_expected_payload(self):
        data = subprocess.check_output(["luajit", "-e", LUA], cwd=ADDON)
        self.assertIn(b"WCB1|2|2/2|", data)
        self.feed(data)
        self.controls.press(Action.HIDE_PLAYER)
        self.assertEqual(self.rec.posts, [(960, 540, 366, 13.1, 372, 15.1, START + 1, START + 5)])

    def test_direct_api_values_and_stale_log_do_not_arm_input(self):
        self.feed(json.dumps(hub()).encode() + b"\n")
        self.refused()
        self.feed(wire(hub(), at=START - 1))
        self.refused()
        self.feed(wire(hub(), seq=2, at=START + 15))
        self.refused()
        self.feed(wire(hub(), seq=3))
        self.wall = START + 21
        self.refused()

    def test_log_out_rotate_and_read_failure_invalidate_controls(self):
        self.feed(wire(hub()))
        self.feed(wire({"type": "bye"}, seq=2))
        self.feed(wire(hub(), seq=3))
        self.refused()
        self.feed(wire({"type": "hello"}, seq=4) + wire(hub(), seq=5))
        self.controls.observe(LogRead("cannot read"))
        self.refused()
        self.feed(wire(hub(), seq=6))
        self.feed(wire(hub(), at=START - 1), restarted=True)
        self.refused()

    def test_missing_unsafe_or_ambiguous_layout_refuses(self):
        for change in (
            lambda h: h["sw"]["cols"].update(PLAYER_SHOW=False),
            lambda h: h["sw"]["cols"].update(PLAYER_SHOW=12),
            lambda h: h["pad"].update(sizes={"uisw": 0}),
            lambda h: h["pad"].update(rows={"uisw": 0, "ui": 0}),
            lambda h: h["pad"].update(cw=float("nan")),
            lambda h: h["pad"].update(off={"uisw": 94.8}),
            lambda h: h["pad"].update(x=959),
            lambda h: h["pad"].update(v="pad-next"),
            lambda h: h.update(typing=True),
            lambda h: h.update(combat=True),
        ):
            with self.subTest(change=change):
                doc = hub()
                change(doc["hub"])
                self.feed(wire(doc), restarted=True)
                self.refused()

    def test_only_named_single_action_and_no_queue(self):
        started, finish = Event(), Event()
        recorder = self.rec

        class Blocked:
            def post(self, *args):
                started.set()
                if not finish.wait(3):
                    raise AssertionError("test did not release the fake transport")
                recorder.post(*args)

        self.wall = START
        self.controls = Controls(Blocked(), clock=lambda: self.wall, steady=lambda: self.steady)
        self.wall += 2
        self.feed(wire(hub()))
        self.refused("SHOW_PLAYER")
        self.refused([Action.SHOW_PLAYER, Action.HIDE_PLAYER])
        results = []

        def do_press():
            self.controls.press(Action.SHOW_PLAYER)
            results.append("posted")

        thread = Thread(target=do_press)
        thread.start()
        try:
            self.assertTrue(started.wait(2))
            self.refused(Action.HIDE_PLAYER)
        finally:
            finish.set()
            thread.join(3)
        self.assertEqual(results, ["posted"])
        self.assertEqual(len(self.rec.posts), 1)

    @patch("armada.touch.controls.Thread", InlineThread)
    def test_hud_sync_preserves_other_elements_and_restores_only_its_own_hide(self):
        self.feed(wire(layout_hub(hidden=True)))
        self.assertTrue(self.controls.sync_hud(False))
        self.assertEqual(self.rec.posts, [])
        self.feed(wire(layout_hub(), seq=2))
        self.assertFalse(self.controls.sync_hud(True))
        self.assertFalse(self.controls.sync_hud(False))
        self.assertEqual([post[2:6] for post in self.rec.posts], [(396, 14, 402, 16)])
        self.feed(wire(layout_hub(hidden=True), seq=3))
        self.assertTrue(self.controls.sync_hud(True))
        self.steady += 1
        self.assertFalse(self.controls.sync_hud(False))
        self.assertEqual([post[2:6] for post in self.rec.posts], [(396, 14, 402, 16), (384, 14, 390, 16)])
        self.feed(wire(layout_hub(), seq=4))
        self.assertTrue(self.controls.sync_hud(False))

    @patch("armada.touch.controls.Thread", InlineThread)
    def test_hud_sync_waits_for_loading_and_defers_to_other_layout_changes(self):
        doc = layout_hub()
        self.feed(wire({"type": "load", "on": True}) + wire(doc, seq=2))
        self.assertFalse(self.controls.sync_hud(True))
        self.feed(wire({"type": "load", "on": False}, seq=3) + wire(doc, seq=4))
        self.assertFalse(self.controls.sync_hud(True))
        self.steady += 3
        doc["hub"]["want"] = 8
        self.feed(wire(doc, seq=5))
        self.assertFalse(self.controls.sync_hud(True))
        self.assertEqual(self.rec.posts, [])
        self.feed(wire(layout_hub(), seq=6))
        self.assertFalse(self.controls.sync_hud(True))
        self.assertEqual(len(self.rec.posts), 1)

    @patch("armada.touch.controls.Thread", InlineThread)
    def test_hud_sync_retries_once_and_forgets_ownership_on_reload(self):
        doc = layout_hub()
        self.feed(wire(doc))
        self.assertFalse(self.controls.sync_hud(True))
        for seq in (2, 3):
            self.steady += 20
            self.wall += 20
            self.feed(wire(doc, seq=seq, at=self.wall - 1))
            self.assertFalse(self.controls.sync_hud(True))
        self.assertEqual(len(self.rec.posts), 2)
        changed = layout_hub(hidden=True)
        changed["hub"]["boot"] += 1
        self.feed(wire(changed, seq=4, at=self.wall - 1))
        self.assertTrue(self.controls.sync_hud(False))
        self.assertEqual(len(self.rec.posts), 2)

    @patch("armada.touch.controls.Thread", InlineThread)
    def test_hud_restore_after_log_rotation_uses_the_combat_safe_layout_row(self):
        self.feed(wire(layout_hub()))
        self.assertFalse(self.controls.sync_hud(True))
        self.steady += 1
        hidden = layout_hub(hidden=True)
        hidden["hub"].update(typing=True, combat=True)
        self.feed(wire(hidden), restarted=True)
        self.refused(Action.SHOW_PLAYER, count=1)
        self.assertFalse(self.controls.sync_hud(False))
        self.assertEqual([post[2:6] for post in self.rec.posts], [(396, 14, 402, 16), (384, 14, 390, 16)])
        self.feed(wire(layout_hub(), seq=2))
        self.assertTrue(self.controls.sync_hud(False))


if __name__ == "__main__":
    unittest.main()
