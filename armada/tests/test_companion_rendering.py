from io import BytesIO
import os
import re
from pathlib import Path
import sys
from time import monotonic, sleep
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))


@unittest.skipUnless(os.environ.get("DSF_GTK_SMOKE") == "1", "Needs a GTK compositor")
class CompanionRenderingTest(unittest.TestCase):
    def test_home_and_keyboard_emit_texture_and_vector_nodes(self):
        import gi
        gi.require_version("Gtk", "4.0")
        from gi.repository import GLib, Gtk
        from PIL import Image

        from companion import Action, Cast, HomeFrame, MapState, Track
        from companion_home import HomeView
        from ds_keyboard import DSKeyboard
        from maps import MapTile, TerrainViewport, WorldPoint
        from terrain_view import MapFrame
        from rendering import point, rect

        window = Gtk.Window(default_width=760, default_height=662, decorated=False)
        self.addCleanup(window.destroy)
        path = Path("/game/_forever_/Logs/General.log")
        view = HomeView(HomeFrame(), Gtk.DropDown(), path)
        window.set_child(view.root)
        window.present()
        cast = Cast("Fireball", False, 12., monotonic() + 10.)
        frame = HomeFrame(in_world=True, hud_live=True, cast=cast, tracks=(Track("xp", .4),),
                          place=MapState(map_id=1, facing=.5, position=(.5, .5)),
                          layers=(("n", (Action(1, "spell", "Fireball", 1, "normal", False),)),))
        view.set_icon(1, bytes((61, 98, 128, 255)) * (48 * 48))
        view.refresh("Receiving data", frame)
        red = Image.new("RGB", (512, 512), (190, 31, 22))
        blue = Image.new("RGB", (512, 512), (25, 88, 186))
        tiles = (MapTile(1, red, 0, 0), MapTile(2, blue, 512, 0))
        viewport = TerrainViewport((200, 100), WorldPoint(0, 0, 0), 2., (257, 60, 769, 316), tiles)
        view.set_terrain(1, MapFrame(viewport, (("quests", 70., 25.),)))

        def capture(widget):
            context = GLib.MainContext.default()
            paintable = Gtk.WidgetPaintable.new(widget)
            deadline = monotonic() + 3.
            while monotonic() < deadline:
                while context.pending():
                    context.iteration(False)
                if widget.get_mapped() and widget.get_width() and widget.get_height():
                    snapshot = Gtk.Snapshot()
                    paintable.snapshot(snapshot, widget.get_width(), widget.get_height())
                    if node := snapshot.to_node():
                        return node
                sleep(.005)
            self.fail(f"No GTK snapshot for {type(widget).__name__}")

        hud = capture(view.hud).serialize().get_data()
        self.assertRegex(hud, rb"\btexture \{")
        self.assertNotRegex(hud, rb"\bcairo \{")

        def cast_fill(tree):
            match = re.search(rb"bounds: ([^;]+);\n\s+color: rgb\(193,155,83\);", tree)
            self.assertIsNotNone(match, "Cast fill is missing")
            return match[1]

        initial = cast_fill(hud)
        deadline = monotonic() + 1.
        while monotonic() < deadline:
            sleep(.02)
            if cast_fill(capture(view.hud).serialize().get_data()) != initial:
                break
        else:
            self.fail("Cast progress did not advance between companion polls")

        tracks = capture(view.strip).serialize().get_data()
        self.assertRegex(tracks, rb"\bcolor \{")
        self.assertNotRegex(tracks, rb"\bcairo \{")
        self.assertRegex(tracks, rb"\b(?:texture|mask) \{")

        terrain = capture(view.radar)
        self.assertNotRegex(terrain.serialize().get_data(), rb"\bcairo \{")
        # Render at the window's physical pixel scale and the radar's subpixel origin.
        density = window.get_surface().get_scale()
        _, origin = view.radar.compute_point(window, point(0, 0))
        offset_x, offset_y = window.get_surface_transform()
        scaled = Gtk.Snapshot()
        scaled.translate(point(((origin.x - offset_x) * density) % 1, ((origin.y - offset_y) * density) % 1))
        scaled.scale(density, density)
        scaled.append_node(terrain)
        bounds = rect(0, 0, view.radar.get_width() * density, view.radar.get_height() * density)
        texture = window.get_renderer().render_texture(scaled.to_node(), bounds)
        with Image.open(BytesIO(texture.save_to_png_bytes().get_data())) as image:
            x, y = image.width // 2, image.height // 2 - 16
            self.assertEqual(image.getpixel((x - 4, y))[:3], (190, 31, 22))
            self.assertEqual(image.getpixel((x + 4, y))[:3], (25, 88, 186))
            self.assertTrue(all(image.getpixel((n, y))[3] == 255 for n in range(x - 4, x + 5)))

        keyboard = DSKeyboard(lambda _: None, lambda _: None, lambda: None)
        window.set_child(keyboard)
        keys = capture(keyboard).serialize().get_data()
        self.assertRegex(keys, rb"\btext \{")
        self.assertNotRegex(keys, rb"\bcairo \{")
