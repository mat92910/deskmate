#!/usr/bin/env bash
# Build and install Deskmate for the current user.
#   ./install.sh              install
#   ./install.sh --autostart  install and start at login
#   ./install.sh --steam      install and add her to the Steam library, for Gaming Mode
#   (--update: started by the app itself; asks nothing and opens no windows)
set -euo pipefail
cd "$(dirname "$0")"

QUIET=""
[[ " $* " == *" --update "* ]] && QUIET=yes

# (double-clicked, there's no terminal to read: say it in a window)
say() {
    echo "$*"
    [[ -t 1 || -n "$QUIET" ]] || { command -v kdialog >/dev/null 2>&1 && kdialog --title "Deskmate" --msgbox "$*" 2>/dev/null; } || true
}
trap 'say "Something went wrong, and she is not installed. Run install.sh in a terminal (Konsole) to see what."' ERR

BIN="$HOME/.local/bin/deskmate"
if [[ -f deskmate && ! -d src ]]; then
    # ready made, as sent to friends
    if [[ "$(uname -m)" != x86_64 ]]; then
        say "This is for ordinary 64-bit PCs (x86_64); yours is $(uname -m)."
        exit 1
    fi
    install -Dm755 deskmate "$BIN"
else
    if ! command -v cargo >/dev/null 2>&1; then
        echo "Rust isn't installed. Install it with:"
        echo "    sudo pacman -S --needed rustup base-devel && rustup default stable"
        exit 1
    fi
    cargo build --release
    # (Cargo may be set to build somewhere other than ./target)
    install -Dm755 "${CARGO_TARGET_DIR:-target}/release/deskmate" "$BIN"
fi
# Deskmate used to be called medea-deskmate: what an older copy left moves to the new name
WAS="$HOME/.local/bin/medea-deskmate"
if [[ -x "$WAS" ]]; then
    "$WAS" --quit 2>&1 | grep -q "asked" && RESTART=yes
    for _ in $(seq 50); do "$WAS" --running && sleep 0.1 || break; done
fi
for d in "$HOME/.local/share" "${XDG_CONFIG_HOME:-$HOME/.config}" "${XDG_STATE_HOME:-$HOME/.local/state}"; do
    # (never over something that's there already)
    if [[ -d "$d/medea-deskmate" && ! -e "$d/deskmate" ]]; then
        mv "$d/medea-deskmate" "$d/deskmate"
    fi
