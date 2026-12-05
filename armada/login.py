"""One-shot Battle.net login for the Linux launcher. No credential store."""

import os
import selectors
import stat
import struct
import subprocess
import sys
import time
from collections.abc import Iterator
from contextlib import ExitStack, contextmanager
from dataclasses import dataclass, field
from pathlib import Path


_NAME = "login.txt"
_MAX_LIFETIME = 300
_READ_GRACE = 20
_STARTUP_TIMEOUT = 2
_READY = b"R"
_CONFLICT = "A login.txt already exists. Resolve the conflict before launching, then sign in manually."
_IN_ACCESS = 0x00000001
_IN_ONESHOT = 0x80000000
_INOTIFY_EVENT = struct.Struct("=iIII")


class LoginError(Exception):
    """A login failure whose message is safe to show to the user."""


class LoginConflictError(LoginError):
    """An existing login.txt prevents launch, even in manual mode."""


def _validate_field(value: str, label: str) -> None:
    if type(value) is not str or not value or any(c in value for c in "\r\n\0"):
        raise LoginError(f"{label} must be nonempty text without line breaks or NUL characters.")
    try:
        value.encode("utf-8")
    except UnicodeEncodeError:
        pass
    else:
        return
    raise LoginError(f"{label} must be valid UTF-8 text.")


@dataclass(frozen=True, slots=True)
class LoginCredentials:
    """Credentials for one launch. Neither field appears in the repr."""

    email: str = field(repr=False)
    password: str = field(repr=False)

    def __post_init__(self) -> None:
        _validate_field(self.email, "Email")
        email = self.email.strip()
        if not email:
            raise LoginError("Email must not be blank.")
        _validate_field(self.password, "Password")
        object.__setattr__(self, "email", email)


def _check_conflict(dir_fd: int, *, staged: bool = False) -> None:
    for name in os.listdir(dir_fd):
        if name.casefold() == _NAME and not (staged and name == _NAME):
            raise LoginConflictError(_CONFLICT)


def _stage_name_stat(dir_fd: int) -> os.stat_result | None:
    try:
        return os.stat(_NAME, dir_fd=dir_fd, follow_symlinks=False)
    except FileNotFoundError:
        return None


def _remove_login(dir_fd: int, file_fd: int) -> None:
    try:
        try:
            named = _stage_name_stat(dir_fd)
            if named is not None and os.path.samestat(named, os.fstat(file_fd)):
                try:
                    os.unlink(_NAME, dir_fd=dir_fd)
                except FileNotFoundError:
                    pass
        finally:
            # The parent can still hold this inode after the guardian unlinks it.
            os.ftruncate(file_fd, 0)
    except OSError:
        raise LoginError("Could not clean up the temporary login file. Check for login.txt before launching again.") from None


def _watch_access(file_fd: int) -> int | None:
    try:
        import ctypes

        libc = ctypes.CDLL(None)
        init = libc.inotify_init1
        add_watch = libc.inotify_add_watch
    except (ImportError, OSError, AttributeError):
        return None
    init.argtypes = (ctypes.c_int,)
    add_watch.argtypes = (ctypes.c_int, ctypes.c_char_p, ctypes.c_uint32)
    watch_fd = init(os.O_CLOEXEC | os.O_NONBLOCK)
    if watch_fd < 0:
        return None
    if add_watch(watch_fd, f"/proc/self/fd/{file_fd}".encode("ascii"), _IN_ACCESS | _IN_ONESHOT) < 0:
        os.close(watch_fd)
        return None
    return watch_fd


def _saw_access(watch_fd: int) -> bool:
    try:
        events = os.read(watch_fd, 4096)
    except OSError:
        return False
    # An inotify watch on a file, not its directory, has no child names.
    return any(mask & _IN_ACCESS for _, mask, _, _ in _INOTIFY_EVENT.iter_unpack(events))


def _guard_login(dir_fd: int, file_fd: int, deadline: float) -> None:
    try:
        with ExitStack() as cleanup:
            selector = cleanup.enter_context(selectors.PollSelector())
            selector.register(0, selectors.EVENT_READ)
            watch_fd = _watch_access(file_fd)
            if watch_fd is not None:
                cleanup.callback(os.close, watch_fd)
                selector.register(watch_fd, selectors.EVENT_READ)
            if time.monotonic() >= deadline:
                return
            os.write(1, _READY)
            while (remaining := deadline - time.monotonic()) > 0:
                for key, _ in selector.select(remaining):
                    if key.fd == 0:
                        if not os.read(0, 1):
                            return
                        continue
                    if _saw_access(key.fd):
                        deadline = min(deadline, time.monotonic() + _READ_GRACE)
                    selector.unregister(key.fd)
    finally:
        _remove_login(dir_fd, file_fd)


def _finish_guardian(guardian: subprocess.Popen) -> None:
    guardian.stdin.close()
    try:
        guardian.wait(timeout=1)
    except subprocess.TimeoutExpired:
        return


