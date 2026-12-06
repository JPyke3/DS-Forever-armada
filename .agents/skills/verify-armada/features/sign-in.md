# Choose how to sign in

Use the game's own sign-in or prepare a one-use login for the next launch.

## Sub-features

- `sign-in-manual` dismisses the launcher dialog and leaves sign-in to WoW.
- `sign-in-validation` keeps the dialog open and reports an invalid blank submission.
- `sign-in-once` accepts input for the next launch and stages a temporary file beside the client.
- `sign-in-forget` removes a legacy saved login after confirmation.

## How to get to it (user POV)

- After startup checks, select **Play without** to sign in in WoW. To open **Configure Login**, select **Enter login** at that prompt or **Menu → Change login**. Then select **Use game sign-in** or **Use once**.
- If a legacy saved-login marker exists, choose **Forget saved login** twice.
- Start WoW with the AppImage to reach the native Battle.net sign-in screen.

## Desktop fixture and Thor

- **Validate and dismiss.** Inside `session launcher-ready`, run `armada-ui doctor`, wait for `Your Battle.net login`, then run `armada-ui click button 'Enter login'` and `armada-ui expect dialog 'Configure Login'`. Select `armada-ui click button 'Use once'` with the fields empty. Expect the label `Email must be nonempty text without line breaks or NUL characters.` and capture the dialog. Select **Use game sign-in**, check that the dialog closes and **Play** appears, and confirm that the fixture has no `login.txt` or `session.log`.
- **Iced validation.** Use the [Iced driver](../SKILL.md#iced-with-xdotool) in `session launcher-ready`. Select **Local**. **Enter login** opens **Configure Login** inside the launcher window. Select **Use once** with empty fields and capture the same error. Select **Use game sign-in** and confirm **Play** appears and the fixture has no `login.txt` or `session.log`.
- **One-use handoff.** On a Thor with a trusted, disposable client, choose **Enter login**, fill the fields, and select **Use once**. The dialog closes and **Play** appears. During launch, observe the presence and permission bits of the temporary `_forever_/login.txt`. Check its removal after it expires or the launch ends. Use filesystem metadata and keep the file contents out of evidence.
- **Forget.** Start a disposable Secret Service on the private session bus. Seed an entry with schema `io.github.JPyke3.DSForeverArmada.Login` and attribute `account=battlenet`, and create its `use-saved-login` marker under `"$XDG_CONFIG_HOME/ds-forever-armada/"`. Confirm the first action requests a second click. After the second click, check that the entry and marker are gone. Reopen **Configure Login** and confirm **Forget saved login** is absent.
- **Game sign-in.** On Thor, choose **Use game sign-in** and reach the game's own form. Confirm the game directory stays free of launcher-written `login.txt`. Let the account owner perform login and any authenticator step without recording input.

## Gotchas

- Preview 2 has no saved-login reuse path. The forget action needs the legacy marker and a test keyring to verify deletion.
- The desktop session has no functional game runtime. It can verify the dialog and validation. It cannot prove handoff, game sign-in, or authenticator behavior.