done
rm -f "$WAS" "$HOME/.local/share/applications/medea-deskmate.desktop" "$HOME/.local/share/deskmate/medea-deskmate.png" "$HOME/.local/share/icons/hicolor"/*/apps/medea-deskmate.png
if [[ -f "$HOME/.config/autostart/medea-deskmate.desktop" ]]; then
    rm -f "$HOME/.config/autostart/medea-deskmate.desktop"
    set -- "$@" --autostart
fi
# Sora used to be called Knight: the installed copy takes the new name
OLD="$HOME/.local/share/deskmate/Knight.vrm"
[[ -f Sora.vrm && ! -f Knight.vrm && -f "$OLD" ]] && mv -f "$OLD" "${OLD%Knight.vrm}Sora.vrm"
for vrm in *.vrm avatars/*.vrm; do
    [[ -f "$vrm" ]] && install -Dm644 "$vrm" "$HOME/.local/share/deskmate/$(basename "$vrm")"
done

# app icon: every standard size in the icon theme, plus a file the launcher points at directly
ICONS="$HOME/.local/share/icons/hicolor"
for size in 16 22 24 32 48 64 128 256; do
    install -Dm644 "assets/medea-$size.png" "$ICONS/${size}x${size}/apps/deskmate.png"
done
install -Dm644 assets/medea.png "$ICONS/512x512/apps/deskmate.png"
ICON_FILE="$HOME/.local/share/deskmate/deskmate.png"
install -Dm644 assets/medea.png "$ICON_FILE"

DESKTOP="$HOME/.local/share/applications/deskmate.desktop"
# (whoever was chosen for the icon stays)
CHOSEN="$(sed -n 's/^Icon=//p' "$DESKTOP" 2>/dev/null | head -1 || true)"
[[ "$CHOSEN" == "$HOME/.local/share/deskmate/deskmate-"*.png && -f "$CHOSEN" ]] && ICON_FILE="$CHOSEN"
mkdir -p "$(dirname "$DESKTOP")"

# right-clicking her launcher (pinned to the taskbar, or in the app menu) offers every installed avatar too
AVATAR_IDS="" AVATAR_ACTIONS="" AVATAR_NAMES="" n=0
for vrm in "$HOME/.local/share/deskmate"/*.vrm; do
    [[ -f "$vrm" ]] || continue
    name="$(basename "${vrm%.*}")"
    [[ "$name" == *$'\n'* ]] && continue
    n=$((n + 1))
    # quoting rules of the desktop entry format: the argument's own escapes first, then the string's
    arg="$(printf '%s' "$name" | sed -e 's/[\\"`$]/\\&/g' -e 's/\\/\\\\/g' -e 's/%/%%/g')"
    AVATAR_IDS+="Avatar$n;"
    AVATAR_NAMES+="${AVATAR_NAMES:+, }$name"
    AVATAR_ACTIONS+="
[Desktop Action Avatar$n]
Name=Change to ${name//\\/\\\\}
Exec=$BIN --as \"$arg\"
"
done
cat > "$DESKTOP" <<EOF
[Desktop Entry]
Type=Application
Name=Deskmate
Comment=Your desktop companion
Exec=$BIN
Icon=$ICON_FILE
Categories=Utility;
Actions=${AVATAR_IDS}Toggle;Quit;
$AVATAR_ACTIONS
[Desktop Action Toggle]
Name=Hide or bring her back
Exec=$BIN --toggle

[Desktop Action Quit]
Name=Quit
Exec=$BIN --quit
EOF

# make Plasma pick up the new icon and launcher entry straight away
touch "$ICONS"
command -v gtk-update-icon-cache >/dev/null 2>&1 && gtk-update-icon-cache -q -t -f "$ICONS" 2>/dev/null || true
command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database -q "$(dirname "$DESKTOP")" 2>/dev/null || true
for k in kbuildsycoca6 kbuildsycoca5; do
    command -v "$k" >/dev/null 2>&1 && { "$k" >/dev/null 2>&1 || true; break; }
done

if [[ " $* " == *" --autostart "* ]]; then
    install -Dm644 "$DESKTOP" "$HOME/.config/autostart/deskmate.desktop"
    echo "She'll start when you log in."
fi

# In Gaming Mode she's opened from the Steam library. Steam adds her itself when it's asked to in this way
# (the same as "Add to Steam" in SteamOS's own menus).
in_steam() { grep -qas "deskmate" "$HOME"/.local/share/Steam/userdata/*/config/shortcuts.vdf "$HOME"/.steam/steam/userdata/*/config/shortcuts.vdf; }
add_to_steam() {
    local LC_ALL=C url="" c i
    for ((i = 0; i < ${#DESKTOP}; i++)); do
        c="${DESKTOP:i:1}"
        [[ "$c" == [A-Za-z0-9._~-] ]] || printf -v c '%%%02X' "'$c"
        url+="$c"
    done
    touch /tmp/addnonsteamgamefile
    setsid steam "steam://addnonsteamgame/$url" >/dev/null 2>&1 </dev/null &
    # (Steam may have to start first)
    for ((i = 0; i < ${STEAM_WAIT:-60}; i++)); do in_steam && return 0; sleep 1; done
    return 1
}
STEAM_NOTE=""
if command -v steam >/dev/null 2>&1 && ! in_steam; then
    ASK="Add her to your Steam library too? Then you can open her in Gaming Mode, and she walks about on top of your games."
    want=no
    if [[ " $* " == *" --steam "* ]]; then
        want=yes
    elif [[ ! -d src && -z "$QUIET" ]]; then
        if [[ -t 0 && -t 1 ]]; then
            read -rp "$ASK [Y/n] " a || a=n
            [[ "$a" == [nN]* ]] || want=yes
        elif command -v kdialog >/dev/null 2>&1; then
            kdialog --title "Deskmate" --yesno "$ASK" 2>/dev/null && want=yes
        fi
    fi
    if [[ $want == yes ]]; then
        echo "Asking Steam to add her..."
        if add_to_steam; then
            STEAM_NOTE=" She's in your Steam library now, under Non-Steam."
        else
            STEAM_NOTE=" Steam hasn't added her (yet). If she isn't in your library: in Steam choose Games > Add a Non-Steam Game, tick Deskmate, and click Add."
        fi
    fi
fi

DONE="Installed $("$BIN" --version). Avatars: $AVATAR_NAMES.$STEAM_NOTE"
echo
echo "$DONE"
trap - ERR

# a copy that's already running is still the old version: swap it for the new one
if "$BIN" --quit 2>&1 | grep -q "asked"; then
    for _ in $(seq 50); do "$BIN" --running && sleep 0.1 || break; done
    if "$BIN" --running; then
        echo "The old copy is still running: choose Quit from her tray menu, then start her again."
    elif [[ -n "${WAYLAND_DISPLAY:-}" ]]; then
        setsid "$BIN" >/dev/null 2>&1 </dev/null &
        echo "She was running, so she has been restarted as the new version."
    fi
elif [[ -n "${RESTART:-}" && -n "${WAYLAND_DISPLAY:-}" ]]; then
    setsid "$BIN" >/dev/null 2>&1 </dev/null &
    echo "She was running, so she has been restarted as the new version."
elif [[ "${XDG_CURRENT_DESKTOP:-}" == *GNOME* || -z "${WAYLAND_DISPLAY:-}" && -n "${DISPLAY:-}" ]]; then
    # (nothing is started on a desktop she can't be on)
    say "$DONE But on the desktop she needs a KDE Plasma desktop on Wayland, and this one isn't. Log out and choose \"Plasma (Wayland)\" on the login screen. On SteamOS, update to version 3.8 or later: its desktop mode is right by itself."
    exit 0
elif [[ -n "${WAYLAND_DISPLAY:-}" && ! -d src ]]; then
    setsid "$BIN" >/dev/null 2>&1 </dev/null &
    say "$DONE She's on her way in. Next time, start her from the app menu: Deskmate."
else
    echo "Start her from the app launcher (Deskmate) or run: $BIN"
fi
echo "Her icon is in the system tray: left-click hides her or brings her back; right-click for"
echo "Avatar, App icon, Size, FPS target, Usage stats and Quit."
