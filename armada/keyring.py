import json
from threading import Timer

if __package__:
    from .login import LoginCredentials, LoginError
else:
    from login import LoginCredentials, LoginError


ATTRIBUTES = {"account": "battlenet"}
LABEL = "DS Forever Armada Battle.net login"


def secret_call(operation):
    import gi

    try:
        gi.require_version("Secret", "1")
        from gi.repository import Gio, GLib, Secret
    except (ImportError, ValueError) as exc:
        raise LoginError("No system password storage is available.") from exc

    schema = Secret.Schema.new("io.github.JPyke3.DSForeverArmada.Login", Secret.SchemaFlags.NONE,
                               {"account": Secret.SchemaAttributeType.STRING})
    cancel = Gio.Cancellable.new()
    timer = Timer(30, cancel.cancel)
    timer.daemon = True
    timer.start()
    try:
        return operation(Secret, schema, cancel)
    except GLib.Error as exc:
        raise LoginError("Could not access system password storage. Sign in in the game instead.") from exc
    finally:
        timer.cancel()


def remember(credentials):
    secret = json.dumps([credentials.email, credentials.password])
    if not secret_call(lambda api, schema, cancel: api.password_store_sync(
            schema, ATTRIBUTES, api.COLLECTION_DEFAULT, LABEL, secret, cancel)):
        raise LoginError("The login was not saved to system password storage.")


def lookup():
    secret = secret_call(lambda api, schema, cancel: api.password_lookup_sync(schema, ATTRIBUTES, cancel))
    if not secret:
        return None
    try:
        email, password = json.loads(secret)
        return LoginCredentials(email, password)
    except (TypeError, ValueError) as exc:
        raise LoginError("The saved login is invalid. Use Configure Login to replace it.") from exc


def forget():
    return secret_call(lambda api, schema, cancel: api.password_clear_sync(schema, ATTRIBUTES, cancel))
