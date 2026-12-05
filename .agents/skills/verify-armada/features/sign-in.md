# Choose how to sign in

Use the game's own sign-in or prepare a one-use login for the next launch.

## Sub-features

- `sign-in-manual` dismisses the launcher dialog and leaves sign-in to WoW.
- `sign-in-validation` keeps the dialog open and reports an invalid blank submission.
- `sign-in-once` accepts input for the next launch and stages a temporary file beside the client.
- `sign-in-forget` removes a legacy saved login after confirmation.

## How to get to it (user POV)

- Open setup or relaunch with `--choose`. Select **Configure Login**, then **Use game sign-in** or **Use once**.
- If a legacy saved-login marker exists, choose **Forget saved login** twice.
- Start WoW with the AppImage to reach the native Battle.net sign-in screen.

## Driving it with AT-SPI and the AppImage

- **Validate and dismiss.** Inside `session launcher`, run `armada-ui click button 'Configure Login'` and `armada-ui expect dialog 'Configure Login'`. Select `armada-ui click button 'Use once'` with the fields empty. Expect the label `Email must be nonempty text without line breaks or NUL characters.` and capture the dialog. Run `armada-ui click button 'Use game sign-in'` and `armada-ui absent dialog 'Configure Login'`. Check that no `login.txt`, `settings.json`, or `session.log` was created in the run.
- **One-use handoff.** On a Thor with a trusted, disposable client, select **Use once** and confirm **Login configured for next launch**. During launch, observe the presence and permission bits of the temporary `_forever_/login.txt`. Check its removal after it expires or the launch ends. Use filesystem metadata and keep the file contents out of evidence.
- **Forget.** Start with a disposable Secret Service session containing a synthetic legacy entry and its `use-saved-login` marker. Confirm the first action requests a second click. After the second click, reopen **Configure Login** and check that **Forget saved login** is absent and the marker is gone.
- **Game sign-in.** On Thor, choose **Use game sign-in** and reach the game's own form. Confirm the game directory stays free of launcher-written `login.txt`. Let the account owner perform login and any authenticator step without recording input.

## Gotchas

- Preview 2 has no saved-login reuse path. The forget action needs the legacy marker and a test keyring to verify deletion.
- The desktop session has no functional game runtime. It can verify the dialog and validation. It cannot prove handoff, game sign-in, or authenticator behavior.
