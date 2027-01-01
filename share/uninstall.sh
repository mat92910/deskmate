#!/usr/bin/env bash
# Take Deskmate off this computer again. Avatars you added yourself stay where they are.
cd "$(dirname "$0")"
BIN="$HOME/.local/bin/deskmate"
[[ -x "$BIN" ]] && "$BIN" --quit >/dev/null 2>&1
rm -f "$BIN" "$HOME/.local/share/applications/deskmate.desktop" "$HOME/.config/autostart/deskmate.desktop"
rm -f "$HOME/.local/share/icons/hicolor"/*/apps/deskmate.png
D="$HOME/.local/share/deskmate"
for f in Medea.vrm Sora.vrm Joeph.vrm Erune.vrm Ember.vrm Elaina.vrm deskmate.png; do rm -f "$D/$f"; done
rm -f "$D"/deskmate-*.png
rmdir "$D" 2>/dev/null
rm -f "$HOME/.config/deskmate/settings.json" "$HOME/.local/state/deskmate/stats.json"
rmdir "$HOME/.config/deskmate" "$HOME/.local/state/deskmate" 2>/dev/null
T="Deskmate is gone from this computer."
[[ -d "$D" ]] && T="$T The avatars you added yourself are still in $D."
grep -qas "deskmate" "$HOME"/.local/share/Steam/userdata/*/config/shortcuts.vdf && T="$T She is still listed in your Steam library: right-click her there, then Manage > Remove non-Steam game from your library."
echo "$T"
[[ -t 1 ]] || { command -v kdialog >/dev/null 2>&1 && kdialog --title "Deskmate" --msgbox "$T" 2>/dev/null; }
exit 0
