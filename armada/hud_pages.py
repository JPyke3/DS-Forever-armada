"""Full-frame room pushes using the Android companion's motion curve."""

import gi

gi.require_version("Gsk", "4.0")
gi.require_version("Graphene", "1.0")
from gi.repository import Graphene, Gsk, Gtk


MODULE_OPEN_MS = 240
MODULE_CLOSE_MS = 200


def module_ease(progress):
    # Motion.curve() uses control points (0.4, 0) and (0.2, 1).
    if progress <= 0.:
        return 0.
    if progress >= 1.:
        return 1.
    low, high = 0., 1.
    for _ in range(14):
        t = (low + high) / 2
        m = 1 - t
        x = t * (3 * m * (.4 * m + .2 * t) + t * t)
        if x < progress:
            low = t
        else:
            high = t
    t = (low + high) / 2
    return t * t * (3 - 2 * t)


class HudPages(Gtk.Widget):
    def __init__(self):
        super().__init__(vexpand=True, hexpand=True, overflow=Gtk.Overflow.HIDDEN)
        self.current_name = None
        self._pages = {}
        self._incoming = self._outgoing = None
        self._outgoing_target = False
        self._tick = None
        self._start = None
        self._progress = 1.
        self._direction = (0, 0)
        self._duration = 0

    def add_named(self, page, name):
        self._pages[name] = page
        page.set_child_visible(False)
        page.set_parent(self)

    def remove(self, page):
        name = next(name for name, child in self._pages.items() if child is page)
        if page in (self._incoming, self._outgoing):
            self._finish()
        if page is self._incoming:
            self._incoming = self.current_name = None
        del self._pages[name]
        page.unparent()
        page.set_child_visible(True)

    def show_page(self, name, direction=(0, 0), duration=0):
        if name == self.current_name:
            return
        self._finish()
        old = self._incoming
        self.current_name = name
        self._incoming = self._pages[name]
        self._incoming.set_child_visible(True)
        if old is not None:
            root = self.get_root()
            focused = root.get_focus() if root else None
            had_focus = focused is old or (focused is not None and focused.is_ancestor(old))
            if duration and self.get_mapped() and self.get_settings().get_property("gtk-enable-animations"):
                self._outgoing = old
                self._outgoing_target = old.get_can_target()
                old.set_can_target(False)
                self._start = None
                self._progress = 0.
                self._direction = direction
                self._duration = duration
                self._tick = self.add_tick_callback(self._advance)
            else:
                old.set_child_visible(False)
            if had_focus:
                self._incoming.child_focus(Gtk.DirectionType.TAB_FORWARD)
        self.queue_resize()

    def _advance(self, _widget, clock):
        now = clock.get_frame_time() / 1000
        if self._start is None:
            self._start = now
        elapsed = now - self._start
        if elapsed >= self._duration:
            self._tick = None
            self._finish()
            return False
        self._progress = module_ease(elapsed / self._duration)
        self.queue_allocate()
        self.queue_draw()
        return True

    def _finish(self):
        if self._tick is not None:
            self.remove_tick_callback(self._tick)
            self._tick = None
        if self._outgoing is not None:
            self._outgoing.set_child_visible(False)
            self._outgoing.set_can_target(self._outgoing_target)
            self._outgoing = None
        self._progress = 1.
        self.queue_allocate()
        self.queue_draw()

    def do_measure(self, orientation, for_size):
        page = self._incoming
        return page.measure(orientation, for_size) if page is not None else (0, 0, -1, -1)

    def do_size_allocate(self, width, height, baseline):
        x, y = self._direction
        if self._outgoing is not None:
            self._allocate(self._outgoing, width, height, -x * self._progress, -y * self._progress)
        if self._incoming is not None:
            self._allocate(self._incoming, width, height, x * (1 - self._progress), y * (1 - self._progress))

    @staticmethod
    def _allocate(page, width, height, x, y):
        point = Graphene.Point().init(x * width, y * height)
        page.allocate(width, height, -1, Gsk.Transform.new().translate(point))

    def do_snapshot(self, snapshot):
        if self._outgoing is not None:
            self.snapshot_child(self._outgoing, snapshot)
        if self._incoming is not None:
            self.snapshot_child(self._incoming, snapshot)

    def do_dispose(self):
        self._finish()
        for page in self._pages.values():
            page.unparent()
        self._pages.clear()
        self._incoming = None
        super().do_dispose()
