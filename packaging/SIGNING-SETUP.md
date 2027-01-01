# Turning on code signing

Everything in the repository is ready. These steps need your own accounts.

## 1. Publish the project

1. Turn on two-factor sign-in on GitHub (Settings > Password and authentication).
2. Create a **public** repository called `OutSave` and push this folder. Check that `.github/workflows/build.yml` is there.
3. Check that `CODE_SIGNING.md` lists everyone on the team.
4. Wait for the green check under **Actions**, then make the first release:
   `git tag v0.10.0` and `git push origin v0.10.0`. It is published unsigned.
5. Install that release and make sure recording works. SignPath only accepts projects that are already released.

## 2. Apply

Fill in the form at https://signpath.org/apply. Use the repository as the home page and the Releases page as the download page.
The policy page is `CODE_SIGNING.md`. A person reviews it, and they can say no, for example if the project is still very new.

## 3. Connect SignPath (after they accept)

In SignPath:

1. Turn on two-factor sign-in.
2. Link the **GitHub.com** trusted build system to the project. If SignPath asks for its GitHub App, install it for this repository only.
3. Add two artifact configurations from `.signpath/artifact-configurations`, with the slugs `program` and `installer`.
4. Create an API token for a user that may submit to the `release-signing` policy.

In GitHub > repository Settings > Secrets and variables > Actions:

| Kind | Name | Value |
|---|---|---|
| Secret | `SIGNPATH_API_TOKEN` | the token (paste it only here) |
| Variable | `SIGNPATH_ORGANIZATION_ID` | organization ID from SignPath. This one turns signing on |
| Variable | `SIGNPATH_PROJECT_SLUG` | only if the slug isn't `outsave` |
| Variable | `SIGNPATH_POLICY_SLUG` | only if the slug isn't `release-signing` |

## 4. Every release

1. Change `version` in `Cargo.toml`, run `cargo build`, commit.
2. If dependencies changed: `python packaging/licenses.py`.
3. `git tag v<version>` and push the tag.
4. Approve **two** requests in SignPath: first the program, then the installer. The job waits up to 2.5 hours for each.

A release is published only if every signature is valid. If SignPath rejects the installer because of its product name or version,
the reason may be that Inno Setup pads these texts with spaces: ask SignPath support how to write the rule.

## If an antivirus flags OutSave

New unsigned programs are often flagged by automatic guesses (Microsoft names ending in `!ml`).

1. Make sure the file is yours: compare its SHA-256 with `SHA256SUMS.txt` of the GitHub release.
2. Report it at https://www.microsoft.com/wdsi/filesubmission as a **software developer**, "incorrectly detected".
   Send the exact files people download, from the GitHub release.
3. Never tell users to turn off their antivirus.
