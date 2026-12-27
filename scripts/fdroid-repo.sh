#!/usr/bin/env bash
# Yapwing's own F-Droid repository (docs/fdroid.md).
#   init      create the signing keys, once
#   build     build and sign the release, and add it to the repository
#   publish   put the repository on the web (asks first)
# YAPWING_FDROID holds the keys and the repository; keep it private and backed up.
set -euo pipefail
umask 077
root=$(cd "$(dirname "$0")/.." && pwd)
dir=${YAPWING_FDROID:-${XDG_DATA_HOME:-$HOME/.local/share}/yapwing-fdroid}
url=${YAPWING_FDROID_URL:-https://koalexbear.github.io/untethered/fdroid/repo}
remote=${YAPWING_FDROID_REMOTE:-https://github.com/koalexbear/untethered.git}
branch=${YAPWING_FDROID_BRANCH:-gh-pages}
id=io.github.koalexbear.yapwing
export ANDROID_HOME=${ANDROID_HOME:-$HOME/Android/Sdk}

die() { echo "$*" >&2; exit 1; }
fdroid() { (cd "$dir" && uvx -q --from fdroidserver==2.4.6 fdroid "$@"); }
has_keys() { [[ -f $dir/config.yml && -f $dir/keystore.p12 ]] || die "No keys in $dir. Run: $0 init"; }

case ${1:-} in
init)
    # New keys would end updates for everyone who installed with the old ones.
    [[ ! -e $dir/config.yml && ! -e $dir/keystore.p12 ]] || die "$dir already has keys."
    mkdir -p "$dir"
    YAPWING_PASS=$(openssl rand -hex 24)
    export YAPWING_PASS
    for alias in yapwing repo; do
        keytool -genkeypair -keystore "$dir/keystore.p12" -storetype PKCS12 -alias "$alias" \
            -keyalg RSA -keysize 4096 -validity 10000 -dname "CN=Yapwing $alias" \
            -storepass:env YAPWING_PASS -keypass:env YAPWING_PASS 2>/dev/null
    done
    cat > "$dir/config.yml" <<CONFIG
repo_url: $url
repo_name: Yapwing
repo_description: Releases of Yapwing, a Matrix chat app, from its developers.
repo_icon: icon.png
# Two APKs a release: the last three stay online. GitHub Pages allows 1 GB.
archive_older: 6
keystore: keystore.p12
repo_keyalias: repo
keystorepass: $YAPWING_PASS
keypass: $YAPWING_PASS
keydname: CN=Yapwing repo
CONFIG
    echo "Created the keys in $dir. Back up that folder now: without it nobody can be sent an update."
    ;;
build)
    has_keys
    [[ -z $(git -C "$root" status --porcelain -- android fastlane) || -n ${YAPWING_DIRTY:-} ]] ||
        die "Commit your changes in android/ and fastlane/ first, so the release can be traced to a commit."
    pass=$(sed -n 's/^keystorepass: //p' "$dir/config.yml")
    apks=$root/android/build/outputs/apk/release
    rm -rf "$apks"
    (cd "$root/android" &&
        UNTETHERED_ANDROID_KEYSTORE=$dir/keystore.p12 UNTETHERED_ANDROID_KEY_ALIAS=yapwing \
        UNTETHERED_ANDROID_STORE_PASSWORD=$pass UNTETHERED_ANDROID_KEY_PASSWORD=$pass \
        ./gradlew assembleRelease -PsplitApks)
    aapt=$(printf '%s\n' "$ANDROID_HOME"/build-tools/*/aapt | sort -V | tail -1)
    mkdir -p "$dir/repo" "$dir/metadata"
    for apk in "$apks"/*.apk; do
        badging=$("$aapt" dump badging "$apk")
        code=$(sed -n "s/^package:.* versionCode='\([0-9]*\)'.*/\1/p" <<<"$badging")
        [[ $badging == "package: name='$id'"* && -n $code ]] || die "$apk isn't a release of $id."
        [[ -f $root/fastlane/metadata/android/en-US/changelogs/$code.txt ]] ||
            die "Write what's new in fastlane/metadata/android/en-US/changelogs/$code.txt first."
        new=$dir/repo/${id}_$code.apk
        [[ ! -e $dir/archive/${new##*/} ]] || die "Version code $code was already released."
        [[ ! -e $new ]] || cmp -s "$apk" "$new" ||
            die "Version code $code is already in the repository. Raise versionCode in android/build.gradle.kts."
        cp "$apk" "$new"
    done
    {
        cat "$root/fastlane/$id.yml"
        # F-Droid shows what's new only for versions listed here, oldest first.
        echo "Builds:"
        for apk in $(find "$dir/repo" "$dir/archive" -name "${id}_*.apk" 2>/dev/null | awk -F_ '{print $NF, $0}' | sort -n | cut -d" " -f2-); do
            code=${apk##*_} code=${code%.apk}
            name=$("$aapt" dump badging "$apk" | sed -n "s/^package:.* versionName='\([^']*\)'.*/\1/p")
            printf '  - versionName: %s\n    versionCode: %s\n    commit: v%s\n' "$name" "$code" "$name"
        done
        printf 'CurrentVersion: %s\nCurrentVersionCode: %s\n' "$name" "$code"
    } > "$dir/metadata/$id.yml"
    rm -rf "${dir:?}/metadata/$id"
    cp -r "$root/fastlane/metadata/android" "$dir/metadata/$id"
    cp "$root/fastlane/metadata/android/en-US/images/icon.png" "$dir/icon.png"
    fdroid update
    echo "The repository is in $dir/repo. Nothing is public yet: $0 publish"
    ;;
publish)
    has_keys
    [[ -f $dir/repo/entry.jar ]] || die "Nothing to publish. Run: $0 build"
    fingerprint=$(keytool -list -keystore "$dir/keystore.p12" -alias repo -storepass:file \
        <(sed -n 's/^keystorepass: //p' "$dir/config.yml") | sed -n 's/.*SHA-256): //p' | tr -d :)
    ls -lh "$dir/repo"/*.apk
    read -rp "Replace branch $branch of $remote with this repository? [y/N] " answer
    [[ $answer == y ]] || die "Nothing published."
    # One commit, replaced each time: old APKs would otherwise pile up in the history.
    site=$(mktemp -d)
    trap 'rm -rf "$site"' EXIT
    umask 022
    mkdir "$site/fdroid"
    # Only the public half: never config.yml or the keystore.
    cp -r "$dir/repo" "$site/fdroid/repo"
    # Logs of the runs on this computer, with its paths.
    rm -rf "$site/fdroid/repo/status"
    touch "$site/.nojekyll"
    git -C "$site" init -q -b "$branch"
    git -C "$site" add -A
    git -C "$site" -c user.name="$(git -C "$root" config user.name)" \
        -c user.email="$(git -C "$root" config user.email)" commit -qm "Publish the F-Droid repository"
    # The GitHub CLI's login, if git has none of its own.
    git -C "$site" -c credential.helper='!gh auth git-credential' push --force "$remote" "$branch"
    echo "Add this address in F-Droid under Settings > Repositories:"
    echo "$url?fingerprint=$fingerprint"
    ;;
*) sed -n '2,6s/^# \?//p' "$0"; exit 2 ;;
esac
