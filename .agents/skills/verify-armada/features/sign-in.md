# Choose how to sign in

Save a Battle.net login for the selected WoW installation, enter one for a single launch, or sign in in WoW.

## Sub-features

- `sign-in-manual` dismisses the launcher dialog and leaves sign-in to WoW.
- `sign-in-validation` keeps the dialog open and reports an invalid blank submission.
- `sign-in-saved` stores the login in the system wallet and reuses it on later launches of the selected client.
- `sign-in-once` accepts input for the next launch and stages a temporary file beside the client.
- `sign-in-forget` removes a saved login after confirmation.

## How to get to it (user POV)

- Select **Battle.net login** at **Play WoW Forever** or **Menu → Battle.net login**. The form is titled **Configure Login**. Enter an email and password, then select **Save login** or **Use once**. Select **Use game sign-in** to continue with manual sign-in. In Thor Gaming Mode, the lower display's **Battle.net login** shortcut opens this same form on the upper display.
- To remove a stored login, open **Menu → Battle.net login**, then select **Forget saved login** twice.
- Start WoW with the AppImage to reach the native Battle.net sign-in screen.

## Desktop fixture and Thor

- **Validate and dismiss.** Use the [window driver](../SKILL.md#drive) in `session launcher-ready`. Confirm **Play** starts focused. Select **Battle.net login**, then select **Save login** with empty fields and capture **Email must be nonempty text without line breaks or NUL characters.** Select **Use game sign-in** and confirm **Play** appears and the fixture has no `login.txt` or `session.log`.
- **Save and relaunch.** Start a disposable Secret Service on the private session bus. Save fixture credentials and restart Respec with the same profile. Confirm that **Play** appears with the saved login. Change the folder to another fixture installation and confirm that Ready shows native game sign-in. Use a trusted game client on Thor to verify Battle.net sign-in.
- **One-use handoff.** On a Thor with a trusted, disposable client, choose **Battle.net login**, fill the fields, and select **Use once**. The dialog closes and **Play** appears. During launch, observe the presence and permission bits of the temporary `_forever_/login.txt`. Check its removal after it expires or the launch ends. Use filesystem metadata and keep the file contents out of evidence.
- **Forget.** With a saved fixture login, confirm the first action requests a second click. After the second click, verify that the wallet entry is gone and Ready shows native game sign-in. For a legacy profile, seed an unscoped entry with schema `io.github.JPyke3.DSForeverArmada.Login` and attribute `account=battlenet`, and create its `use-saved-login` marker under `"$XDG_CONFIG_HOME/ds-forever-armada/"`. Confirm that Ready shows native game sign-in. After forgetting, check that the entry and marker are gone.
- **Game sign-in.** On Thor with no saved login, choose **Play** and reach the game's own form. If a launcher login is selected, use **Battle.net login → Use game sign-in** first. Confirm the game directory stays free of launcher-written `login.txt`. Let the account owner perform login and any authenticator step without recording input.
- **Updated agreement.** If the game log's sign-in answer contains `legalRequired="true"` (and not `authenticatorRequired="true"`) before a character enters the world, the companion waiting screen replaces **Waiting for the world.** with **Blizzard needs you to accept an updated agreement**. The tooltip says to accept it in the Battle.net app or at battle.net, then restart. A world record or a new log clears it. An authenticator answer on the same line does not show this hint. Live confirmation needs a real client; a disposable `General.log` line is enough to check the waiting screen.

## Gotchas

- Use fixture credentials only in the disposable keyring.
- A Proton stub can check the temporary file at launch. Live game sign-in and authenticator behavior require a real client on Thor.
