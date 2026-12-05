import os
from pathlib import Path
import re
import subprocess


BOTTOM_SHELL = "armada-bottom-screen.service"
PLASMA_SESSION = Path("/usr/libexec/armada/armada-plasma-session")


def bottom_display(env):
    runtime_dir = Path(env.get("XDG_RUNTIME_DIR", ""))
    socket = runtime_dir / "gamescope-secondary"
    if (env.get("GAMESCOPE_WAYLAND_DISPLAY") and runtime_dir.is_absolute()
            and socket.is_socket() and PLASMA_SESSION.is_file()):
        return socket
    return None


def bottom_environment(env, socket):
    env = dict(env, WAYLAND_DISPLAY=str(socket), GDK_BACKEND="wayland", DISABLE_GAMESCOPE_WSI="1")
    env.pop("WAYLAND_SOCKET", None)
    env.pop("SteamOverlayGameId", None)
    if preload := env.get("LD_PRELOAD"):
        env["LD_PRELOAD"] = ":".join(
            library for library in re.split(r"[: ]+", preload)
            if Path(library).name != "gameoverlayrenderer.so"
        )
    return env


def pause_bottom_shell():
    socket = bottom_display(os.environ)
    if socket is None or os.environ.get("WAYLAND_DISPLAY") != str(socket):
        raise RuntimeError("The Gaming Mode companion needs Armada’s bottom display.")

    systemctl = ["systemctl", "--user"]
    if subprocess.run([*systemctl, "is-active", "--quiet", BOTTOM_SHELL], timeout=5).returncode:
        return
    if subprocess.run([*systemctl, "is-enabled", "--quiet", BOTTOM_SHELL], timeout=5).returncode:
        raise RuntimeError("Armada’s bottom screen shell is running outside its enabled service.")
    pid = str(os.getpid())
    # Use Armada's own restore service so the shell returns even when Steam stops the process tree.
    subprocess.run(
        ["systemd-run", "--user", "--quiet", "--collect", f"--unit=ds-forever-restore-bottom-{pid}",
         str(PLASMA_SESSION), "--restore-bottom", pid], check=True, timeout=5,
    )
    subprocess.run([*systemctl, "stop", BOTTOM_SHELL], check=True, timeout=15)
