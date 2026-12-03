#!/bin/bash
# Applies themes through `lookbook` for each desktop and reads them back with that
# desktop's own tools. Run by arch-container-test.sh inside a clean Arch container, as a
# normal user inside `dbus-run-session`, so dconf, xfconfd and the KDE tools work.
set -u
pass=0; fail=0
check() {
    if [ "$2" = "$3" ]; then echo "PASS  $1"; pass=$((pass+1));
    else echo "FAIL  $1: expected [$3], got [$2]"; fail=$((fail+1)); fi
}
info() { LOOKBOOK_DESKTOP=$1 lookbook --info | sed -n "s/^$2: *//p"; }

echo "== GNOME"
LOOKBOOK_DESKTOP=gnome lookbook --set-icons breeze >/dev/null
LOOKBOOK_DESKTOP=gnome lookbook --set-cursor breeze_cursors 32 >/dev/null
check "gsettings icon-theme" "$(gsettings get org.gnome.desktop.interface icon-theme)" "'breeze'"
check "gsettings cursor-theme" "$(gsettings get org.gnome.desktop.interface cursor-theme)" "'breeze_cursors'"
check "gsettings cursor-size" "$(gsettings get org.gnome.desktop.interface cursor-size)" "32"
check "gtk4 settings.ini" "$(grep -c 'gtk-icon-theme-name=breeze' ~/.config/gtk-4.0/settings.ini)" "1"
check "~/.icons/default" "$(grep Inherits ~/.icons/default/index.theme)" "Inherits=breeze_cursors"
check "--info icons" "$(info gnome 'Icon theme')" "breeze"

echo "== Cinnamon"
LOOKBOOK_DESKTOP=cinnamon lookbook --set-icons Adwaita >/dev/null
LOOKBOOK_DESKTOP=cinnamon lookbook --set-cursor Adwaita 48 >/dev/null
check "cinnamon icon-theme" "$(gsettings get org.cinnamon.desktop.interface icon-theme)" "'Adwaita'"
check "cinnamon cursor-theme" "$(gsettings get org.cinnamon.desktop.interface cursor-theme)" "'Adwaita'"
check "cinnamon cursor-size" "$(gsettings get org.cinnamon.desktop.interface cursor-size)" "48"
check "--info cursor" "$(info cinnamon 'Cursor theme')" "Adwaita (size 48)"

echo "== MATE"
LOOKBOOK_DESKTOP=mate lookbook --set-icons breeze-dark >/dev/null
LOOKBOOK_DESKTOP=mate lookbook --set-cursor breeze_cursors 24 >/dev/null
check "mate icon-theme" "$(gsettings get org.mate.interface icon-theme)" "'breeze-dark'"
check "mate cursor-theme" "$(gsettings get org.mate.peripherals-mouse cursor-theme)" "'breeze_cursors'"
check "mate cursor-size" "$(gsettings get org.mate.peripherals-mouse cursor-size)" "24"
check "--info icons" "$(info mate 'Icon theme')" "breeze-dark"

echo "== Xfce"
LOOKBOOK_DESKTOP=xfce lookbook --set-icons breeze >/dev/null
LOOKBOOK_DESKTOP=xfce lookbook --set-cursor Adwaita 40 >/dev/null
check "xfconf IconThemeName" "$(xfconf-query -c xsettings -p /Net/IconThemeName)" "breeze"
check "xfconf CursorThemeName" "$(xfconf-query -c xsettings -p /Gtk/CursorThemeName)" "Adwaita"
check "xfconf CursorThemeSize" "$(xfconf-query -c xsettings -p /Gtk/CursorThemeSize)" "40"
check "--info cursor" "$(info xfce 'Cursor theme')" "Adwaita (size 40)"

echo "== KDE Plasma"
out=$(LOOKBOOK_DESKTOP=kde lookbook --set-icons breeze-dark 2>&1); echo "   $out"
out=$(LOOKBOOK_DESKTOP=kde lookbook --set-cursor Breeze_Light 32 2>&1); echo "   $out"
check "kdeglobals Icons/Theme" "$(kreadconfig6 --file kdeglobals --group Icons --key Theme)" "breeze-dark"
check "kcminputrc cursorTheme (live)" "$(kreadconfig6 --file kcminputrc --group Mouse --key cursorTheme)" "Breeze_Light"
check "kcminputrc cursorSize" "$(kreadconfig6 --file kcminputrc --group Mouse --key cursorSize)" "32"
check "--info icons" "$(info kde 'Icon theme')" "breeze-dark"
check "--info cursor" "$(info kde 'Cursor theme')" "Breeze_Light (size 32)"
# Re-applying the same cursor with a new size.
out=$(LOOKBOOK_DESKTOP=kde lookbook --set-cursor Breeze_Light 48 2>&1); echo "   $out"
check "kcminputrc size change" "$(kreadconfig6 --file kcminputrc --group Mouse --key cursorSize)" "48"
# A theme Plasma's tool refuses because it is marked hidden.
out=$(LOOKBOOK_DESKTOP=kde lookbook --set-cursor Adwaita 24 2>&1); echo "   $out"
check "kcminputrc hidden theme" "$(kreadconfig6 --file kcminputrc --group Mouse --key cursorTheme)" "Adwaita"
LOOKBOOK_DESKTOP=kde lookbook --set-icons Adwaita >/dev/null 2>&1
check "kdeglobals hidden icon theme" "$(kreadconfig6 --file kdeglobals --group Icons --key Theme)" "Adwaita"

echo "== Other (plain compositor, no desktop settings)"
rm -rf ~/.config/gtk-3.0 ~/.config/gtk-4.0 ~/.icons
LOOKBOOK_DESKTOP=other lookbook --set-icons Adwaita >/dev/null
LOOKBOOK_DESKTOP=other lookbook --set-cursor breeze_cursors 24 >/dev/null
check "gtk3 settings.ini icons" "$(grep -c 'gtk-icon-theme-name=Adwaita' ~/.config/gtk-3.0/settings.ini)" "1"
check "gtk3 settings.ini cursor" "$(grep -c 'gtk-cursor-theme-name=breeze_cursors' ~/.config/gtk-3.0/settings.ini)" "1"
check "~/.icons/default" "$(grep Inherits ~/.icons/default/index.theme)" "Inherits=breeze_cursors"

echo "== Error handling"
LOOKBOOK_DESKTOP=gnome lookbook --set-icons NoSuchTheme >/dev/null 2>&1; check "unknown theme exits 1" "$?" "1"
LOOKBOOK_DESKTOP=gnome lookbook --set-cursor breeze >/dev/null 2>&1; check "icon-only theme as cursor exits 1" "$?" "1"

echo
echo "$pass passed, $fail failed"
[ "$fail" -eq 0 ]
