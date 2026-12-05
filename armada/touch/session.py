from pathlib import Path
from tempfile import NamedTemporaryFile

from .controls import Controls, Refused
from .wine import WinePost

if __package__ == "touch":
    from launch import game_at, launch_spec, runtime_at
else:
    from ..launch import game_at, launch_spec, runtime_at


POST_HELPER = Path(__file__).with_name("post.exe")


def stage_helper(prefix):
    target = prefix / ".dsf-post.exe"
    payload = POST_HELPER.read_bytes()
    with NamedTemporaryFile(dir=prefix, prefix=".dsf-post-", delete=False) as file:
        temp = Path(file.name)
        try:
            file.write(payload)
            file.close()
            temp.replace(target)
        finally:
            temp.unlink(missing_ok=True)
    return target


class SessionPost:
    def __init__(self, flavor):
        self.flavor = flavor.resolve()
        self.bound = None

    def bind(self):
        game = game_at(self.flavor.parent)
        if not game or game.flavor != self.flavor:
            raise Refused("The WoW Forever client no longer matches this companion")
        home = Path.home()
        from os import environ
        data = Path(environ.get("XDG_DATA_HOME", ""))
        if not data.is_absolute():
            data = home / ".local/share"
        prefix = data / "ds-forever-armada/compatdata"
        launch, env = launch_spec(runtime_at(home), game, prefix)
        helper = stage_helper(prefix)
        candidates = []
        for path in Path("/proc").iterdir():
            if not path.name.isdecimal():
                continue
            try:
                if (path / "comm").read_text(errors="replace").strip().casefold() != game.executable.name.casefold():
                    continue
                candidates.append(WinePost(launch, env, int(path.name), helper))
            except (OSError, Refused):
                continue
        if len(candidates) != 1:
            raise Refused("No unique WoW Forever window in this Proton prefix")
        return candidates[0]

    def post(self, aim, published_at, expires_at):
        if self.bound is None:
            try:
                self.bound = self.bind()
            except (OSError, ValueError, RuntimeError) as exc:
                raise Refused("The running WoW Forever session could not be verified") from exc
        return self.bound.post(aim, published_at, expires_at)


def session_controls(flavor):
    return Controls(SessionPost(flavor)) if POST_HELPER.is_file() else None
