# Choose how to sign in

Save a Battle.net login for the selected WoW installation, enter one for a single launch, or sign in in WoW.

## Sub-features

- `sign-in-manual` dismisses the launcher dialog and leaves sign-in to WoW.
- `sign-in-validation` keeps the dialog open and reports an invalid blank submission.
- `sign-in-saved` stores the login in the system wallet and reuses it on later launches of the selected client.
- `sign-in-once` accepts input for the next launch and stages a temporary file beside the client.
- `sign-in-forget` removes a saved login after confirmation.

## How to get to it (user POV)

- Select **Enter login** at the account prompt or **Menu → Battle.net login**. Enter an email and password, then select **Save login** or **Use once**. Select **Use game sign-in** to continue with manual sign-in.
- To remove a stored login, open **Menu → Battle.net login**, then select **Forget saved login** twice.
- Start WoW with the AppImage to reach the native Battle.net sign-in screen.

## Desktop fixture and Thor

- **Validate and dismiss.** Use the [window driver](../SKILL.md#drive) in `session launcher-ready`. Select **Local**, then **Enter login**. In **Configure Login**, select **Save login** with empty fields and capture the email validation message. Select **Use game sign-in** and confirm **Play** appears and the fixture has no `login.txt` or `session.log`.
- **Save and relaunch.** Start a disposable Secret Service on the private session bus. Save fixture credentials, restart Armada with the same profile, and select **Local** again. Confirm that **Play** appears with the saved login. Change the folder to another fixture installation and confirm the account prompt returns. Use a trusted game client on Thor to verify Battle.net sign-in.
- **One-use handoff.** On a Thor with a trusted, disposable client, choose **Enter login**, fill the fields, and select **Use once**. The dialog closes and **Play** appears. During launch, observe the presence and permission bits of the temporary `_forever_/login.txt`. Check its removal after it expires or the launch ends. Use filesystem metadata and keep the file contents out of evidence.
- **Forget.** With a saved fixture login, confirm the first action requests a second click. After the second click, verify that the wallet entry is gone and the account prompt returns. For a legacy profile, seed an unscoped entry with schema `io.github.JPyke3.DSForeverArmada.Login` and attribute `account=battlenet`, and create its `use-saved-login` marker under `"$XDG_CONFIG_HOME/ds-forever-armada/"`. Confirm that Armada asks for a login. After forgetting, check that the entry and marker are gone.
- **Game sign-in.** On Thor, choose **Use game sign-in** and reach the game's own form. Confirm the game directory stays free of launcher-written `login.txt`. Let the account owner perform login and any authenticator step without recording input.

## Gotchas

- Use fixture credentials only in the disposable keyring.
- A Proton stub can check the temporary file at launch. Live game sign-in and authenticator behavior require a real client on Thor.
