# Choose how to sign in

Use the game's own sign-in or prepare a one-use login for the next launch.

## Sub-features

- `sign-in-manual` dismisses the launcher dialog and leaves sign-in to WoW.
- `sign-in-validation` keeps the dialog open and reports an invalid blank submission.
- `sign-in-once` accepts input for the next launch and stages a temporary file beside the client.
- `sign-in-forget` removes a legacy saved login after confirmation.

## How to get to it (user POV)

- After startup checks, select **Play without** to sign in in WoW. To use the launcher dialog, select **Enter login** at that prompt or in **Menu**. Then select **Use game sign-in** or **Use once**.
- If a legacy saved-login marker exists, choose **Forget saved login** twice.
- Start WoW with the AppImage to reach the native Battle.net sign-in screen.

## Verify sign-in

- **Validate and dismiss.** Inside `session launcher-ready`, wait for **Your Battle.net login** and select **Enter login**. Select **Use once** with both fields empty. Capture the email validation message. Select **Use game sign-in** and check that **Play** appears. Confirm that the fixture has no `login.txt` or `session.log`.
- **One-use handoff.** On a Thor with a trusted, disposable client, choose **Enter login**, fill the fields, and select **Use once**. The dialog closes and **Play** appears. During launch, observe the presence and permission bits of the temporary `_forever_/login.txt`. Check its removal after it expires or the launch ends. Use filesystem metadata and keep the file contents out of evidence.
- **Forget.** Start with a disposable Secret Service session containing a synthetic legacy entry and its `use-saved-login` marker under `"$XDG_CONFIG_HOME/ds-forever-armada/"`. Confirm the first action requests a second click. After the second click, check that the entry and marker are gone. Select **Enter login** again and confirm **Forget saved login** is absent.
- **Game sign-in.** On Thor, choose **Use game sign-in** and reach the game's own form. Confirm the game directory stays free of launcher-written `login.txt`. Let the account owner perform login and any authenticator step without recording input.

## Gotchas

- The forget action needs the legacy marker and a test keyring to verify deletion.
- The desktop session has no functional game runtime. It can verify the dialog and validation. It cannot prove handoff, game sign-in, or authenticator behavior.