def _start_guardian(cleanup: ExitStack, dir_fd: int, file_fd: int, deadline: float) -> subprocess.Popen:
    guardian = subprocess.Popen(
        [
            sys.executable, "-I", "-S", "-B", str(Path(__file__).resolve()),
            str(dir_fd), str(file_fd), str(deadline),
        ],
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        stderr=subprocess.DEVNULL,
        pass_fds=(dir_fd, file_fd),
        start_new_session=True,
        env={},
    )
    cleanup.callback(_finish_guardian, guardian)
    with guardian.stdout, selectors.PollSelector() as selector:
        selector.register(guardian.stdout, selectors.EVENT_READ)
        timeout = min(_STARTUP_TIMEOUT, max(0, deadline - time.monotonic()))
        if selector.select(timeout) and os.read(guardian.stdout.fileno(), 1) == _READY:
            return guardian
    raise LoginError("Could not start temporary login cleanup. Use manual sign-in.")


def _write_login(file_fd: int, credentials: LoginCredentials, deadline: float) -> None:
    pending = memoryview(f"{credentials.email}\n{credentials.password}\n".encode("utf-8"))
    while pending and time.monotonic() < deadline:
        written = os.write(file_fd, pending)
        if not written:
            raise LoginError("Could not write the temporary login file. Use manual sign-in.")
        pending = pending[written:]
    if time.monotonic() >= deadline:
        raise LoginError("The temporary login expired before launch. Use manual sign-in.")


@contextmanager
def stage_login(
    executable: str | os.PathLike[str],
    credentials: LoginCredentials | None = None,
    *,
    lifetime: float = _MAX_LIFETIME,
) -> Iterator[None]:
    """Check for a login file or stage one for this launch. Yield None.

    Pass None for manual sign-in or a LoginCredentials from this launch's
    form. Clear the form and discard the credentials after use. Enter this
    context just before Popen and keep it open through the full game wait.
    Both modes refuse a case-insensitive login.txt beside the executable.
    Resolve a LoginConflictError before launching in either mode. Manual mode
    writes nothing. Credentials never go into configuration, process arguments,
    the environment, or guardian pipes.

    The guardian removes the file on context exit, launcher death, or the
    monotonic cap. If inotify works, the first observed content access can
    shorten the deadline to 20 seconds after that event. The event does not
    identify the reader. A crash before the guardian starts can leave an empty
    login.txt, but no credential bytes are written before readiness.

    Use a trusted local filesystem. Mode and inode checks do not prove the
    storage is private or local. A writer with directory access can race the
    case check or the final identity check. Linux has no atomic conditional
    unlink. Cleanup truncates only the original inode and is not secure erase.
    Cleanup can fail if storage goes offline, both processes are killed, or
    the system shuts down before cleanup runs. The monotonic cap excludes
    time spent suspended.
    """
    if type(lifetime) not in (int, float) or not 0 < lifetime <= _MAX_LIFETIME:
        raise LoginError("Login lifetime must be greater than zero and at most 300 seconds.")
    if credentials is not None and type(credentials) is not LoginCredentials:
        raise LoginError("Expected login credentials or manual sign-in.")

    with ExitStack() as cleanup:
        try:
            executable = Path(executable)
            directory = executable.parent.resolve(strict=True)
            dir_fd = os.open(directory, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW)
            cleanup.callback(os.close, dir_fd)
            executable_stat = os.stat(executable.name, dir_fd=dir_fd, follow_symlinks=False)
            if not stat.S_ISREG(executable_stat.st_mode):
                raise LoginError("Select the actual game executable, not a symlink or other special file.")
            _check_conflict(dir_fd)
        except (OSError, TypeError, ValueError, RuntimeError):
            raise LoginError("Could not check the game directory for login.txt.") from None

        if credentials is not None:
            try:
                directory_stat = os.fstat(dir_fd)
                if directory_stat.st_uid != os.geteuid() or directory_stat.st_mode & 0o022:
                    raise LoginError(
                        "Automatic sign-in needs a game directory owned by you and not writable by others. "
                        "Use manual sign-in."
                    )
                deadline = time.monotonic() + lifetime
                try:
                    file_fd = os.open(
                        _NAME, os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW, 0o600, dir_fd=dir_fd
                    )
                except FileExistsError:
                    raise LoginConflictError(_CONFLICT) from None
                cleanup.callback(os.close, file_fd)
                cleanup.callback(_remove_login, dir_fd, file_fd)
                guardian = _start_guardian(cleanup, dir_fd, file_fd, deadline)
                _check_conflict(dir_fd, staged=True)
                held = os.fstat(file_fd)
                named = _stage_name_stat(dir_fd)
                if (
                    not stat.S_ISREG(held.st_mode)
                    or stat.S_IMODE(held.st_mode) != 0o600
                    or held.st_uid != os.geteuid()
                    or held.st_nlink != 1
                    or named is None
                    or not os.path.samestat(held, named)
                    or guardian.poll() is not None
                ):
                    raise LoginError("Could not verify a private temporary login file. Use manual sign-in.")
                _write_login(file_fd, credentials, deadline)
            except OSError:
                raise LoginError("Could not stage the temporary login file. Use manual sign-in.") from None
        yield None


if __name__ == "__main__":
    try:
        _guard_login(int(sys.argv[1]), int(sys.argv[2]), float(sys.argv[3]))
    except Exception:
        raise SystemExit(1) from None
