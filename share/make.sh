#!/usr/bin/env bash
# Makes the packages to send to other people, into the folder "To send to friends":
#   one for SteamOS, CachyOS and other Linux with KDE Plasma, one for Windows.
# What the app itself fetches to update goes into "for updates" there. share/publish.py puts all of it online.
# Needs: Docker (the Linux one is built in an older Debian, so that it also runs on systems older than
# this one) and, for Windows, Rust's x86_64-pc-windows-gnu target, LLVM, and mingw-w64's files in
# ~/.cache/medea-mingw (see share/windows/ld.sh).
set -euo pipefail
cd "$(dirname "$0")/.."
V="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"
OUT="$PWD/To send to friends"; W="$(mktemp -d)"; trap 'rm -rf "$W"' EXIT
CACHE="$HOME/.cache"; REG="$HOME/.cargo/registry"; MING="$CACHE/medea-mingw"
mkdir -p "$OUT/for updates" "$W/avatars" "$CACHE/medea-linux-target"
python3 share/avatars.py "$W/avatars" Medea.vrm Sora.vrm Joeph.vrm Erune.vrm

linux() {
    docker run --rm --network none -u "$(id -u):$(id -g)" -e HOME=/tmp -e CARGO_HOME=/cargo -e CARGO_TARGET_DIR=/target \
        -e RUSTFLAGS="-C strip=symbols --remap-path-prefix=/cargo/registry/src=lib --remap-path-prefix=/src=app --remap-path-prefix=/target=out" \
        -v "$REG":/cargo/registry:ro -v "$(rustc --print sysroot)":/rust:ro -v "$PWD":/src:ro -v "$CACHE/medea-linux-target":/target \
        -w /src --entrypoint sh php:8.2-cli -c 'PATH=/rust/bin:$PATH cargo build --release --offline --locked' 2>&1 | grep -E "^error|Finished" -A8
    local D="$W/deskmate-$V-linux"
    mkdir -p "$D/licenses"
    cp "$CACHE/medea-linux-target/release/deskmate" install.sh share/uninstall.sh "$D/"
    chmod 755 "$D"/{deskmate,install.sh,uninstall.sh}
    cp -r assets "$D/"; rm -f "$D/assets/glove.bin"
    cp -r "$W/avatars" "$D/avatars"
    cp "share/read me linux.txt" "$D/READ ME FIRST.txt"
    cp licenses/Apache-2.0.txt "$D/licenses/"
    python3 share/licenses.py x86_64-unknown-linux-gnu "$D/licenses/libraries.txt"
    cp "$(rustc --print sysroot)/share/doc/rust/COPYRIGHT-library.html" "$D/licenses/rust.html"
    chmod -R u+rwX,go+rX "$D"
    tar -C "$W" --owner=0 --group=0 --numeric-owner -czf "$OUT/deskmate-$V-linux.tar.gz" "$(basename "$D")"
    # (for the app's own updates: the same without the avatars)
    tar -C "$W" --format=ustar --owner=0 --group=0 --numeric-owner --exclude="$(basename "$D")/avatars" -czf "$OUT/for updates/deskmate-$V-linux-app.tar.gz" "$(basename "$D")"
}

windows() {
    mkdir -p "$MING/bin" "$MING/icon"; ln -sf "$(command -v llvm-dlltool)" "$MING/bin/x86_64-w64-mingw32-dlltool"
    python3 share/windows/icon.py "$MING/icon" "$V"; (cd "$MING/icon" && llvm-rc /C 65001 /FO medea.res medea.rc >/dev/null)
    PATH="$MING/bin:$PATH" CARGO_TARGET_DIR="$CACHE/medea-win-target" CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER="$PWD/share/windows/ld.sh" \
        CARGO_TARGET_X86_64_PC_WINDOWS_GNU_RUSTFLAGS="-C linker-flavor=ld -C strip=symbols -C link-arg=$MING/icon/medea.res --remap-path-prefix=$REG/src=lib --remap-path-prefix=$PWD=app --remap-path-prefix=$CACHE=out" \
        cargo build --release --locked --target x86_64-pc-windows-gnu 2>&1 | grep -E "^error|Finished" -A8
    local D="$W/Deskmate" M="$MING/root/usr"
    mkdir -p "$D/licenses"
    cp "$CACHE/medea-win-target/x86_64-pc-windows-gnu/release/deskmate.exe" "$D/Deskmate.exe"
    cp "$M/lib/gcc/x86_64-w64-mingw32/14-posix/libgcc_s_seh-1.dll" "$M/x86_64-w64-mingw32/lib/libwinpthread-1.dll" "$D/"
    cp -r "$W/avatars" "$D/avatars"
    sed 's/$/\r/' "share/read me windows.txt" > "$D/READ ME FIRST.txt"
    cp licenses/Apache-2.0.txt "$D/licenses/"
    python3 share/licenses.py x86_64-pc-windows-gnu "$D/licenses/libraries.txt"
    cp "$(rustc --print sysroot)/share/doc/rust/COPYRIGHT-library.html" "$D/licenses/rust.html"
    cat "$M"/share/doc/*/copyright > "$D/licenses/libgcc and winpthread (the two .dll files).txt"
    python3 - "$D" "$OUT/deskmate-$V-windows.zip" <<'P'
import sys,os,zipfile
d,o=sys.argv[1:]; b=os.path.dirname(d)
with zipfile.ZipFile(o,'w',zipfile.ZIP_DEFLATED,compresslevel=9) as z:
    for r,_,fs in sorted(os.walk(d)):
        for f in sorted(fs): z.write(os.path.join(r,f),os.path.relpath(os.path.join(r,f),b))
P
    tar -C "$W" --format=ustar --owner=0 --group=0 --numeric-owner --exclude=Deskmate/avatars -czf "$OUT/for updates/deskmate-$V-windows-app.tar.gz" Deskmate
}
for w in ${1:-linux windows}; do "$w"; done
# nothing of whoever made them may be in the programs, but for the address updates come from (the avatars name
# their maker on purpose)
if grep -laP "(?<!github\.com/)$(id -un)" "$CACHE/medea-linux-target/release/deskmate" "$CACHE/medea-win-target/x86_64-pc-windows-gnu/release/deskmate.exe"; then echo "(!) your user name is in the program above"; exit 1; fi
ls -lh "$OUT"
