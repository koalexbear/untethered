# Local package: build the current checkout's committed Rust frontend.
# The version names that commit (0.1.0.r<commit count>.g<short hash>), so
# pacman and paru see every new commit as an upgrade. No pkgver() function:
# makepkg would write its result over this line.
pkgname=untethered
_commit=$(git -C "$startdir" rev-parse HEAD)
pkgver=0.1.0.r$(git -C "$startdir" rev-list --count "$_commit").g$(git -C "$startdir" rev-parse --short=7 "$_commit")
pkgrel=1
pkgdesc='Native Rust/Iced Matrix client'
arch=('x86_64')
conflicts=('gomuks-native' 'unteathered')
replaces=('gomuks-native' 'unteathered')
url='https://github.com/koalexbear/untethered'
license=('AGPL-3.0-or-later' 'OFL-1.1' 'MIT' 'BSD-3-Clause')
optdepends=('xdg-desktop-portal: file pickers, file drops, window sharing and camera access'
            'ffmpeg: import WebM clips as animated stickers'
            'gst-plugin-pipewire: read portal-authorized camera and window streams'
            'gst-plugins-good: MP4 and WebM videos in the media viewer'
            'gst-libav: H.264 and other video codecs in the media viewer'
            'libpulse: microphone capture and playback for encrypted DM calls'
            'gnome-shell-extension-appindicator: the system tray icon on GNOME')
depends=('ca-certificates' 'fontconfig' 'gcc-libs' 'glibc' 'gstreamer' 'gst-plugins-base-libs'
         'libpipewire' 'libx11' 'libxcb' 'libxcursor' 'libxi' 'libxkbcommon-x11' 'libxrandr' 'wayland')
makedepends=('cargo' 'git' 'clang' 'glib2' 'cmake' 'protobuf' 'libva')
options=('!debug' '!lto')
# Keep function names in panic backtraces. makepkg treats PIEs as shared objects.
STRIP_SHARED='--strip-debug'
STRIP_BINARIES='--strip-debug'

# WebRTC uses the CUDA driver headers and loads GPU drivers at runtime.
_cuda_archive=cuda_cudart-linux-x86_64-12.9.79-archive
source=("untethered-src::git+file://$startdir#commit=$_commit"
        "https://developer.download.nvidia.com/compute/cuda/redist/cuda_cudart/linux-x86_64/$_cuda_archive.tar.xz")
sha256sums=('SKIP'
            '1f6ad42d4f530b24bfa35894ccf6b7209d2354f59101fd62ec4a6192a184ce99')

build() {
    cd "$srcdir/untethered-src/rust-client"
    export CUDA_HOME="$srcdir/$_cuda_archive"
    cargo build --release --locked --target-dir "$srcdir/target" -j "${UNTETHERED_BUILD_JOBS:-3}"

    # Check the linked binary before makepkg strips it. Other Cargo builds
    # can leave stale WebRTC archives in the same target directory.
    local factory
    nm -C --defined-only "$srcdir/target/release/untethered-iced" > "$srcdir/yapwing-symbols"
    for factory in VAAPIVideoEncoderFactory NvidiaVideoEncoderFactory NvidiaVideoDecoderFactory; do
        if ! grep -Fq "webrtc::${factory}::IsSupported()" "$srcdir/yapwing-symbols"; then
            error "Missing WebRTC codec factory: $factory"
            return 1
        fi
    done
}

check() {
    cd "$srcdir/untethered-src/rust-client"
    export CUDA_HOME="$srcdir/$_cuda_archive"
    cargo test --release --locked --target-dir "$srcdir/target" -j "${UNTETHERED_BUILD_JOBS:-3}"
}

package() {
    cd "$srcdir/untethered-src"
    install -Dm755 "$srcdir/target/release/untethered-iced" "$pkgdir/usr/bin/untethered"
    install -Dm755 "$srcdir/target/release/untethered-cameras" "$pkgdir/usr/lib/untethered/untethered-cameras"
    install -Dm755 "$srcdir/target/release/untethered-system-audio" "$pkgdir/usr/lib/untethered/untethered-system-audio"
    install -Dm644 io.github.koalexbear.Untethered.desktop "$pkgdir/usr/share/applications/io.github.koalexbear.Untethered.desktop"
    install -Dm644 packaging/linux/yapwing.svg "$pkgdir/usr/share/icons/hicolor/scalable/apps/io.github.koalexbear.Untethered.svg"
    install -Dm644 LICENSE "$pkgdir/usr/share/licenses/untethered/LICENSE"
    install -Dm644 rust-client/assets/LICENSE "$pkgdir/usr/share/licenses/untethered/Liberation-fonts"
    install -Dm644 rust-client/vendor/smithay-clipboard/LICENSE "$pkgdir/usr/share/licenses/untethered/smithay-clipboard"
    # RNNoise (nnnoiseless), Strong noise suppression in calls: BSD-3-Clause
    # asks binaries to carry its notice.
    install -Dm644 rust-client/licenses/nnnoiseless "$pkgdir/usr/share/licenses/untethered/nnnoiseless"
}
