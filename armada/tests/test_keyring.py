from unittest import TestCase
from unittest.mock import patch

from armada import keyring
from armada.login import LoginCredentials, LoginError


class KeyringTests(TestCase):
    def test_remember_and_forget_using_the_secret_service(self):
        class SecretFixture:
            COLLECTION_DEFAULT = "default"
            record = None

            def password_store_sync(self, schema, attrs, collection, label, value, cancel):
                self.record = value
                return True

            def password_lookup_sync(self, schema, attrs, cancel):
                return self.record

            def password_clear_sync(self, schema, attrs, cancel):
                self.record = None
                return True

        api = SecretFixture()
        login = LoginCredentials("fixture@example.net", "test-only-not-a-password")
        with patch.object(keyring, "secret_call", side_effect=lambda operation: operation(api, object(), object())):
            self.assertIsNone(keyring.lookup())
            keyring.remember(login)
            self.assertEqual(keyring.lookup(), login)
            self.assertTrue(keyring.forget())
            self.assertIsNone(keyring.lookup())

    def test_malformed_record_gives_an_error_without_exposing_it(self):
        with patch.object(keyring, "secret_call", return_value="opaque fixture data"):
            with self.assertRaisesRegex(LoginError, "saved login is invalid"):
                keyring.lookup()
