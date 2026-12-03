#!/usr/bin/env bash
# Checks that everything needed to build Lookbook is installed, before the build starts, and
# says how to get whatever isn't. Run by install.sh and arch/PKGBUILD.
#
# Without it, a missing or outdated library shows up deep in the build output as "The file
# `libadwaita-1.pc` needs to be installed", even when the library is installed and the real
# problem is its version or one of its own dependencies.
set -uo pipefail
cd "$(dirname "$0")"

problems=()
problem() { problems+=("$(printf '%s\n' "$@")"); }
arch=false
command -v pacman >/dev/null && arch=true

# Rust, at the version Cargo.toml asks for.
need=$(sed -n 's/^rust-version = "\(.*\)"/\1/p' Cargo.toml)
have=$(rustc --version 2>/dev/null | cut -d' ' -f2)
if [[ -z $have ]]; then
    if command -v rustup >/dev/null; then
        problem "Rust isn't set up yet." "Fix: rustup default stable"
    elif $arch; then
        problem "Rust isn't installed." "Fix: sudo pacman -S --needed rust"
    else
        problem "Rust isn't installed." "Fix: install Rust $need or newer from your distro, or from https://rustup.rs"
    fi
elif [[ $(printf '%s\n%s\n' "$need" "$have" | sort -V | head -n1) != "$need" ]]; then
    if command -v rustup >/dev/null; then
        fix="rustup update stable"
    elif $arch; then
        fix="sudo pacman -Syu"
    else
        fix="update Rust to $need or newer"
    fi
    problem "Lookbook needs Rust $need or newer, and this system has $have." "Fix: $fix"
fi

if ! command -v cc >/dev/null; then
    if $arch; then
        problem "There's no C compiler." "Fix: sudo pacman -S --needed base-devel"
    else
        problem "There's no C compiler." "Fix: install gcc (build-essential on Debian and Ubuntu)"
    fi
fi

# The libraries, found the same way the build finds them: through pkg-config.
pc=${PKG_CONFIG:-pkg-config}
if ! command -v "$pc" >/dev/null; then
    if $arch; then
        problem "pkg-config isn't installed." "Fix: sudo pacman -S --needed base-devel"
    else
        problem "pkg-config isn't installed." "Fix: install pkg-config (or pkgconf) from your distro"
    fi
else
    # pkg-config module, minimum version, name, Arch package, Fedora package, Debian/Ubuntu package
    for lib in "gtk4 4.16 GTK gtk4 gtk4-devel libgtk-4-dev" \
               "libadwaita-1 1.7 libadwaita libadwaita libadwaita-devel libadwaita-1-dev"; do
        read -r module min name pkg fedora debian <<<"$lib"
        errors=$("$pc" --print-errors --exists "$module >= $min" 2>&1) && continue
        version=$("$pc" --modversion "$module" 2>/dev/null)
        if [[ -z $version ]]; then
            what="$name isn't installed (pkg-config can't find $module.pc)."
            fix=$($arch && echo "sudo pacman -S --needed $pkg" ||
                echo "install $fedora (Fedora) or $debian (Debian, Ubuntu); it must be $min or newer")
        elif ! "$pc" --exists "$module" 2>/dev/null; then
            # Installed, but a library its pkg-config file asks for isn't, e.g. "Package
            # 'ministream', required by 'libadwaita-1', not found" with a patched libadwaita
            # that bundles its own copy. Installing that one is the fix; reinstalling this one
            # would swap a patched build for the stock one.
            missing=$(sed -n "s/^Package '\([^']*\)', required by .*/\1/p" <<<"$errors" | head -n1)
            missing=${missing:-a library it needs}
            what="$name $version is installed, but $missing, which it needs, isn't."
            fix=$($arch && echo "sudo pacman -S --needed $missing" ||
                echo "install the package that provides $missing.pc")
        else
            what="$name $version is installed, but Lookbook needs $min or newer."
            fix=$($arch && echo "sudo pacman -Syu" ||
                echo "this needs a newer release of your distro (one with GNOME 48 or newer)")
        fi
        problem "$what" "Fix: $fix"
    done
    pc_path=$(command -v "$pc")
    if ((${#problems[@]})) && [[ $pc_path != /usr/bin/pkg-config ]]; then
        problem "The pkg-config in use is $pc_path, not the system's /usr/bin/pkg-config." \
            "It may not see libraries installed by your package manager (Homebrew and conda bring their own)." \
            "Fix: build in a terminal where that environment isn't active"
    fi
fi

((${#problems[@]})) || exit 0
echo "Lookbook can't be built yet:" >&2
for p in "${problems[@]}"; do
    echo >&2
    sed '1s/^/  - /; 2,$s/^/    /' <<<"$p" >&2
done
exit 1
