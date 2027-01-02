# Try Yapwing on Android

The prototype runs on 64-bit ARM phones and x86-64 emulators with Android 9 or later. It has a native Compose UI over the Kotlin bindings to the Matrix Rust SDK. It uses the same homeserver and account as the desktop app; signing in adds a separate Matrix device.

See the [Android roadmap to desktop parity](android-roadmap.md) for what works on a phone, what to build next, and how to verify each milestone.

## Install

To install a finished release instead of building one, add [Yapwing’s F-Droid repository](fdroid.md#install-from-it).

GitHub also [builds every change to the Android app](https://github.com/koalexbear/yapwing/actions/workflows/android.yml?query=branch%3Amain+is%3Asuccess). Sign in to GitHub, open the newest run and download `yapwing-android-arm64-v8a.apk` for a phone. It’s the same app as the release, but each build is signed with a throwaway key. Android therefore won’t install it over a release or over another of these builds: uninstall that first, which signs you out. Use it for testing, and F-Droid for the app you keep.

To build it, you need JDK 17 or 21, the Android SDK (platform 35 and build-tools 35.0.0), and a USB-debugging phone or a running emulator. Then run:

```sh
cd android
export ANDROID_HOME="$HOME/Android/Sdk"   # if installed here
./gradlew installPreview
```

Look for **Yapwing Preview** and the bird icon in the launcher. To sideload instead, `./gradlew assemblePreview` produces `build/outputs/apk/preview/YapwingAndroid-preview.apk`. Preview builds optimize the UI and use the local debug signing key. If you have an earlier Untethered preview signed with the same key, install over it to keep your session and drafts. Use `installDebug` for attaching a debugger, and `installPreview` for measuring scrolling.

To compare scrolling on a phone, open a scrollable room list or conversation and run `python qa_scroll.py DEVICE_SERIAL` from `android/`. It runs the same swipes each time and prints Android’s missed frame deadlines and frame-time percentiles. Use the same content and repeat separately with sync quiet and while another client sends messages.

For a signed release, supply `UNTETHERED_ANDROID_KEYSTORE` (absolute path), `UNTETHERED_ANDROID_KEY_ALIAS`, `UNTETHERED_ANDROID_STORE_PASSWORD` and `UNTETHERED_ANDROID_KEY_PASSWORD` through the build environment, then run `./gradlew assembleRelease` or `bundleRelease`. Without a keystore the release is unsigned. A release (`io.github.koalexbear.yapwing`) and a preview (`chat.untethered.android`) are separate apps, each with its own sign-in. To publish releases, see [Yapwing’s F-Droid repository](fdroid.md).

## Try a conversation

1. Enter your homeserver and choose **Continue in browser**, or use password sign-in on servers that offer it. Return to Yapwing after sign-in. If Android killed the app *during* browser sign-in, start the sign-in flow again.
2. Open **Account → Verify with another device**. Accept the request on an already verified device signed in to the same Matrix account. Compare all seven emoji in order and choose **They match** on both devices only if they agree. If you don’t have another verified device, choose **Use recovery key instead**. The session and SDK store key are protected by Android Keystore.
3. Use **All rooms**, **DMs**, **Unread**, or room search to find a conversation. Open a room, type a message, and tap **Send**. Swipe left across a message to reply, or tap it and choose **Reply**. Both open the keyboard and keep any text you’ve already typed. Tap a received image to zoom and pan, or a file card for **Save original** and **Share**. Back closes the viewer in place.
4. Scroll toward the top of a conversation to load older messages without losing your place. If a request fails, tap **Retry** at the top. **Beginning of available history** means the homeserver has no earlier page for this session.
5. Tap a message for actions. Choose a quick reaction at the top or tap **+** for another reaction. Scroll the sheet to edit your own text, delete with confirmation, forward, or copy text and links. **Select messages** copies a range in reading order. In the composer, pick an `@` suggestion to notify a member, or use `#`, `:` and `/` for channels, common emoji and commands. An unsent draft belongs to its room and survives restarting the app.
6. Tap **+** in Rooms to start an encrypted conversation, preview a room address or Matrix link, or explore the public directory. Invites appear above conversations with **Accept** and **Decline**. **Account → Blocked people** manages the account’s Matrix ignore list.
7. When you’re at the bottom, new messages appear automatically, including after opening the latest notification. Scroll up to read older messages without losing your place when a message arrives. Tap the quoted part of a reply to jump to the original message. **Return to reading** goes back; **Jump to present** skips ahead from older history. Yapwing remembers the last room and reading position on this phone. Older rooms in a verified upgrade chain appear above an upgrade divider and are read-only.
8. When you belong to a space, the left sidebar lists **Rooms**, **DMs**, **Unread** and your spaces. Tap a space to browse its channels. The last channel you opened there is highlighted. Use the menu above **Account** for folders and search. Collapsed categories keep unread channels visible. If you manage channels, use the row menu to move one up, down, or to another category.
9. In a room, **⋮ → Room discussions** lists pins and threads and lets you create a poll. DMs with voice and video buttons also have **Search messages** in this menu. Tap a message for **Open thread** or, when permitted, **Pin message**. Thread replies stay in the thread. Poll authors can hide results until they explicitly end a poll.
10. Use **Search messages** in a room or under Rooms search. Results come from the encrypted index on this device. Choose room/space/all scope, **Mentions**, or filters such as `from:mira has:image after:2026-01-01`. **Index older history** opts into a background sweep; **Pause history indexing** stops it. Tap a result to open its event.
11. Use **+** to stage files (up to ten). The caption goes with the first file. **Edit image** lets you drag a crop, check its preview or trim GIF frames before sending. The microphone in an empty composer records a voice note on Android 10+. Tap **Play** on audio or video to play inline.
12. Open **Account → Profile, appearance and privacy** for themes, text size, compact messages, typing notices, read receipts and account alerts. Theme and text size stay on this device. Tap a room’s name to see its members and notification settings. Encrypted rooms only request link previews after you enable them for that room; enabling them shares the URL with your homeserver. **Space settings** controls inherited alerts, nickname and picture for joined channels in that space.
13. For a new account, enter a homeserver and choose **Create an account** if its authentication provider supports registration. In **Account → Sessions and recovery**, check which device is yours and whether the homeserver has a key backup. Save the recovery key when setting up recovery or replacing a key. **Reset encryption identity** is a different operation: it deletes the previous backup and requires other devices to verify again. OAuth accounts manage device revocation with their provider; password accounts can also confirm **Sign out everywhere** in the app.
14. **Find a conversation → Join → Create a space** starts a private space. Under **Space settings → Manage space**, add encrypted text or voice channels and categories. **Manage room** in a room’s header settings exposes the actions your Matrix role allows: edit room details and local addresses, change posting permissions, manage members or read recent room activity. In a read-only channel you can still read and report a message. **Report message** sends the event ID and your reason to your homeserver, without attaching the decrypted body.
15. Tap **☺** in the composer to insert a custom emoji or browse **Stickers**. Hold a sticker to see it above the grid, then slide to preview others. Lift your finger to dismiss the preview. A short tap sends the sticker. **Manage** edits the packs you have permission to change; you can also open your personal pack under **Account**. Pack pictures can be PNG, JPEG, GIF or WebP up to 1 MiB. **Space appearance** manages the server banner and role colors. The account’s **Profile** tab offers a bio, banner and accent where the homeserver allows those fields.

**Sharing and forwarding:** Share a file from another Android app to **Yapwing**, or tap a message and choose **Forward**. Search by name, Matrix ID, room alias or space. **DMs** shows direct conversations; **Rooms** includes text and voice channels. Check the identity below the name: a direct message can show `@alex:example.org`, while a room named Alex can show its space and `#alex:example.org`. Sharing a file opens a draft. Check **To** before you tap **Send**. When forwarding, select up to five chats and tap **Selected** to review them. For encrypted messages going to a server-readable chat, choose **Review** and explicitly allow forwarding first.

**Messaging and media:** Search the emoji picker by English name or shortcode, or use `:` in the composer. Nearby uncaptioned photos from the same person form a grid. Tap a photo for its original, or hold it for that message’s actions. **Edit image** crops and trims animated WebP and APNG as well as GIF. WebP and APNG edits export an animated PNG; the original stays staged until you apply the edit.

**Space administration:** Under **Space settings → Manage space → Space-wide roles and activity**, preview a member’s old and new power levels in joined rooms, select the rooms, then apply. Each room reports its own outcome. **Activity** reads the space, nested categories and joined channels; filter by channel, actor or action and load older pages.

## Voice calls and screen sharing (experimental)

In a joined, encrypted DM on a verified device, tap the phone or camera beside the name to start a voice or video call. If Yapwing is open, an incoming DM call offers **Answer** and **Decline**. As on Linux, calls need a homeserver advertising a `livekit_service_url` that accepts Matrix OpenID at `/sfu/get`. A WebSocket-only transport advertisement is not sufficient.

When someone publishes through another LiveKit service, Yapwing checks their homeserver’s `/.well-known/matrix/client` advertisement and requests a receive connection at `/get_token`. Your microphone, camera and screen publish only through your own service. If a participant’s service is unavailable, the call bar reports the problem and Yapwing retries while the rest of the call continues.

Opening a voice channel lets you read and send messages without joining the call. Above the composer, check who’s in voice and tap **Join voice**, or tap **Mic on** to switch it off and choose **Join muted**. Android may still ask for microphone permission. Hide the keyboard and clear staged attachments to see these controls. In an encrypted text room, use **⋮ → Start quiet voice chat**. Channel calls don’t ring the room.

The call bar keeps the microphone and red **Hang up** button accessible while you chat. Tap the call name to expand the controls. **Start video** asks for camera permission; **Switch camera** changes lenses. **Audio route** shows where sound is playing. **Call details** shows whether media is going directly or through TURN. **People** shows who is speaking, lets you adjust each person's volume locally, and shows their camera unless you hide it. Minimizing the panel stops receiving camera video without leaving voice. To leave the Matrix room itself, tap the room name below the call bar and choose **Leave room**.

**Share screen** lets you choose capture quality before Android’s consent picker opens. Playback audio is off by default. On Android 10 or later you can include eligible media or game audio from the device; it is mixed into your microphone for everyone in the call, even people who aren't watching. Muting or deafening mutes both. Apps can prohibit playback capture. **Stop sharing** ends the projection and playback capture while voice continues. **Watch screen** and **Stop watching** control reception of another participant’s screen and any separate screen-audio track they publish.

Choose **Start video call** in a DM, or **Answer with video** on a video invitation to enable the camera as you join. Plain **Answer** keeps it off. **Use hold to talk** mutes the microphone until you press and hold; release or leave the active controls to mute it again. Choose **Picture in picture** on a watched screen or participant camera to keep the video over other apps on supported devices.

In **Watch screen**, or **Your share** while presenting, the **Marks** menu starts in **Watch** (view only). Choose **Point** to tap a spot, **Laser** for a short trail, or **Pen** to draw a line that lasts 30 seconds. Touches in the black margins are ignored. **Undo stroke** removes your last line; **Clear mine** removes all your marks on that share. The presenter can **Clear all**. **Off** hides annotations on this device. The marks travel encrypted to other admitted Yapwing devices in the call. They are drawn over the video in the viewer, not sent as taps to the shared app or saved in Matrix history.

To mark a single app you’re sharing from the phone, keep it beside Yapwing in Android split screen. If you switch completely away from the captured app, Android can supply a black picture to both the preview and viewers.

**Marks → Appearance** controls this phone’s overlays: recent click density with a 10-, 30- or 60-second history, opacity, point rings and reduced motion. **Clear my view** clears local history without removing anyone else’s marks.

### Play a game

Tint Hint, the [colour guessing game](calls.md#play-a-game), also works between phones and computers. Tap the call name, then **Play Tint Hint** to invite everyone. When someone else starts a game, the invitation shows above the call bar: tap **Have a look**, then **Join**.

Tap the colour you think it is, or slide your finger until the one shown above it is right, then tap **Guess**. On an upright phone the board is turned so that its colours are large enough to tap: the letters run across and the numbers down. The names are the same for everyone. Turn the phone on its side to see the board as on a computer. Closing or going back only hides the board; the call bar says when it’s your turn.

### Check an update

To check an update with two disposable accounts, place a call in each direction and decline one incoming ring before answering the next. Share a single test app with visibly changing content, leave Yapwing in the background, and check the changes on the receiving client. Then reverse the share and check that **Stop watching** removes the picture without ending voice. Use separate test installs when testing on a phone that already holds an account.

## Notifications when the app is closed

With UnifiedPush registered, a fresh encrypted call invitation in a joined DM can ring when the app is closed. **Answer** opens the call; **Decline** responds without starting the microphone. An expired invitation cannot start a call. Message notifications also offer **Reply** on the unlocked phone. A reply is sent through the room’s Matrix timeline, with its normal encryption and a link to the original event.

Open **Account → Notifications** to check delivery. Android’s permission alone doesn’t set up background alerts. If Android has blocked the app or its **Messages** channel, tap **Android notification settings**. Then choose a delivery method:

- **Enable notifications via UnifiedPush** uses a [Matrix-compatible distributor](https://unifiedpush.org/users/distributors/) such as ntfy. Open the distributor once, grant notification permission in Yapwing and choose the distributor if prompted. Wait for **Notifications registered**. The homeserver must be able to reach `/_matrix/push/v1/notify` on the distributor’s HTTPS origin. **Refresh registration** resubmits the endpoint to the homeserver.
- **Use direct alerts** works without a distributor. While Yapwing is in the background, it listens for messages directly from your homeserver using the same Matrix session and notification rules. Open Yapwing again after restarting your phone or force-stopping the app. Use UnifiedPush for incoming-call notifications.

**Hide “Listening for Matrix messages”:** Under **Account → Notifications**, tap **Hide connection notification**. On the Android screen for **Direct alert connection**, turn off **Show notifications**. Leave **Messages** and the app’s main notification switch on. This hides reconnect notices too. The connection keeps running and can use extra battery. **Stop direct alerts** stops the connection and its message alerts.

If ntfy supplies an HTTP address, Yapwing won’t register it. You can use direct alerts without changing ntfy. To use push instead, configure a suitable HTTPS default server in ntfy, then disable and re-enable UnifiedPush in Yapwing to request a new endpoint.

Message alerts show the sender and a preview, with the room name for group conversations. Yapwing reads the message from your Matrix session on the phone. A UnifiedPush alert may say **New message** while it loads. Spoilers stay hidden, and an encrypted message may show a placeholder if keys are missing. Android’s lock-screen privacy settings control when details are visible.

To try a UnifiedPush cold start, open the room once, go Home, and run `adb shell am kill chat.untethered.android`. Confirm `adb shell pidof chat.untethered.android` prints nothing. From another Matrix account send a mention. Tap the notification, then send another message while the chat is open. It should appear without another tap. Android's **Force stop** disables push delivery until you launch the app again.

Tested on a Pixel 10a (Android 17) with password and Synapse/CAS browser sign-in, recovery-key verification, encrypted chat, and session restoration after process death. The Pixel and an emulator also verified each other using emoji in both directions. Rejecting a mismatch and cancelling an incoming request both left the new session unverified; a fresh comparison could then succeed. The phone reached matrix.org's hosted OAuth form; completing a personal matrix.org login was not tested. With a USB-connected device, run `./gradlew connectedDebugAndroidTest -Pandroid.testInstrumentationRunnerArguments.oauthHomeserver=matrix.org` to check HTTPS discovery, OAuth registration and callback routing without credentials.

Cold-start push delivery was verified on an API 36.1 emulator with local ntfy and on a locked Pixel 10a with a separate ntfy test installation using the public HTTPS gateway. For a disposable local homeserver or gateway, debug and local preview builds also accept HTTP on `127.0.0.1` with `adb reverse`; release builds require HTTPS.
