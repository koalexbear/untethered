# Yapwing's F-Droid repository

Yapwing isn't in F-Droid's own catalogue. It has its own repository, which people add to the F-Droid app once; installing and updating then work as for any other app.

> **Not online yet.** The address below works once the first release is published.

## Install from it

1. In F-Droid, open **Settings → Repositories** and tap **+**.
2. Enter the address that `scripts/fdroid-repo.sh publish` prints. It starts with `https://koalexbear.github.io/untethered/fdroid/repo?fingerprint=`. The fingerprint lets F-Droid check that updates come from the same place.
3. Search for **Yapwing** and install it.

This is a separate app from a preview build made with `./gradlew installPreview`, which shows up as **Yapwing Preview**. They can be installed together, each with its own sign-in.

## Set it up, once

You need the tools for [building the Android app](android.md#install), plus `uv` and `openssl`.

1. Run `scripts/fdroid-repo.sh init`. It creates two signing keys in `~/.local/share/yapwing-fdroid`: one for the app and one for the repository. Set `YAPWING_FDROID` to use another folder.
2. **Back up that folder somewhere private.** Android only accepts updates signed with the same key. If it's lost, everyone has to uninstall Yapwing and start again. Anyone who gets it can sign apps as Yapwing.
3. After the first `publish`, an admin of the GitHub repository opens **Settings → Pages** and chooses **Deploy from a branch**, `gh-pages`, `/ (root)`.

To host it elsewhere, set `YAPWING_FDROID_REMOTE` (the Git address), `YAPWING_FDROID_BRANCH`, and, before `init`, `YAPWING_FDROID_URL`.

## Publish a release

1. In `android/build.gradle.kts`, raise `versionCode` by one and set `versionName`.
2. Write what's new in `fastlane/metadata/android/en-US/changelogs/`, at most 500 characters. Each release has one file per processor: version code 24 needs `241.txt` (phones) and `242.txt` (x86-64), usually with the same text.
3. Commit, then tag the commit with the version name, such as `v0.1-dev.24`.
4. Run `scripts/fdroid-repo.sh build`. It builds and signs the APKs and adds them to the repository on your computer.
5. Run `scripts/fdroid-repo.sh publish`. It shows the APKs and asks before replacing the `gh-pages` branch.

The last three releases stay online, because GitHub Pages allows 1 GB. The name, description, icon and screenshots are in `fastlane/metadata/android`, where F-Droid's own catalogue would also look for them.
